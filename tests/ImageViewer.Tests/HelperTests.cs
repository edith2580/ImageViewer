using Avalonia.Input;
using ImageViewer.Helpers;

namespace ImageViewer.Tests;

public class NaturalStringComparerTests
{
    [Fact]
    public void Sorts_numbers_by_value()
    {
        var names = new List<string> { "image10.jpg", "image2.jpg", "image1.jpg", "Image3.jpg" };
        names.Sort(NaturalStringComparer.Instance);
        Assert.Equal(["image1.jpg", "image2.jpg", "Image3.jpg", "image10.jpg"], names);
    }

    [Fact]
    public void Handles_korean_spaces_and_special_characters()
    {
        var names = new List<string> { "사진 10.png", "사진 2.png", "가나다.png", "[표지] 01.png" };
        names.Sort(NaturalStringComparer.Instance);
        Assert.Equal("사진 2.png", names[^2]);
        Assert.Equal("사진 10.png", names[^1]);
    }

    [Fact]
    public void Leading_zeros_compare_by_value()
    {
        Assert.True(NaturalStringComparer.Instance.Compare("p002", "p10") < 0);
        Assert.True(NaturalStringComparer.Instance.Compare("p01", "p1") < 0);
        Assert.Equal(0, NaturalStringComparer.Instance.Compare("same", "same"));
    }

    [Fact]
    public void Matches_windows_explorer_order_for_mixed_scripts()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        var names = new List<string> { "漢子", "가나다", "abc", "[표지]", "2", "10" };
        names.Sort(NaturalStringComparer.Instance);
        Assert.Equal(["[표지]", "2", "10", "abc", "가나다", "漢子"], names);
    }
}

public class FileSizeHelperTests
{
    [Theory]
    [InlineData(0, "0 B")]
    [InlineData(1023, "1023 B")]
    [InlineData(850 * 1024, "850 KB")]
    [InlineData(2_202_010, "2.1 MB")]
    [InlineData(-1, "-")]
    public void Formats(long bytes, string expected) => Assert.Equal(expected, FileSizeHelper.Format(bytes));
}

public class ImageFormatHelperTests
{
    [Theory]
    [InlineData("a.JPG", true)]
    [InlineData("b.webp", true)]
    [InlineData("c.heic", true)]
    [InlineData("d.svg", false)]
    [InlineData("e.txt", false)]
    [InlineData("noext", false)]
    public void Extension_filter(string name, bool expected) =>
        Assert.Equal(expected, ImageFormatHelper.IsSupportedExtension(name));

    [Theory]
    [InlineData("<svg xmlns=\"http://www.w3.org/2000/svg\"/>", true)]
    [InlineData("  \r\n<?xml version=\"1.0\"?>", true)]
    [InlineData("%!PS-Adobe-3.0", true)]
    [InlineData("%PDF-1.7", true)]
    public void Detects_script_or_document_headers(string header, bool expected) =>
        Assert.Equal(expected, ImageFormatHelper.LooksLikeScriptOrDocument(System.Text.Encoding.UTF8.GetBytes(header)));

    [Fact]
    public void Png_header_is_not_script()
    {
        byte[] png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        Assert.False(ImageFormatHelper.LooksLikeScriptOrDocument(png));
    }

    [Fact]
    public void Zip_detection() =>
        Assert.True(ImageFormatHelper.IsArchiveFile(@"D:\Archives\images.ZIP") && ImageFormatHelper.IsArchiveFile("comic.cbz"));
}

public class CommandLineHelperTests
{
    [Fact]
    public void Drive_root_with_broken_quote_is_repaired()
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        // 탐색기가 "D:\" 를 "%1" 로 넘기면 D:" 로 들어온다.
        var path = CommandLineHelper.NormalizePath("C:\"");
        Assert.Equal(@"C:\", path);
    }

    [Fact]
    public void Existing_folder_is_accepted()
    {
        var dir = Path.GetTempPath();
        var options = CommandLineHelper.Parse([dir]);
        Assert.Null(options.Error);
        Assert.Equal(Path.GetFullPath(dir), options.Path);
    }

