using System.Runtime.InteropServices;
using Avalonia.Controls;
using Avalonia.Platform;

namespace ImageViewer.Helpers;

/// <summary>
/// macOS 전체 화면에서 OS 기본 타이틀바/회색 메뉴바가 겹쳐 표시되지 않도록
/// AppKit 의 <c>NSApplication.presentationOptions</c> 와 <c>NSWindow.setFrame:display:</c> 를 제어한다.
/// - WindowDecorations(styleMask) 를 바꾸지 않아 macOS 마우스 추적(mouseMoved)과 포커스가 깨지지 않는다.
/// - setFrame:display: 로 위치와 크기를 원자적으로 지정해 Cocoa 좌표계(좌하단 기준)에서 창이 위로 밀려나는 문제를 막는다.
/// - 노치가 있는 MacBook 에서는 NSScreen.safeAreaInsets.top 아래로 맞춰 TopBar 가 노치에 가리지 않는다.
/// </summary>
internal static class MacFullScreenHelper
{
    private const nuint NSApplicationPresentationDefault = 0;
    private const nuint NSApplicationPresentationHideDock = 1 << 1;
    private const nuint NSApplicationPresentationHideMenuBar = 1 << 3;

    private const string ObjCLib = "/usr/lib/libobjc.A.dylib";

    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct NsPoint(double X, double Y);

    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct NsSize(double Width, double Height);

    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct NsRect(NsPoint Origin, NsSize Size)
    {
        public bool IsValid => Size.Width > 0 && Size.Height > 0;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct NsEdgeInsets(double Top, double Left, double Bottom, double Right);

    [DllImport(ObjCLib, EntryPoint = "objc_getClass")]
    private static extern IntPtr ObjcGetClass([MarshalAs(UnmanagedType.LPUTF8Str)] string name);

    [DllImport(ObjCLib, EntryPoint = "sel_registerName")]
    private static extern IntPtr SelRegisterName([MarshalAs(UnmanagedType.LPUTF8Str)] string name);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern IntPtr ObjcMsgSendIntPtr(IntPtr receiver, IntPtr selector);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern void ObjcMsgSendVoidIntPtr(IntPtr receiver, IntPtr selector, IntPtr arg);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern void ObjcMsgSendVoidNUInt(IntPtr receiver, IntPtr selector, nuint value);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern void ObjcMsgSendVoidBool(IntPtr receiver, IntPtr selector, [MarshalAs(UnmanagedType.I1)] bool value);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    [return: MarshalAs(UnmanagedType.I1)]
    private static extern bool ObjcMsgSendBoolIntPtr(IntPtr receiver, IntPtr selector, IntPtr arg);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern void ObjcMsgSendSetFrameDisplay(
        IntPtr receiver,
        IntPtr selector,
        NsRect frame,
        [MarshalAs(UnmanagedType.I1)] bool display);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern NsRect ObjcMsgSendRectArm64(IntPtr receiver, IntPtr selector);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend_stret")]
    private static extern void ObjcMsgSendRectX64(out NsRect result, IntPtr receiver, IntPtr selector);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
    private static extern NsEdgeInsets ObjcMsgSendEdgeInsetsArm64(IntPtr receiver, IntPtr selector);

    [DllImport(ObjCLib, EntryPoint = "objc_msgSend_stret")]
    private static extern void ObjcMsgSendEdgeInsetsX64(out NsEdgeInsets result, IntPtr receiver, IntPtr selector);

    private static NsRect GetRect(IntPtr receiver, IntPtr selector)
    {
        if (RuntimeInformation.ProcessArchitecture == Architecture.Arm64)
        {
            return ObjcMsgSendRectArm64(receiver, selector);
        }

        ObjcMsgSendRectX64(out var rect, receiver, selector);
        return rect;
    }

    private static NsEdgeInsets GetEdgeInsets(IntPtr receiver, IntPtr selector)
    {
        if (RuntimeInformation.ProcessArchitecture == Architecture.Arm64)
        {
            return ObjcMsgSendEdgeInsetsArm64(receiver, selector);
        }

        ObjcMsgSendEdgeInsetsX64(out var insets, receiver, selector);
        return insets;
    }

    private static IntPtr GetNSWindowHandle(Window window)
    {
        var platformHandle = window.TryGetPlatformHandle();
        if (platformHandle is IMacOSTopLevelPlatformHandle macHandle && macHandle.NSWindow != IntPtr.Zero)
        {
            return macHandle.NSWindow;
        }

        if (platformHandle is { Handle: var h } && h != IntPtr.Zero &&
            string.Equals(platformHandle.HandleDescriptor, "NSWindow", StringComparison.Ordinal))
        {
            return h;
        }

        return IntPtr.Zero;
    }

    /// <summary>
    /// 전체 화면 진입 시 macOS 메뉴바와 Dock 을 숨기고, 해제 시 기본 상태로 되돌린다.
    /// macOS 외 플랫폼에서는 아무 작업도 하지 않는다.
    /// </summary>
    public static void SetFullScreenPresentation(bool enabled)
    {
        if (!OperatingSystem.IsMacOS())
        {
            return;
        }

        try
        {
            var nsAppClass = ObjcGetClass("NSApplication");
            if (nsAppClass == IntPtr.Zero)
            {
                return;
            }

            var sharedApp = ObjcMsgSendIntPtr(nsAppClass, SelRegisterName("sharedApplication"));
            if (sharedApp == IntPtr.Zero)
            {
                return;
            }

            var options = enabled
                ? NSApplicationPresentationHideDock | NSApplicationPresentationHideMenuBar
                : NSApplicationPresentationDefault;

            ObjcMsgSendVoidNUInt(sharedApp, SelRegisterName("setPresentationOptions:"), options);
        }
        catch
        {
        }
    }

    /// <summary>현재 NSWindow 의 Cocoa 프레임(좌하단 원점, 포인트 단위)을 읽는다.</summary>
    public static NsRect? GetWindowFrame(Window window)
    {
        if (!OperatingSystem.IsMacOS())
        {
            return null;
        }

        try
        {
            var nsWindow = GetNSWindowHandle(window);
            if (nsWindow == IntPtr.Zero)
            {
                return null;
            }

            var frame = GetRect(nsWindow, SelRegisterName("frame"));
            return frame.IsValid ? frame : null;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>
    /// 현재 창이 위치한 모니터의 전체 화면 프레임(노치 영역 제외)으로 창을 원자적으로 확장하고
    /// 마우스 이동 이벤트 추적과 키 윈도우 상태를 유지한다.
    /// </summary>
    public static bool FillCurrentScreen(Window window)
    {
        if (!OperatingSystem.IsMacOS())
        {
            return false;
        }

        try
        {
            var nsWindow = GetNSWindowHandle(window);
            if (nsWindow == IntPtr.Zero)
            {
                return false;
            }

            var nsScreen = ObjcMsgSendIntPtr(nsWindow, SelRegisterName("screen"));
            if (nsScreen == IntPtr.Zero)
            {
                var nsScreenClass = ObjcGetClass("NSScreen");
                if (nsScreenClass != IntPtr.Zero)
                {
                    nsScreen = ObjcMsgSendIntPtr(nsScreenClass, SelRegisterName("mainScreen"));
                }
            }

            if (nsScreen == IntPtr.Zero)
            {
                return false;
            }

            var screenFrame = GetRect(nsScreen, SelRegisterName("frame"));
            if (!screenFrame.IsValid)
            {
                return false;
            }

            var topInset = 0.0;
            var safeAreaSel = SelRegisterName("safeAreaInsets");
            if (ObjcMsgSendBoolIntPtr(nsScreen, SelRegisterName("respondsToSelector:"), safeAreaSel))
            {
                var insets = GetEdgeInsets(nsScreen, safeAreaSel);
                if (insets.Top > 0 && insets.Top < screenFrame.Size.Height / 4)
                {
                    topInset = insets.Top;
                }
            }

            var target = new NsRect(
                new NsPoint(screenFrame.Origin.X, screenFrame.Origin.Y),
                new NsSize(screenFrame.Size.Width, screenFrame.Size.Height - topInset));

            ApplyWindowFrame(nsWindow, target);
            return true;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>저장해 둔 Cocoa 프레임으로 창을 원자적으로 복원한다.</summary>
    public static bool RestoreWindowFrame(Window window, NsRect frame)
    {
        if (!OperatingSystem.IsMacOS() || !frame.IsValid)
        {
            return false;
        }

        try
        {
            var nsWindow = GetNSWindowHandle(window);
            if (nsWindow == IntPtr.Zero)
            {
                return false;
            }

            ApplyWindowFrame(nsWindow, frame);
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static void ApplyWindowFrame(IntPtr nsWindow, NsRect frame)
    {
        ObjcMsgSendSetFrameDisplay(nsWindow, SelRegisterName("setFrame:display:"), frame, true);
        ObjcMsgSendVoidBool(nsWindow, SelRegisterName("setAcceptsMouseMovedEvents:"), true);
        ObjcMsgSendVoidIntPtr(nsWindow, SelRegisterName("makeKeyAndOrderFront:"), IntPtr.Zero);
    }
}
