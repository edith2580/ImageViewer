using ImageViewer.Services;
using Microsoft.Win32;

namespace ImageViewer.IntegrationTests;

/// <summary>
/// 예전 버전으로 등록한 탐색기 메뉴 · 기본 앱 후보 · Linux 데스크톱 엔트리에 새로 지원하는 형식(7z · RAR …)이
/// 빠져 있으면 "예전 등록"으로 알아보고, 다시 등록하면 채워지는지.
/// </summary>
public sealed class RegistrationStateTests : IDisposable
{
    private const string Exe = @"C:\Apps\ImageViewer\ImageViewer.exe";
    private readonly string _base = @"Software\ImageViewer.Tests\" + Guid.NewGuid().ToString("N");

    public void Dispose()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        Registry.CurrentUser.DeleteSubKeyTree(_base, throwOnMissingSubKey: false);
        using (var parent = Registry.CurrentUser.OpenSubKey(@"Software\ImageViewer.Tests"))
        {
            if (parent is not { SubKeyCount: 0, ValueCount: 0 })
            {
                return; // 다른 테스트가 아직 쓰는 중
            }
        }

        Registry.CurrentUser.DeleteSubKey(@"Software\ImageViewer.Tests", throwOnMissingSubKey: false);
    }

    private RegistrationState ShellState(string exe = Exe) =>
        ShellIntegrationService.GetShellState(Registry.CurrentUser, exe, _base);

    [Fact]
    public void Shell_menu_missing_new_archive_formats_is_outdated_until_registered_again()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        Assert.Equal(RegistrationState.None, ShellState());

        ShellIntegrationService.RegisterShell(Registry.CurrentUser, Exe, _base);
        Assert.Equal(RegistrationState.Current, ShellState());
        Assert.Equal(RegistrationState.None, ShellState(@"D:\Other\ImageViewer.exe")); // 다른 실행 파일의 등록은 건드리지 않는다

        // 예전 버전(ZIP · CBZ 만 지원)으로 등록한 상태: 7z · RAR 메뉴가 없다.
        Registry.CurrentUser.DeleteSubKeyTree(_base + @"\Classes\SystemFileAssociations\.7z", throwOnMissingSubKey: false);
        Registry.CurrentUser.DeleteSubKeyTree(_base + @"\Classes\SystemFileAssociations\.rar", throwOnMissingSubKey: false);
        Assert.Equal(RegistrationState.Outdated, ShellState());

        ShellIntegrationService.RegisterShell(Registry.CurrentUser, Exe, _base);
        Assert.Equal(RegistrationState.Current, ShellState());
        using var rar = Registry.CurrentUser.OpenSubKey(_base + @"\Classes\SystemFileAssociations\.rar\shell\ImageViewer\command");
        Assert.Equal(ShellIntegrationService.BuildCommand(Exe, background: false), rar?.GetValue(null));
    }

    [Fact]
    public void Shell_menu_with_an_old_label_is_outdated()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        ShellIntegrationService.RegisterShell(Registry.CurrentUser, Exe, _base);
        using (var key = Registry.CurrentUser.OpenSubKey(_base + @"\Classes\Directory\shell\ImageViewer", writable: true))
        {
            key!.SetValue(null, "ImageViewer에서 보기"); // 단축키 없는 예전 메뉴 이름
        }

        Assert.Equal(RegistrationState.Outdated, ShellState());
    }

    [Fact]
    public void Default_app_registration_missing_new_formats_is_outdated()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        Assert.Equal(RegistrationState.None, DefaultAppRegistration.GetState(Registry.CurrentUser, Exe, _base));

        DefaultAppRegistration.Register(Registry.CurrentUser, Exe, _base);
        Assert.Equal(RegistrationState.Current, DefaultAppRegistration.GetState(Registry.CurrentUser, Exe, _base));
        Assert.Equal(RegistrationState.None, DefaultAppRegistration.GetState(Registry.CurrentUser, @"D:\Other\ImageViewer.exe", _base));

        // 예전 버전 등록: .cbr 이 "연결 프로그램" 목록에 없다.
        using (var openWith = Registry.CurrentUser.OpenSubKey(_base + @"\Classes\.cbr\OpenWithProgids", writable: true))
        {
            openWith!.DeleteValue(DefaultAppRegistration.ArchiveProgId);
        }

        Assert.Equal(RegistrationState.Outdated, DefaultAppRegistration.GetState(Registry.CurrentUser, Exe, _base));

        // 기본 앱 설정 목록(Capabilities)에서 .7z 가 빠진 경우도 예전 등록이다.
        DefaultAppRegistration.Register(Registry.CurrentUser, Exe, _base);
        using (var files = Registry.CurrentUser.OpenSubKey(_base + @"\ImageViewer\Capabilities\FileAssociations", writable: true))
        {
            files!.DeleteValue(".7z");
        }

        Assert.Equal(RegistrationState.Outdated, DefaultAppRegistration.GetState(Registry.CurrentUser, Exe, _base));

        DefaultAppRegistration.Register(Registry.CurrentUser, Exe, _base);
        Assert.Equal(RegistrationState.Current, DefaultAppRegistration.GetState(Registry.CurrentUser, Exe, _base));
    }

    [Fact]
    public void Linux_desktop_entry_missing_new_mime_types_is_outdated()
    {
        using var temp = new TempFolder();
        const string exe = "/opt/imageviewer/ImageViewer";
        Assert.Equal(RegistrationState.None, LinuxDesktopRegistration.GetState(exe, temp.Path));

        LinuxDesktopRegistration.Register(exe, temp.Path);
        Assert.Equal(RegistrationState.Current, LinuxDesktopRegistration.GetState(exe, temp.Path));
        Assert.Equal(RegistrationState.None, LinuxDesktopRegistration.GetState("/other/ImageViewer", temp.Path));

        // 예전 버전이 쓴 파일: 7z MIME 타입이 없다.
        var path = LinuxDesktopRegistration.GetDesktopFilePath(temp.Path);
        File.WriteAllText(path, File.ReadAllText(path).Replace("application/x-7z-compressed;", string.Empty));
        Assert.Equal(RegistrationState.Outdated, LinuxDesktopRegistration.GetState(exe, temp.Path));
        Assert.False(LinuxDesktopRegistration.IsRegistered(exe, temp.Path));

        LinuxDesktopRegistration.Register(exe, temp.Path);
        Assert.Equal(RegistrationState.Current, LinuxDesktopRegistration.GetState(exe, temp.Path));
    }
}