    [Fact]
    public void Missing_path_reports_error()
    {
        var missing = Path.Combine(Path.GetTempPath(), "iv-missing-" + Guid.NewGuid().ToString("N"));
        var options = CommandLineHelper.Parse([missing]);
        Assert.Null(options.Path);
        Assert.NotNull(options.Error);
    }

    [Fact]
    public void Shell_switches_are_parsed()
    {
        var options = CommandLineHelper.Parse(["--register-shell"]);
        Assert.True(options.RegisterShell);
        Assert.False(options.UnregisterShell);
        Assert.Null(options.Path);
    }
}

public class KeyboardHelperTests
{
    [Theory]
    [InlineData(Key.Left, ShortcutAction.Previous)]
    [InlineData(Key.Up, ShortcutAction.Previous)]
    [InlineData(Key.Right, ShortcutAction.Next)]
    [InlineData(Key.Down, ShortcutAction.Next)]
    [InlineData(Key.Enter, ShortcutAction.OpenImageList)]
    [InlineData(Key.Escape, ShortcutAction.Exit)]
    [InlineData(Key.Oem3, ShortcutAction.ToggleMenus)]
    [InlineData(Key.D0, ShortcutAction.ModeOriginal)]
    [InlineData(Key.D7, ShortcutAction.ModeFitWidth)]
    [InlineData(Key.D8, ShortcutAction.ModeFitHeight)]
    [InlineData(Key.D9, ShortcutAction.ModeFill)]
    [InlineData(Key.U, ShortcutAction.FilterNone)]
    [InlineData(Key.I, ShortcutAction.FilterSmooth)]
    [InlineData(Key.S, ShortcutAction.FilterSmoothSharpen)]
    [InlineData(Key.OemPlus, ShortcutAction.ZoomIn)]
    [InlineData(Key.OemMinus, ShortcutAction.ZoomOut)]
    [InlineData(Key.Space, ShortcutAction.ToggleSlideShow)]
    public void Maps_plan_shortcuts(Key key, ShortcutAction expected) =>
        Assert.Equal(expected, KeyboardHelper.GetAction(key, KeyModifiers.None));

    [Fact]
    public void Alt_enter_toggles_full_screen() =>
        Assert.Equal(ShortcutAction.ToggleFullScreen, KeyboardHelper.GetAction(Key.Enter, KeyModifiers.Alt));

    [Fact]
    public void Ctrl_combinations_are_left_to_menus() =>
        Assert.Equal(ShortcutAction.None, KeyboardHelper.GetAction(Key.O, KeyModifiers.Control));

    [Theory]
    [InlineData(Key.W, ShortcutAction.Exit)]
    [InlineData(Key.Q, ShortcutAction.Exit)]
    [InlineData(Key.M, ShortcutAction.Minimize)]
    [InlineData(Key.OemComma, ShortcutAction.OpenSettings)]
    [InlineData(Key.Back, ShortcutAction.DeleteFile)]
    [InlineData(Key.OemPlus, ShortcutAction.ZoomIn)]
    [InlineData(Key.OemMinus, ShortcutAction.ZoomOut)]
    public void Mac_command_shortcuts_map_to_expected_actions(Key key, ShortcutAction expected) =>
        Assert.Equal(expected, KeyboardHelper.GetAction(key, KeyModifiers.Meta));

    [Fact]
    public void Ctrl_cmd_f_toggles_full_screen() =>
        Assert.Equal(ShortcutAction.ToggleFullScreen, KeyboardHelper.GetAction(Key.F, KeyModifiers.Control | KeyModifiers.Meta));

    [Theory]
    [InlineData(Key.H)]
    [InlineData(Key.C)]
    [InlineData(Key.R)]
    [InlineData(Key.S)]
    [InlineData(Key.D0)]
    [InlineData(Key.O)]
    public void Unmapped_meta_combinations_do_not_trigger_single_key_shortcuts(Key key) =>
        Assert.Equal(ShortcutAction.None, KeyboardHelper.GetAction(key, KeyModifiers.Meta));

