//! macOS Finder 의 '다음으로 열기' · 더블클릭(`kAEOpenDocuments` / `application:openURLs:`) 처리.
//!
//! winit 0.30 의 `WinitApplicationDelegate` 는 `application:openURLs:` 를 구현하지 않아,
//! Finder 에서 파일·압축파일·폴더를 '다음으로 열기'로 열면 AppKit 이
//! "이 포맷의 파일을 열 수 없습니다" 오류를 띄우고 파일을 넘기지 않는다.
//!
//! `eframe::run_native` 호출 전에 `NSApplicationWillFinishLaunchingNotification` 을 구독해
//! AppKit 이 초기 `kAEOpenDocuments` 이벤트를 처리하기 직전에 `WinitApplicationDelegate` 클래스에
//! `application:openURLs:` 메서드를 동적으로 추가하고, 전달된 경로를 큐에 담아 UI 스레드로 넘긴다.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod imp {
    use std::collections::VecDeque;
    use std::ffi::{CStr, c_char, c_void};
    use std::path::PathBuf;
    use std::sync::{Mutex, Once};

    static INSTALL_ONCE: Once = Once::new();
    static PENDING_PATHS: Mutex<VecDeque<PathBuf>> = Mutex::new(VecDeque::new());
    static EGUI_CTX: Mutex<Option<egui::Context>> = Mutex::new(None);

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn objc_allocateClassPair(
            superclass: *mut c_void,
            name: *const c_char,
            extra_bytes: usize,
        ) -> *mut c_void;
        fn objc_registerClassPair(cls: *mut c_void);
        fn object_getClass(obj: *mut c_void) -> *mut c_void;
        fn class_addMethod(
            cls: *mut c_void,
            name: *mut c_void,
            imp: *const c_void,
            types: *const c_char,
        ) -> i8;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_retain(obj: *mut c_void) -> *mut c_void;
        fn objc_release(obj: *mut c_void);
        fn objc_msgSend();
    }

    unsafe fn sel(name: &CStr) -> *mut c_void {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    unsafe fn msg_ptr(obj: *mut c_void, selector: *mut c_void) -> *mut c_void {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector) }
    }

    unsafe fn msg_usize(obj: *mut c_void, selector: *mut c_void) -> usize {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector) }
    }

    unsafe fn msg_i8(obj: *mut c_void, selector: *mut c_void) -> i8 {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i8 =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector) }
    }

    unsafe fn msg_cstr(obj: *mut c_void, selector: *mut c_void) -> *const c_char {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector) }
    }

    unsafe fn msg_ptr_usize(
        obj: *mut c_void,
        selector: *mut c_void,
        index: usize,
    ) -> *mut c_void {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector, index) }
    }

    unsafe fn msg_ptr_cstr(
        obj: *mut c_void,
        selector: *mut c_void,
        s: *const c_char,
    ) -> *mut c_void {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector, s) }
    }

    unsafe fn msg_void_ptr(obj: *mut c_void, selector: *mut c_void, arg: *mut c_void) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector, arg) }
    }

    unsafe fn msg_void_i8(obj: *mut c_void, selector: *mut c_void, arg: i8) {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void, i8) =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, selector, arg) }
    }

    unsafe fn msg_add_observer(
        center: *mut c_void,
        selector: *mut c_void,
        observer: *mut c_void,
        callback_sel: *mut c_void,
        name: *mut c_void,
        object: *mut c_void,
    ) {
        let f: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(center, selector, observer, callback_sel, name, object) }
    }

    /// `-[WinitApplicationDelegate application:openURLs:]` 구현.
    unsafe extern "C" fn app_open_urls(
        _this: *mut c_void,
        _cmd: *mut c_void,
        app: *mut c_void,
        urls: *mut c_void,
    ) {
        if urls.is_null() {
            return;
        }
        let mut first_path: Option<PathBuf> = None;
        unsafe {
            let count = msg_usize(urls, sel(c"count"));
            let sel_obj_at = sel(c"objectAtIndex:");
            let sel_is_file_url = sel(c"isFileURL");
            let sel_path = sel(c"path");
            let sel_utf8 = sel(c"UTF8String");
            for i in 0..count {
                let url = msg_ptr_usize(urls, sel_obj_at, i);
                if url.is_null() || msg_i8(url, sel_is_file_url) == 0 {
                    continue;
                }
                let ns_path = msg_ptr(url, sel_path);
                if ns_path.is_null() {
                    continue;
                }
                let c_path = msg_cstr(ns_path, sel_utf8);
                if c_path.is_null() {
                    continue;
                }
                if let Ok(s) = CStr::from_ptr(c_path).to_str()
                    && !s.is_empty()
                {
                    first_path = Some(PathBuf::from(s));
                    break;
                }
            }
        }
        if let Some(path) = first_path {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            log::info!("macOS 열기 이벤트 수신: {name}");
            if let Ok(mut queue) = PENDING_PATHS.lock() {
                queue.push_back(path);
            }
            if let Ok(guard) = EGUI_CTX.lock()
                && let Some(ctx) = guard.as_ref()
            {
                ctx.request_repaint();
            }
            if !app.is_null() {
                unsafe {
                    msg_void_i8(app, sel(c"activateIgnoringOtherApps:"), 1);
                }
            }
        }
    }

    /// 현재 `NSApplication.delegate` 의 클래스에 `application:openURLs:` 를 붙이고,
    /// AppKit 의 delegate 셀렉터 캐시를 갱신한다.
    unsafe fn attach_to_app_delegate(mut app: *mut c_void) {
        unsafe {
            if app.is_null() {
                let ns_app_cls = objc_getClass(c"NSApplication".as_ptr());
                if ns_app_cls.is_null() {
                    return;
                }
                app = msg_ptr(ns_app_cls, sel(c"sharedApplication"));
            }
            if app.is_null() {
                return;
            }
            let delegate = msg_ptr(app, sel(c"delegate"));
            if delegate.is_null() {
                return;
            }
            let cls = object_getClass(delegate);
            if cls.is_null() {
                return;
            }
            let added = class_addMethod(
                cls,
                sel(c"application:openURLs:"),
                app_open_urls as *const c_void,
                c"v@:@@".as_ptr(),
            );
            if added != 0 {
                // NSApplication 은 setDelegate: 시점에 delegate 의 respondsToSelector: 결과를 캐시한다.
                // delegate 를 잠깐 retain 한 뒤 다시 설정해 캐시를 갱신한다.
                objc_retain(delegate);
                let set_delegate = sel(c"setDelegate:");
                msg_void_ptr(app, set_delegate, std::ptr::null_mut());
                msg_void_ptr(app, set_delegate, delegate);
                objc_release(delegate);
            }
        }
    }

    unsafe extern "C" fn on_will_finish_launching(
        _this: *mut c_void,
        _cmd: *mut c_void,
        notification: *mut c_void,
    ) {
        unsafe {
            let app = if notification.is_null() {
                std::ptr::null_mut()
            } else {
                msg_ptr(notification, sel(c"object"))
            };
            attach_to_app_delegate(app);
        }
    }

    /// `eframe::run_native` 호출 전에 등록한다.
    /// `NSApplicationWillFinishLaunchingNotification` 은 winit 이 delegate 를 설정한 뒤,
    /// AppKit 이 초기 `kAEOpenDocuments` 이벤트를 전달하기 직전에 발생한다.
    pub fn install() {
        INSTALL_ONCE.call_once(|| unsafe {
            let ns_object = objc_getClass(c"NSObject".as_ptr());
            let center_cls = objc_getClass(c"NSNotificationCenter".as_ptr());
            let ns_string_cls = objc_getClass(c"NSString".as_ptr());
            if ns_object.is_null() || center_cls.is_null() || ns_string_cls.is_null() {
                return;
            }
            let mut obs_cls = objc_getClass(c"IVMacOpenObserver".as_ptr());
            if obs_cls.is_null() {
                obs_cls = objc_allocateClassPair(ns_object, c"IVMacOpenObserver".as_ptr(), 0);
                if obs_cls.is_null() {
                    return;
                }
                class_addMethod(
                    obs_cls,
                    sel(c"willFinishLaunching:"),
                    on_will_finish_launching as *const c_void,
                    c"v@:@".as_ptr(),
                );
                objc_registerClassPair(obs_cls);
            }
            let alloc = msg_ptr(obs_cls, sel(c"alloc"));
            if alloc.is_null() {
                return;
            }
            let observer = msg_ptr(alloc, sel(c"init"));
            if observer.is_null() {
                return;
            }
            let center = msg_ptr(center_cls, sel(c"defaultCenter"));
            let notif_name = msg_ptr_cstr(
                ns_string_cls,
                sel(c"stringWithUTF8String:"),
                c"NSApplicationWillFinishLaunchingNotification".as_ptr(),
            );
            if center.is_null() || notif_name.is_null() {
                objc_release(observer);
                return;
            }
            // observer 는 프로세스 수명 동안 유지된다 (NSNotificationCenter 가 약참조하므로 해제하지 않음).
            msg_add_observer(
                center,
                sel(c"addObserver:selector:name:object:"),
                observer,
                sel(c"willFinishLaunching:"),
                notif_name,
                std::ptr::null_mut(),
            );
        });
    }

    pub fn set_context(ctx: egui::Context) {
        if let Ok(mut guard) = EGUI_CTX.lock() {
            *guard = Some(ctx);
        }
        // 혹시 이미 launch 가 끝난 상태라면 여기서도 한 번 보장한다 (멱등).
        unsafe {
            attach_to_app_delegate(std::ptr::null_mut());
        }
    }

    pub fn take_pending_path() -> Option<PathBuf> {
        let mut queue = PENDING_PATHS.lock().ok()?;
        let mut latest = None;
        while let Some(p) = queue.pop_front() {
            latest = Some(p);
        }
        latest
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::path::PathBuf;

    pub fn install() {}
    pub fn set_context(_ctx: egui::Context) {}
    pub fn take_pending_path() -> Option<PathBuf> {
        None
    }
}

pub fn install() {
    imp::install();
}

pub fn set_context(ctx: egui::Context) {
    imp::set_context(ctx);
}

pub fn take_pending_path() -> Option<PathBuf> {
    imp::take_pending_path()
}
