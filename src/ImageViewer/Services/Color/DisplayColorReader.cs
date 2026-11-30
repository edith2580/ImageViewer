using System.Runtime.InteropServices;
using System.Text;
using Avalonia.Controls;
using Avalonia.Platform;

namespace ImageViewer.Services.Color;

/// <summary>
/// 창이 있는 모니터의 색 프로필을 읽는다.
/// - Windows: 모니터에 지정된 ICC 프로필 (색 관리 · 디스플레이 설정). 자동 색 관리(ACM) 나 HDR 이 켜져 있으면
///   Windows 가 앱 화면을 sRGB 로 보고 직접 색을 맞추므로 그 사실도 알려 준다.
/// - macOS: 창이 있는 화면의 색 공간 (NSScreen.colorSpace 의 ICC). Avalonia 는 화면 레이어에 색 공간을 지정하지 않아
///   macOS 가 색을 맞추지 않으므로, 앱이 화면 색 공간으로 변환해야 한다.
/// - 그 밖(Linux): 알 수 없음 (sRGB 로 표시).
/// 읽지 못하면 <see cref="DisplayColorInfo.Unknown"/>.
/// </summary>
public static class DisplayColorReader
{
    public static DisplayColorInfo Read(Window window)
    {
        try
        {
            if (OperatingSystem.IsWindows() && window.TryGetPlatformHandle() is { Handle: var hwnd } && hwnd != IntPtr.Zero)
            {
                return Windows.Read(hwnd);
            }

            if (OperatingSystem.IsMacOS())
            {
                return Mac.Read(window);
            }
        }
        catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException or IOException or UnauthorizedAccessException or ArgumentException)
        {
        }