    [Theory]
    [InlineData(Key.Enter, KeyModifiers.None, DeferredDialogAction.OpenImageList)]
    [InlineData(Key.Delete, KeyModifiers.None, DeferredDialogAction.DeleteFile)]
    [InlineData(Key.Back, KeyModifiers.Meta, DeferredDialogAction.DeleteFile)]
    [InlineData(Key.OemComma, KeyModifiers.Meta, DeferredDialogAction.OpenSettings)]
    [InlineData(Key.O, KeyModifiers.Control, DeferredDialogAction.OpenFile)]
    [InlineData(Key.O, KeyModifiers.Meta, DeferredDialogAction.OpenFile)]
    [InlineData(Key.O, KeyModifiers.Control | KeyModifiers.Shift, DeferredDialogAction.OpenFolder)]
    [InlineData(Key.O, KeyModifiers.Meta | KeyModifiers.Shift, DeferredDialogAction.OpenFolder)]
    [InlineData(Key.Enter, KeyModifiers.Alt, DeferredDialogAction.None)]
    [InlineData(Key.Right, KeyModifiers.None, DeferredDialogAction.None)]
    [InlineData(Key.Escape, KeyModifiers.None, DeferredDialogAction.None)]
    public void Deferred_dialog_shortcuts_are_identified(Key key, KeyModifiers modifiers, DeferredDialogAction expected) =>
        Assert.Equal(expected, KeyboardHelper.GetDeferredDialogAction(key, modifiers));

    [Fact]
    public void Key_up_action_gate_fires_once_on_matching_key_up_after_repeats()
    {
        var gate = new KeyUpActionGate<DeferredDialogAction>();

        // KeyDown 전의 뜬금없는 KeyUp 은 무시한다
        Assert.False(gate.TryConsume(Key.Enter, out _));

        // 키를 길게 눌러 KeyDown 이 반복되어도 KeyUp 때 한 번만 실행된다
        gate.Arm(Key.Enter, DeferredDialogAction.OpenImageList);
        gate.Arm(Key.Enter, DeferredDialogAction.OpenImageList);
        Assert.True(gate.HasPending);

        Assert.True(gate.TryConsume(Key.Enter, out var action));
        Assert.Equal(DeferredDialogAction.OpenImageList, action);
        Assert.False(gate.HasPending);
        Assert.False(gate.TryConsume(Key.Enter, out _));
    }

    [Fact]
    public void Key_up_action_gate_cancels_on_other_non_modifier_key_or_reset()
    {
        var gate = new KeyUpActionGate<DeferredDialogAction>();

        // 조합키(Ctrl/Shift) 자체의 KeyDown 은 예약을 취소하지 않는다
        gate.Arm(Key.O, DeferredDialogAction.OpenFile);
        gate.CancelIfOtherKey(Key.LeftCtrl);
        Assert.True(gate.HasPending);

        // 다른 일반 키가 눌리면 예약을 취소한다
        gate.CancelIfOtherKey(Key.Down);
        Assert.False(gate.HasPending);
        Assert.False(gate.TryConsume(Key.O, out _));

        // 창 비활성화(Reset) 시에도 예약을 취소한다
        gate.Arm(Key.Enter, DeferredDialogAction.OpenImageList);
        gate.Reset();
        Assert.False(gate.TryConsume(Key.Enter, out _));
    }

    [Fact]
    public void Close_dialog_key_supports_escape_and_macos_cmd_w()
    {
        Assert.True(KeyboardHelper.IsCloseDialogKey(Key.Escape, KeyModifiers.None, isMacOs: false));
        Assert.True(KeyboardHelper.IsCloseDialogKey(Key.W, KeyModifiers.Meta, isMacOs: true));
        Assert.False(KeyboardHelper.IsCloseDialogKey(Key.W, KeyModifiers.Meta, isMacOs: false));
        Assert.False(KeyboardHelper.IsCloseDialogKey(Key.W, KeyModifiers.None, isMacOs: true));
    }

