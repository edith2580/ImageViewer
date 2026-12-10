//! Windows 실행 파일에 아이콘 · 버전 정보를 넣는다 (탐색기 · 작업 표시줄 · 설치 프로그램이 쓰는 아이콘).

fn main() {
    println!("cargo:rerun-if-changed=assets/ImageViewer.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resource();
    }
}

#[cfg(windows)]
fn windows_resource() {
    let version = env!("CARGO_PKG_VERSION");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/ImageViewer.ico")
        .set("ProductName", "ImageViewer")
        .set("FileDescription", "ImageViewer")
        .set("OriginalFilename", "ImageViewer.exe")
        .set("LegalCopyright", "GPL-3.0")
        .set("ProductVersion", version)
        .set("FileVersion", version);
    if let Err(e) = res.compile() {
        // 리소스 컴파일러(rc.exe)가 없으면 아이콘 없이 빌드한다.
        println!("cargo:warning=Windows 리소스를 넣지 못했습니다: {e}");
    }
}

#[cfg(not(windows))]
fn windows_resource() {}