        return DisplayColorInfo.Unknown;
    }

    internal static class Windows
    {
        private const uint MonitorDefaultToNearest = 2;
        private const uint QdcOnlyActivePaths = 2;
        private const int GetSourceName = 1;
        private const int GetAdvancedColorInfo = 9;
        private const int GetAdvancedColorInfo2 = 15;

        public static DisplayColorInfo Read(IntPtr hwnd)
        {
            var monitor = MonitorFromWindow(hwnd, MonitorDefaultToNearest);
            var info = new MONITORINFOEX { cbSize = Marshal.SizeOf<MONITORINFOEX>() };
            if (monitor == IntPtr.Zero || !GetMonitorInfo(monitor, ref info))
            {
                return DisplayColorInfo.Unknown;
            }

            var device = info.szDevice;
            var profilePath = MonitorProfilePath(device);
            byte[]? icc = null;
            if (profilePath is not null && File.Exists(profilePath))
            {
                icc = File.ReadAllBytes(profilePath);
            }

            return new DisplayColorInfo(icc, profilePath is null ? null : Path.GetFileName(profilePath), AdvancedColorState(device));
        }

        /// <summary>모니터(\\.\DISPLAYn)에 지정된 기본 ICC 프로필 경로.</summary>
        internal static string? MonitorProfilePath(string device)
        {
            var dc = CreateDC("DISPLAY", device, null, IntPtr.Zero);
            if (dc == IntPtr.Zero)
            {
                return null;
            }

            try
            {
                uint size = 260;
                var name = new StringBuilder((int)size);
                if (!GetICMProfile(dc, ref size, name))
                {
                    if (size <= 260)
                    {
                        return null;
                    }

                    name = new StringBuilder((int)size);
                    if (!GetICMProfile(dc, ref size, name))
                    {
                        return null;
                    }
                }

                return name.ToString();
            }
            finally
            {
                DeleteDC(dc);
            }
        }

        /// <summary>
        /// 이 모니터에서 Windows 가 앱 화면의 색을 맞추는 중이면 그 이름 ("Windows 자동 색 관리", "Windows HDR"), 아니면 null.
        /// </summary>
        internal static string? AdvancedColorState(string device)
        {
            if (FindTarget(device) is not { } target)
            {
                return null;
            }

            // Windows 11 24H2 이상: 현재 색 모드(SDR / 광색역(자동 색 관리) / HDR)를 바로 알려 준다.
            var info2 = new DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2
            {
                header = Header(GetAdvancedColorInfo2, Marshal.SizeOf<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2>(), target),
            };
            if (DisplayConfigGetDeviceInfo(ref info2) == 0)
            {
                return DescribeAdvancedColor2(info2.value, info2.activeColorMode);
            }

            var info = new DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO
            {
                header = Header(GetAdvancedColorInfo, Marshal.SizeOf<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(), target),
            };
            return DisplayConfigGetDeviceInfo(ref info) == 0 ? DescribeAdvancedColor(info.value) : null;
        }

        /// <summary>
        /// DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO.value 비트: 0 지원, 1 켜짐, 2 광색역 강제, 3 정책으로 꺼짐.
        /// "켜짐"일 때만 Windows 가 색을 맞춘다 (광색역 강제 비트는 켜졌을 때의 방식일 뿐이다).
        /// </summary>
        internal static string? DescribeAdvancedColor(uint value) =>
            (value & 0b10) != 0 ? "Windows 고급 색(HDR · 자동 색 관리)" : null;

        /// <summary>
        /// DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2: value 비트 1 = 고급 색 작동 중, activeColorMode 0 SDR · 1 광색역(WCG) · 2 HDR.
        /// </summary>
        internal static string? DescribeAdvancedColor2(uint value, int activeColorMode)
        {
            if ((value & 0b10) == 0)
            {
                return null;
            }

            return activeColorMode switch
            {
                1 => "Windows 자동 색 관리",
                2 => "Windows HDR",
                _ => null,
            };
        }

        /// <summary>모니터(\\.\DISPLAYn)를 출력하는 디스플레이 경로의 대상(어댑터, ID).</summary>
        private static (LUID Adapter, uint Id)? FindTarget(string device)
        {
            if (GetDisplayConfigBufferSizes(QdcOnlyActivePaths, out var pathCount, out var modeCount) != 0)
            {
                return null;
            }

            var paths = new DISPLAYCONFIG_PATH_INFO[pathCount];
            var modes = new DISPLAYCONFIG_MODE_INFO[modeCount];
            if (QueryDisplayConfig(QdcOnlyActivePaths, ref pathCount, paths, ref modeCount, modes, IntPtr.Zero) != 0)
            {
                return null;
            }

            for (var i = 0; i < pathCount; i++)
            {
                var path = paths[i];
                var source = new DISPLAYCONFIG_SOURCE_DEVICE_NAME
                {
                    header = Header(GetSourceName, Marshal.SizeOf<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(), (path.sourceInfo.adapterId, path.sourceInfo.id)),
                };
                if (DisplayConfigGetDeviceInfo(ref source) == 0 &&
                    string.Equals(source.viewGdiDeviceName, device, StringComparison.OrdinalIgnoreCase))
                {
                    return (path.targetInfo.adapterId, path.targetInfo.id);
                }
            }

            return null;
        }

        private static DISPLAYCONFIG_DEVICE_INFO_HEADER Header(int type, int size, (LUID Adapter, uint Id) target) => new()
        {
            type = type,
            size = (uint)size,
            adapterId = target.Adapter,
            id = target.Id,
        };

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct MONITORINFOEX
        {
            public int cbSize;
            public RECT rcMonitor;
            public RECT rcWork;
            public uint dwFlags;

            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string szDevice;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct RECT
        {
            public int Left, Top, Right, Bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct LUID
        {
            public uint LowPart;
            public int HighPart;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_PATH_SOURCE_INFO
        {
            public LUID adapterId;
            public uint id;
            public uint modeInfoIdx;
            public uint statusFlags;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_RATIONAL
        {
            public uint Numerator;
            public uint Denominator;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_PATH_TARGET_INFO
        {
            public LUID adapterId;
            public uint id;
            public uint modeInfoIdx;
            public uint outputTechnology;
            public uint rotation;
            public uint scaling;
            public DISPLAYCONFIG_RATIONAL refreshRate;
            public uint scanLineOrdering;
            public int targetAvailable;
            public uint statusFlags;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_PATH_INFO
        {
            public DISPLAYCONFIG_PATH_SOURCE_INFO sourceInfo;
            public DISPLAYCONFIG_PATH_TARGET_INFO targetInfo;
            public uint flags;
        }

        /// <summary>모드 정보는 쓰지 않으므로 크기(64바이트)만 맞춘다.</summary>
        [StructLayout(LayoutKind.Sequential, Size = 64)]
        private struct DISPLAYCONFIG_MODE_INFO
        {
            public uint infoType;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_DEVICE_INFO_HEADER
        {
            public int type;
            public uint size;
            public LUID adapterId;
            public uint id;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct DISPLAYCONFIG_SOURCE_DEVICE_NAME
        {
            public DISPLAYCONFIG_DEVICE_INFO_HEADER header;

            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string viewGdiDeviceName;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO
        {
            public DISPLAYCONFIG_DEVICE_INFO_HEADER header;
            public uint value;
            public uint colorEncoding;
            public uint bitsPerColorChannel;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2
        {
            public DISPLAYCONFIG_DEVICE_INFO_HEADER header;
            public uint value;
            public uint colorEncoding;
            public uint bitsPerColorChannel;
            public int activeColorMode;
        }

        [DllImport("user32.dll")]
        private static extern int DisplayConfigGetDeviceInfo(ref DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 request);

        [DllImport("user32.dll")]
        private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool GetMonitorInfo(IntPtr monitor, ref MONITORINFOEX info);

        [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
        private static extern IntPtr CreateDC(string driver, string device, string? output, IntPtr initData);

        [DllImport("gdi32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool DeleteDC(IntPtr dc);

        [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool GetICMProfile(IntPtr dc, ref uint size, StringBuilder? name);

        [DllImport("user32.dll")]
        private static extern int GetDisplayConfigBufferSizes(uint flags, out uint pathCount, out uint modeCount);

        [DllImport("user32.dll")]
        private static extern int QueryDisplayConfig(
            uint flags,
            ref uint pathCount,
            [Out] DISPLAYCONFIG_PATH_INFO[] paths,
            ref uint modeCount,
            [Out] DISPLAYCONFIG_MODE_INFO[] modes,
            IntPtr currentTopologyId);

        [DllImport("user32.dll")]
        private static extern int DisplayConfigGetDeviceInfo(ref DISPLAYCONFIG_SOURCE_DEVICE_NAME request);

        [DllImport("user32.dll")]
        private static extern int DisplayConfigGetDeviceInfo(ref DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO request);
    }

    internal static class Mac
    {
        private const string ObjCLib = "/usr/lib/libobjc.A.dylib";

        public static DisplayColorInfo Read(Window window)
        {
            var nsWindow = window.TryGetPlatformHandle() switch
            {
                IMacOSTopLevelPlatformHandle mac => mac.NSWindow,
                { HandleDescriptor: "NSWindow", Handle: var h } => h,
                _ => IntPtr.Zero,
            };

            var screen = nsWindow != IntPtr.Zero ? Send(nsWindow, "screen") : IntPtr.Zero;
            if (screen == IntPtr.Zero)
            {
                screen = Send(ObjcGetClass("NSScreen"), "mainScreen");
            }

            var colorSpace = screen == IntPtr.Zero ? IntPtr.Zero : Send(screen, "colorSpace");
            var data = colorSpace == IntPtr.Zero ? IntPtr.Zero : Send(colorSpace, "ICCProfileData");
            if (data == IntPtr.Zero)
            {
                return DisplayColorInfo.Unknown;
            }

            var bytes = Send(data, "bytes");
            var length = (long)SendNUInt(data, SelRegisterName("length"));
            if (bytes == IntPtr.Zero || length <= 0 || length > 16 * 1024 * 1024)
            {
                return DisplayColorInfo.Unknown;
            }

            var icc = new byte[length];
            Marshal.Copy(bytes, icc, 0, (int)length);
            return new DisplayColorInfo(icc, null, null);
        }

        private static IntPtr Send(IntPtr receiver, string selector) => ObjcMsgSend(receiver, SelRegisterName(selector));

        [DllImport(ObjCLib, EntryPoint = "objc_getClass")]
        private static extern IntPtr ObjcGetClass([MarshalAs(UnmanagedType.LPUTF8Str)] string name);

        [DllImport(ObjCLib, EntryPoint = "sel_registerName")]
        private static extern IntPtr SelRegisterName([MarshalAs(UnmanagedType.LPUTF8Str)] string name);

        [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
        private static extern IntPtr ObjcMsgSend(IntPtr receiver, IntPtr selector);

        [DllImport(ObjCLib, EntryPoint = "objc_msgSend")]
        private static extern nuint SendNUInt(IntPtr receiver, IntPtr selector);
    }
}