    [Theory]
    [InlineData(Key.F, PhysicalKey.F, TopMenuTarget.File)]
    [InlineData(Key.V, PhysicalKey.V, TopMenuTarget.View)]
    [InlineData(Key.T, PhysicalKey.T, TopMenuTarget.Filter)]
    [InlineData(Key.S, PhysicalKey.S, TopMenuTarget.Slideshow)]
    [InlineData(Key.O, PhysicalKey.O, TopMenuTarget.Settings)]
    // macOS Option 조합 또는 한글 IME 에서 Key 가 달라져도 PhysicalKey 로 인식
    [InlineData(Key.None, PhysicalKey.F, TopMenuTarget.File)]
    [InlineData(Key.None, PhysicalKey.O, TopMenuTarget.Settings)]
    public void Alt_or_option_menu_keys_map_to_top_menu_targets(Key key, PhysicalKey physicalKey, TopMenuTarget expected) =>
        Assert.Equal(expected, KeyboardHelper.GetTopMenuTarget(key, physicalKey, KeyModifiers.Alt));

    [Fact]
    public void Top_menu_targets_require_exact_alt_modifier()
    {
        Assert.Null(KeyboardHelper.GetTopMenuTarget(Key.F, PhysicalKey.F, KeyModifiers.None));
        Assert.Null(KeyboardHelper.GetTopMenuTarget(Key.F, PhysicalKey.F, KeyModifiers.Meta));
        Assert.Null(KeyboardHelper.GetTopMenuTarget(Key.F, PhysicalKey.F, KeyModifiers.Control | KeyModifiers.Alt));
    }

    [Theory]
    [InlineData("정보(_A)...", 'A')]
    [InlineData("단축키 안내(_K)", 'K')]
    [InlineData("설정(_S)...", 'S')]
    [InlineData("폴더 열기(_D)...", 'D')]
    [InlineData("이스케이프__언더바(_X)", 'X')]
    [InlineData("단축키 없음", null)]
    public void Extracts_access_key_from_menu_header(string header, char? expected) =>
        Assert.Equal(expected, KeyboardHelper.ExtractAccessKey(header));

    [Theory]
    [InlineData(Key.A, PhysicalKey.A, 'A')]
    [InlineData(Key.None, PhysicalKey.A, 'A')]
    [InlineData(Key.None, PhysicalKey.K, 'K')]
    [InlineData(Key.Enter, PhysicalKey.Enter, null)]
    public void Extracts_ascii_letter_from_key_or_physical_key(Key key, PhysicalKey physicalKey, char? expected) =>
        Assert.Equal(expected, KeyboardHelper.TryGetAsciiLetter(key, physicalKey));

    [Fact]
    public void Invoke_menu_item_handles_click_command_and_checkbox_toggle()
    {
        // 1) Click 이벤트만 있는 항목 (정보, 단축키 안내 등)
        var clickCount = 0;
        var clickItem = new Avalonia.Controls.MenuItem();
        clickItem.Click += (_, _) => clickCount++;
        KeyboardHelper.InvokeMenuItem(clickItem);
        Assert.Equal(1, clickCount);

        // 2) Command + CommandParameter 가 있는 항목 (설정, 보기 모드 등)
        object? receivedParam = null;
        var commandCount = 0;
        var commandItem = new Avalonia.Controls.MenuItem
        {
            Command = new CommunityToolkit.Mvvm.Input.RelayCommand<object?>(p =>
            {
                commandCount++;
                receivedParam = p;
            }),
            CommandParameter = "Original",
        };
        KeyboardHelper.InvokeMenuItem(commandItem);
        Assert.Equal(1, commandCount);
        Assert.Equal("Original", receivedParam);

        // 3) Command 없이 ToggleType=CheckBox 만 있는 항목 (썸네일 표시, 반복 재생 등)
        var toggleItem = new Avalonia.Controls.MenuItem
        {
            ToggleType = Avalonia.Controls.MenuItemToggleType.CheckBox,
            IsChecked = false,
        };
        KeyboardHelper.InvokeMenuItem(toggleItem);
        Assert.True(toggleItem.IsChecked);
    }

