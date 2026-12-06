using System.Runtime.InteropServices;
using ImageViewer.Helpers;
using Microsoft.Extensions.Logging;
using Microsoft.Extensions.Logging.Abstractions;
using Microsoft.Win32;

namespace ImageViewer.Services;

/// <summary>
/// Windows 탐색기 컨텍스트 메뉴 "ImageViewer에서 보기" 등록/해제.
/// 관리자 권한 없이 현재 사용자(HKCU\Software\Classes)에 등록한다.
/// 설치 프로그램도 이 기능(<c>--register-shell</c> / <c>--unregister-shell</c>)을 실행해 같은 키를 쓴다.
///
/// - 폴더:            Directory\shell\ImageViewer                    ("%1")
/// - 폴더 빈 공간:    Directory\Background\shell\ImageViewer         ("%V")
/// - 압축 파일:      SystemFileAssociations\.zip\shell\ImageViewer  ("%1") — ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT
/// - 이미지 파일:     SystemFileAssociations\.jpg\shell\ImageViewer  ("%1") — 지원하는 모든 확장자
///                    (이미지 파일을 열면 그 폴더를 열고 해당 이미지를 선택한다)
///
/// 여러 항목을 선택했을 때 창이 여러 개 뜨지 않도록 단일 선택에서만 메뉴를 보인다.
/// Windows 11 에서는 클래식 메뉴(추가 옵션 표시, Shift+F10)에 표시된다.
/// 메뉴 이름은 "ImageViewer에서 보기(3)" 이고, 메뉴를 연 뒤 3 을 누르면 바로 실행된다.
/// </summary>
public sealed class ShellIntegrationService
{
    public const string VerbName = "ImageViewer";
    public const string MenuText = "ImageViewer에서 보기";

    /// <summary>
    /// 메뉴 단축키. 우클릭(Shift+우클릭) 메뉴를 연 뒤 이 키를 누르면 바로 실행된다.
    /// 다른 메뉴 항목과 겹치기 쉬운 영문자 대신 숫자를 쓴다 (Shift 를 누른 왼손으로 누르기 쉬운 3).
    /// </summary>
    public const char AccessKey = '3';

    /// <summary>레지스트리에 쓰는 메뉴 이름. 탐색기는 "&amp;" 다음 글자를 밑줄 친 단축키로 표시한다.</summary>
    public static string MenuLabel => $"{MenuText}(&{AccessKey})";

    private const string Classes = @"Software\Classes\";

    private readonly ILogger<ShellIntegrationService> _logger;

    public ShellIntegrationService(ILogger<ShellIntegrationService>? logger = null)
    {
        _logger = logger ?? NullLogger<ShellIntegrationService>.Instance;
    }

    /// <summary>등록할 메뉴 키 (HKCU 기준 경로) 와 폴더 빈 공간 여부.</summary>
    internal static IReadOnlyList<(string Path, bool Background)> TargetKeys { get; } = BuildTargetKeys();

