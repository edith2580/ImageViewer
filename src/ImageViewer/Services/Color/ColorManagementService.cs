using ImageViewer.Models;
using Microsoft.Extensions.Logging;
using Microsoft.Extensions.Logging.Abstractions;

namespace ImageViewer.Services.Color;

/// <summary>창이 있는 모니터의 색 정보.</summary>
/// <param name="MonitorIcc">모니터에 지정된 ICC 프로필 데이터 (없으면 null).</param>
/// <param name="MonitorProfileFile">프로필 파일 이름 (Windows).</param>
/// <param name="OsManagedReason">운영체제가 앱 화면을 sRGB 로 보고 색을 맞추는 중이면 그 이유 (Windows 자동 색 관리 · HDR).</param>
public sealed record DisplayColorInfo(byte[]? MonitorIcc, string? MonitorProfileFile, string? OsManagedReason)
{
    public static DisplayColorInfo Unknown { get; } = new(null, null, null);
}

/// <summary>
/// 화면 색 관리. 설정(<see cref="ColorManagementMode"/>)과 모니터 정보로 출력 색 공간을 정한다.
/// 바뀌면 <see cref="Changed"/> 를 알려, 디코딩 캐시 · 렌더링 · 썸네일을 새 색 공간으로 다시 만들게 한다.
/// </summary>
public sealed class ColorManagementService
{
    private readonly ILogger<ColorManagementService> _logger;
    private readonly Lock _lock = new();
    private ColorManagementMode _mode;
    private DisplayColorInfo _display = DisplayColorInfo.Unknown;

    public ColorManagementService(ILogger<ColorManagementService>? logger = null)
    {
        _logger = logger ?? NullLogger<ColorManagementService>.Instance;
    }

    /// <summary>지금 이미지를 변환할 색 공간.</summary>
    public OutputColorProfile Current { get; private set; } = OutputColorProfile.Srgb;

    /// <summary>메뉴 · 정보 패널에 보여 줄 설명 (예: "모니터 프로필: DELL U2723QE").</summary>
    public string StatusText { get; private set; } = "sRGB";

    public ColorManagementMode Mode => _mode;

    /// <summary>출력 색 공간이 바뀌었다 (UI 스레드가 아닐 수 있다).</summary>
    public event Action? Changed;

    public void SetMode(ColorManagementMode mode)
    {
        lock (_lock)
        {
            _mode = mode;
        }

        Apply();
    }

    public void SetDisplay(DisplayColorInfo display)
    {
        lock (_lock)
        {
            // 같은 모니터 정보면 다시 계산하지 않는다 (창 이동 · 활성화마다 불린다).
            if (SameDisplay(_display, display))
            {
                return;
            }

            _display = display;
        }

        Apply();
    }

    private static bool SameDisplay(DisplayColorInfo a, DisplayColorInfo b) =>
        a.OsManagedReason == b.OsManagedReason &&
        a.MonitorProfileFile == b.MonitorProfileFile &&
        (ReferenceEquals(a.MonitorIcc, b.MonitorIcc) ||
         (a.MonitorIcc is not null && b.MonitorIcc is not null && a.MonitorIcc.AsSpan().SequenceEqual(b.MonitorIcc)));

    private void Apply()
    {
        ColorManagementMode mode;
        DisplayColorInfo display;
        lock (_lock)
        {
            mode = _mode;
            display = _display;
        }

        var (profile, status) = Resolve(mode, display);
        var changed = profile.Key != Current.Key;
        Current = profile;
        StatusText = status;
        if (changed)
        {
            _logger.LogInformation("화면 색 공간: {Status}", status);
            Changed?.Invoke();
        }
    }

    /// <summary>설정과 모니터 정보로 출력 색 공간과 설명을 정한다.</summary>
    internal static (OutputColorProfile Profile, string Status) Resolve(ColorManagementMode mode, DisplayColorInfo display)
    {
        switch (mode)
        {
            case ColorManagementMode.Srgb:
                return (OutputColorProfile.Srgb, "sRGB");
            case ColorManagementMode.DisplayP3:
                return (OutputColorProfile.DisplayP3, "Display P3 (직접 선택)");
            case ColorManagementMode.AdobeRgb:
                return (OutputColorProfile.AdobeRgb, "Adobe RGB (직접 선택)");
        }

        if (display.OsManagedReason is { } reason)
        {
            // 이유 문구 뒤에 조사를 붙이지 않도록 "… 켜짐" 으로 쓴다 (예: "sRGB (Windows 자동 색 관리 켜짐)").
            return (OutputColorProfile.Srgb, $"sRGB ({reason} 켜짐)");
        }

        if (display.MonitorIcc is null)
        {
            return (OutputColorProfile.Srgb, "sRGB (모니터 색 프로필 없음)");
        }

        var monitor = OutputColorProfile.FromIcc(display.MonitorIcc, Path.GetFileNameWithoutExtension(display.MonitorProfileFile) ?? "모니터");
        if (monitor is null)
        {
            return (OutputColorProfile.Srgb, "sRGB (모니터 색 프로필을 읽을 수 없음)");
        }

        if (OutputColorProfile.LooksLikeSrgb(monitor.Name, display.MonitorProfileFile))
        {
            return (OutputColorProfile.Srgb, $"sRGB (모니터 프로필: {monitor.Name})");
        }

        return (monitor, $"모니터 프로필: {monitor.Name}");
    }
}