    [Theory]
    [InlineData("Cmd+O", Key.O, KeyModifiers.Meta)]
    [InlineData("Cmd+Shift+O", Key.O, KeyModifiers.Meta | KeyModifiers.Shift)]
    [InlineData("Cmd+D0", Key.D0, KeyModifiers.Meta)]
    [InlineData("Cmd+NumPad0", Key.NumPad0, KeyModifiers.Meta)]
    [InlineData("Cmd+Q", Key.Q, KeyModifiers.Meta)]
    public void Avalonia_cmd_key_gestures_parse_to_meta(string gesture, Key expectedKey, KeyModifiers expectedModifiers)
    {
        var parsed = KeyGesture.Parse(gesture);
        Assert.Equal(expectedKey, parsed.Key);
        Assert.Equal(expectedModifiers, parsed.KeyModifiers);
    }

    [Fact]
    public void Shortcuts_window_builds_macos_shortcuts_without_windows_ctrl_labels()
    {
        var groups = ImageViewer.Views.ShortcutsWindow.BuildGroups(ImageViewer.Views.ShortcutPlatform.MacOS);
        var keys = groups.SelectMany(g => g.Items).Select(i => i.Key).ToArray();

        Assert.Contains("⌘ + O", keys);
        Assert.Contains("⌘ + ⇧ + O", keys);
        Assert.Contains("⌘ + W / Esc", keys);
        Assert.Contains("⌘ + Q", keys);
        Assert.Contains("⌘ + M", keys);
        Assert.Contains("⌘ + ,", keys);
        Assert.Contains("⌘ + 0", keys);
        Assert.Contains("⌘ + 휠", keys);
        Assert.Contains("⌘ + ⌫", keys);
        Assert.DoesNotContain(keys, k => k.Contains("Ctrl", StringComparison.Ordinal));
        Assert.Equal("macOS 단축키 기준", ImageViewer.Views.ShortcutsWindow.GetPlatformNotice(ImageViewer.Views.ShortcutPlatform.MacOS));
    }

    [Theory]
    [InlineData(ImageViewer.Views.ShortcutPlatform.Windows, "Windows 단축키 기준")]
    [InlineData(ImageViewer.Views.ShortcutPlatform.Linux, "Linux 단축키 기준")]
    public void Shortcuts_window_builds_windows_and_linux_shortcuts_without_macos_command_symbols(
        ImageViewer.Views.ShortcutPlatform platform, string expectedNotice)
    {
        var groups = ImageViewer.Views.ShortcutsWindow.BuildGroups(platform);
        var keys = groups.SelectMany(g => g.Items).Select(i => i.Key).ToArray();

        Assert.Contains("Alt + Enter", keys);
        Assert.Contains("Ctrl + O", keys);
        Assert.Contains("Ctrl + Shift + O", keys);
        Assert.Contains("Ctrl + 0", keys);
        Assert.Contains("Ctrl + 휠", keys);
        Assert.Contains("Del", keys);
        Assert.DoesNotContain(keys, k => k.Contains('⌘'));
        Assert.Equal(expectedNotice, ImageViewer.Views.ShortcutsWindow.GetPlatformNotice(platform));
    }
}