    private static List<(string, bool)> BuildTargetKeys()
    {
        var keys = new List<(string, bool)>
        {
            (Classes + @"Directory\shell\" + VerbName, false),
            (Classes + @"Directory\Background\shell\" + VerbName, true),
        };

        // 압축 파일 (ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT)
        foreach (var ext in ImageFormatHelper.ArchiveExtensions)
        {
            keys.Add((Classes + @"SystemFileAssociations\" + ext + @"\shell\" + VerbName, false));
        }

        foreach (var ext in ImageFormatHelper.SupportedExtensions.Order(StringComparer.OrdinalIgnoreCase))
        {
            keys.Add((Classes + @"SystemFileAssociations\" + ext.ToLowerInvariant() + @"\shell\" + VerbName, false));
        }

        return keys;
    }

    public static string ExecutablePath =>
        Environment.ProcessPath ?? Path.Combine(AppContext.BaseDirectory, "ImageViewer.exe");

    public static string BuildCommand(string exePath, bool background) =>
        $"\"{exePath}\" \"{(background ? "%V" : "%1")}\"";

    /// <summary>
    /// 탐색기 메뉴(Linux 는 데스크톱 엔트리)가 지금 실행 파일로 빠짐없이 등록되어 있는지.
    /// 일부 형식이 빠졌거나 메뉴 이름이 예전 것이면 등록되지 않은 것으로 보여 다시 등록하게 한다.
    /// </summary>
    public bool IsRegistered() => GetRegistrationState() == RegistrationState.Current;

    /// <summary>탐색기 메뉴(Linux 는 데스크톱 엔트리) 등록 상태.</summary>
    public RegistrationState GetRegistrationState()
    {
        if (OperatingSystem.IsLinux())
        {
            try
            {
                return LinuxDesktopRegistration.GetState();
            }
            catch (Exception ex) when (ex is UnauthorizedAccessException or IOException)
            {
                _logger.LogWarning(ex, "Linux 데스크톱 엔트리 등록 상태를 확인하지 못했습니다.");
                return RegistrationState.None;
            }
        }

        if (!OperatingSystem.IsWindows())
        {
            return RegistrationState.None;
        }

        try
        {
            return GetShellState(Registry.CurrentUser, ExecutablePath);
        }
        catch (Exception ex) when (ex is System.Security.SecurityException or UnauthorizedAccessException or IOException)
        {
            _logger.LogWarning(ex, "컨텍스트 메뉴 등록 상태를 확인하지 못했습니다.");
            return RegistrationState.None;
        }
    }

    /// <summary>
    /// 탐색기 메뉴 등록 상태.
    /// 폴더 메뉴가 이 실행 파일을 가리키지 않으면 미등록, 모든 대상(폴더 · 압축 파일 · 이미지 확장자)의 메뉴 이름과
    /// 명령이 맞으면 최신, 그 밖에는(새로 지원하게 된 형식이 빠짐 · 예전 메뉴 이름) 예전 등록이다.
    /// </summary>
    /// <param name="softwarePath">보통 "Software" (테스트에서는 별도 키 아래에서 검사한다).</param>
    internal static RegistrationState GetShellState(RegistryKey root, string exePath, string softwarePath = "Software")
    {
        using (var folder = root.OpenSubKey(Rebase(softwarePath, TargetKeys[0].Path) + @"\command"))
        {
            if (folder?.GetValue(null) is not string folderCommand ||
                !folderCommand.Contains(exePath, StringComparison.OrdinalIgnoreCase))
            {
                return RegistrationState.None;
            }
        }

        foreach (var (path, background) in TargetKeys)
        {
            using var key = root.OpenSubKey(Rebase(softwarePath, path));
            using var command = key?.OpenSubKey("command");
            if (key?.GetValue(null) as string != MenuLabel ||
                !string.Equals(command?.GetValue(null) as string, BuildCommand(exePath, background), StringComparison.OrdinalIgnoreCase))
            {
                return RegistrationState.Outdated;
            }
        }

        return RegistrationState.Current;
    }

    public void Register()
    {
        if (OperatingSystem.IsLinux())
        {
            LinuxDesktopRegistration.Register();
            _logger.LogInformation("Linux 데스크톱 엔트리를 등록했습니다.");
            return;
        }

        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        RegisterShell(Registry.CurrentUser, ExecutablePath);
        NotifyShell();
        _logger.LogInformation("탐색기 컨텍스트 메뉴를 등록했습니다. ({Count}개 항목)", TargetKeys.Count);
    }

    /// <param name="softwarePath">보통 "Software" (테스트에서는 별도 키 아래에 쓴다).</param>
    internal static void RegisterShell(RegistryKey root, string exePath, string softwarePath = "Software")
    {
        foreach (var (path, background) in TargetKeys)
        {
            using var key = root.CreateSubKey(Rebase(softwarePath, path), writable: true);
            key.SetValue(null, MenuLabel);
            key.SetValue("Icon", $"\"{exePath}\",0");
            key.SetValue("MultiSelectModel", "Single");
            using var command = key.CreateSubKey("command", writable: true);
            command.SetValue(null, BuildCommand(exePath, background));
        }
    }

    /// <summary>"Software\..." 경로를 다른 기준 경로(테스트용) 아래로 옮긴다.</summary>
    private static string Rebase(string softwarePath, string path) =>
        softwarePath == "Software" ? path : softwarePath + path["Software".Length..];

    /// <summary>
    /// 시작할 때: 이 실행 파일로 등록해 둔 탐색기 메뉴 · 기본 앱 후보 · Linux 데스크톱 엔트리 중
    /// 예전 것(새로 지원하게 된 형식이 빠진 등록)을 다시 등록한다. 등록하지 않았거나 다른 실행 파일로 등록된 것은 건드리지 않는다.
    /// </summary>
    /// <returns>다시 등록한 항목 이름 (없으면 빈 목록).</returns>
    public IReadOnlyList<string> RefreshOutdatedRegistrations()
    {
        var refreshed = new List<string>();
        try
        {
            if (GetRegistrationState() == RegistrationState.Outdated)
            {
                Register();
                refreshed.Add(OperatingSystem.IsLinux() ? "Linux 데스크톱 엔트리" : "탐색기 메뉴");
            }

            if (OperatingSystem.IsWindows() &&
                DefaultAppRegistration.GetState(Registry.CurrentUser, ExecutablePath) == RegistrationState.Outdated)
            {
                RegisterDefaultApp();
                refreshed.Add("기본 앱 후보");
            }
        }
        catch (Exception ex) when (ex is System.Security.SecurityException or UnauthorizedAccessException or IOException)
        {
            _logger.LogWarning(ex, "예전 등록을 새로 고치지 못했습니다.");
        }

        if (refreshed.Count > 0)
        {
            _logger.LogInformation("새로 지원하는 형식을 등록에 추가했습니다: {Items}", string.Join(", ", refreshed));
        }

        return refreshed;
    }

    public void Unregister()
    {
        if (OperatingSystem.IsLinux())
        {
            LinuxDesktopRegistration.Unregister();
            _logger.LogInformation("Linux 데스크톱 엔트리를 제거했습니다.");
            return;
        }

        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        foreach (var (path, _) in TargetKeys)
        {
            Registry.CurrentUser.DeleteSubKeyTree(path, throwOnMissingSubKey: false);
        }

        NotifyShell();
        _logger.LogInformation("탐색기 컨텍스트 메뉴를 제거했습니다.");
    }

    /// <summary>Windows 기본 앱 후보로 지금 실행 파일이 등록되어 있는지.</summary>
    public bool IsDefaultAppRegistered()
    {
        if (!OperatingSystem.IsWindows())
        {
            return false;
        }

        try
        {
            return DefaultAppRegistration.IsRegistered(Registry.CurrentUser, ExecutablePath);
        }
        catch (Exception ex) when (ex is System.Security.SecurityException or UnauthorizedAccessException or IOException)
        {
            _logger.LogWarning(ex, "기본 앱 등록 상태를 확인하지 못했습니다.");
            return false;
        }
    }

    /// <summary>Windows 기본 앱 후보로 등록한다 (기본 앱 지정은 사용자가 Windows 설정에서 한다).</summary>
    public void RegisterDefaultApp()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        DefaultAppRegistration.Register(Registry.CurrentUser, ExecutablePath);
        NotifyShell();
        _logger.LogInformation("Windows 기본 앱 후보로 등록했습니다. ({Count}개 형식)", DefaultAppRegistration.Associations.Count);
    }

    public void UnregisterDefaultApp()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        DefaultAppRegistration.Unregister(Registry.CurrentUser);
        NotifyShell();
        _logger.LogInformation("Windows 기본 앱 등록을 제거했습니다.");
    }

    private static void NotifyShell()
    {
        const int SHCNE_ASSOCCHANGED = 0x08000000;
        const uint SHCNF_IDLIST = 0x0000;
        try
        {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, IntPtr.Zero, IntPtr.Zero);
        }
        catch (Exception)
        {
            // 알림 실패는 등록 자체에 영향을 주지 않는다.
        }
    }

    [DllImport("shell32.dll")]
    private static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