public class WheelScrollFilterTests
{
    [Fact]
    public void Zero_vertical_delta_does_not_trigger_navigation()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: true);
        Assert.Equal(0, filter.Process(0.0, 0));
        Assert.Equal(0, filter.Process(0.0, 16));
    }

    [Fact]
    public void Discrete_windows_wheel_triggers_immediately_even_on_fast_clicks()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: false);

        Assert.Equal(-1, filter.Process(-1.0, 0));
        Assert.Equal(-1, filter.Process(-1.0, 25));
        Assert.Equal(-1, filter.Process(-1.0, 50));
        Assert.Equal(1, filter.Process(1.0, 75));
    }

    [Fact]
    public void Mos_single_notch_ease_out_curve_triggers_exactly_one_step()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: true);
        double[] mosFrames =
        [
            -0.50, -0.44, -0.39, -0.34, -0.29, -0.25, -0.21, -0.18,
            -0.15, -0.12, -0.10, -0.08, -0.06, -0.05, -0.04, -0.03,
            -0.02, -0.02, -0.01, -0.01
        ];

        var steps = 0;
        long t = 0;
        foreach (var d in mosFrames)
        {
            steps += filter.Process(d, t);
            t += 16;
        }

        Assert.Equal(-1, steps);
    }

    [Fact]
    public void Mos_single_notch_with_ramp_up_and_large_step_still_triggers_one_step()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: true);
        double[] mosFrames =
        [
            -0.08, -0.35, -0.75, -1.15, -1.20, -1.08, -0.92, -0.76,
            -0.61, -0.48, -0.36, -0.26, -0.18, -0.12, -0.08, -0.05,
            -0.03, -0.02, -0.01
        ];

        var steps = 0;
        long t = 0;
        foreach (var d in mosFrames)
        {
            steps += filter.Process(d, t);
            t += 16;
        }

        Assert.Equal(-1, steps);
    }

    [Fact]
    public void Mos_second_notch_during_deceleration_tail_triggers_second_step()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: true);
        // 1번째 칸 감속 중 144ms 시점에 2번째 칸 클릭으로 재가속 발생
        double[] frames =
        [
            -0.50, -0.42, -0.34, -0.26, -0.20, -0.15, -0.11, -0.08, -0.06,
            -0.55, -0.45, -0.35, -0.26, -0.18, -0.12, -0.08, -0.04, -0.02
        ];

        var steps = 0;
        long t = 0;
        foreach (var d in frames)
        {
            steps += filter.Process(d, t);
            t += 16;
        }

        Assert.Equal(-2, steps);
    }

    [Fact]
    public void Direction_reversal_during_mos_tail_responds_immediately()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: true);

        Assert.Equal(-1, filter.Process(-0.45, 0));
        Assert.Equal(0, filter.Process(-0.35, 16));
        Assert.Equal(0, filter.Process(-0.22, 32));
        // 반대 방향 스크롤 즉시 반응
        Assert.Equal(1, filter.Process(0.30, 48));
    }

    [Fact]
    public void Trackpad_steady_scroll_steps_rhythmically_and_stops_on_momentum_decay()
    {
        var filter = WheelStepFilter.CreateForNavigation(isMacOs: true);
        var activeSteps = 0;
        long t = 0;

        // 0.5초간 일정 속도로 드래그
        for (var i = 0; i < 32; i++)
        {
            activeSteps += filter.Process(-0.35, t);
            t += 16;
        }

        Assert.InRange(activeSteps, -4, -2);

        // 손가락을 뗀 뒤 관성 감속 꼬리에서는 추가 이동 없음
        double[] inertiaTail = [-0.24, -0.18, -0.13, -0.09, -0.06, -0.03, -0.01];
        var tailSteps = 0;
        foreach (var d in inertiaTail)
        {
            tailSteps += filter.Process(d, t);
            t += 16;
        }

        Assert.Equal(0, tailSteps);
    }

    [Fact]
    public void Zoom_filter_normalizes_mos_single_notch_to_one_step()
    {
        var filter = WheelStepFilter.CreateForZoom(isMacOs: true);
        double[] mosFrames = [0.45, 0.38, 0.31, 0.25, 0.19, 0.14, 0.10, 0.07, 0.04, 0.02, 0.01];

        var steps = 0;
        long t = 0;
        foreach (var d in mosFrames)
        {
            steps += filter.Process(d, t);
            t += 16;
        }

        Assert.Equal(1, steps);
    }

    [Fact]
    public void Continuous_scroll_helper_scales_macos_and_supports_horizontal_trackpad_swipe()
    {
        Assert.Equal(1.0, WheelScrollHelper.ScaleContinuousDelta(1.0, isMacOs: false));
        Assert.InRange(WheelScrollHelper.ScaleContinuousDelta(1.0, isMacOs: true), 0.3, 0.6);

        var horizontalDelta = WheelScrollHelper.GetHorizontalStripDelta(new Avalonia.Vector(-2.0, 0.1), isMacOs: true);
        Assert.True(horizontalDelta < 0);
    }
}
