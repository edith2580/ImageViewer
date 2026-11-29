using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.VisualTree;

namespace ImageViewer.Helpers;

/// <summary>메인 화면 단축키 정의 (구현 계획서 7장).</summary>
public enum ShortcutAction
{
    None,
    ToggleFullScreen,
    Exit,
    ToggleMenus,
    Previous,
    Next,
    OpenImageList,
    ModeOriginal,
    ModeFitWidth,
    ModeFitHeight,
    ModeFill,
    FilterNone,
    FilterSmooth,
    FilterSmoothSharpen,
    ZoomIn,
    ZoomOut,
    ToggleSlideShow,
    First,
    Last,
    PreviousPage,
    NextPage,
    PreviousSource,
    NextSource,
    RotateClockwise,
    RotateCounterClockwise,
    FlipHorizontal,
    FlipVertical,
    ToggleInfoPanel,
    ToggleComicMode,
    ToggleComicDirection,
    ToggleComicBlankPage,
    DeleteFile,
    Minimize,
    OpenSettings,
}

/// <summary>상단 메뉴바의 최상위 메뉴 대상.</summary>
public enum TopMenuTarget
{
    File,
    View,
    Filter,
    Slideshow,
    Settings,
}

public static class KeyboardHelper
{
    public static ShortcutAction GetAction(Key key, KeyModifiers modifiers)
    {
        if (modifiers.HasFlag(KeyModifiers.Alt) && key is Key.Enter or Key.Return)
        {
            return ShortcutAction.ToggleFullScreen;
        }

        // macOS 표준 전체 화면 전환 (Ctrl + Cmd + F)
        if (modifiers == (KeyModifiers.Control | KeyModifiers.Meta) && key == Key.F)
        {
            return ShortcutAction.ToggleFullScreen;
        }

        // macOS Command(Meta) 기본 단축키
        if (modifiers == KeyModifiers.Meta)
        {
            return key switch
            {
                Key.W or Key.Q => ShortcutAction.Exit,
                Key.M => ShortcutAction.Minimize,
                Key.OemComma => ShortcutAction.OpenSettings,
                Key.Back => ShortcutAction.DeleteFile,
                Key.OemPlus or Key.Add => ShortcutAction.ZoomIn,
                Key.OemMinus or Key.Subtract => ShortcutAction.ZoomOut,
                _ => ShortcutAction.None,
            };
        }

        // Ctrl/Alt/Meta 조합은 메뉴 · OS 기본 단축키에 양보한다 (단일 키 오작동 방지).
        if (modifiers.HasFlag(KeyModifiers.Control) ||
            modifiers.HasFlag(KeyModifiers.Alt) ||
            modifiers.HasFlag(KeyModifiers.Meta))
        {
            return ShortcutAction.None;
        }

        return key switch
        {
            Key.Escape => ShortcutAction.Exit,
            Key.Oem3 => ShortcutAction.ToggleMenus, // ` (백틱)
            Key.Left or Key.Up or Key.Back => ShortcutAction.Previous,
            Key.Right or Key.Down => ShortcutAction.Next,
            Key.PageUp => ShortcutAction.PreviousPage,   // 다중 페이지면 페이지, 아니면 이미지 이동
            Key.PageDown => ShortcutAction.NextPage,
            Key.OemOpenBrackets => ShortcutAction.PreviousSource,
            Key.OemCloseBrackets => ShortcutAction.NextSource,
            Key.R => ShortcutAction.RotateClockwise,
            Key.L => ShortcutAction.RotateCounterClockwise,
            Key.H => ShortcutAction.FlipHorizontal,
            Key.V => ShortcutAction.FlipVertical,
            Key.Tab => ShortcutAction.ToggleInfoPanel,
            Key.C => ShortcutAction.ToggleComicMode,
            Key.D => ShortcutAction.ToggleComicDirection,
            Key.B => ShortcutAction.ToggleComicBlankPage,
            Key.Home => ShortcutAction.First,
            Key.End => ShortcutAction.Last,
            Key.Enter or Key.Return => ShortcutAction.OpenImageList,
            Key.D0 or Key.NumPad0 => ShortcutAction.ModeOriginal,
            Key.D7 or Key.NumPad7 => ShortcutAction.ModeFitWidth,
            Key.D8 or Key.NumPad8 => ShortcutAction.ModeFitHeight,
            Key.D9 or Key.NumPad9 => ShortcutAction.ModeFill,
            Key.U => ShortcutAction.FilterNone,
            Key.I => ShortcutAction.FilterSmooth,
            Key.S => ShortcutAction.FilterSmoothSharpen,
            Key.OemPlus or Key.Add => ShortcutAction.ZoomIn,
            Key.OemMinus or Key.Subtract => ShortcutAction.ZoomOut,
            Key.Space => ShortcutAction.ToggleSlideShow,
            Key.Delete => ShortcutAction.DeleteFile,
            _ => ShortcutAction.None,
        };
    }

    /// <summary>
    /// 텍스트 입력이나 값 조절 컨트롤에 포커스가 있으면 메인 단축키를 적용하지 않는다.
    /// </summary>
    public static bool IsInputControlFocused(TopLevel? topLevel)
    {
        var focused = topLevel?.FocusManager?.GetFocusedElement();
        if (focused is TextBox or ComboBox or RangeBase)
        {
            return true;
        }

        return focused is Control c && c.FindAncestorOfType<ComboBox>() is not null;
    }

    /// <summary>대화 상자를 닫는 단축키인지 (Esc 또는 macOS Command+W).</summary>
    public static bool IsCloseDialogKey(Key key, KeyModifiers modifiers) =>
        IsCloseDialogKey(key, modifiers, OperatingSystem.IsMacOS());

    internal static bool IsCloseDialogKey(Key key, KeyModifiers modifiers, bool isMacOs) =>
        key == Key.Escape || (isMacOs && modifiers == KeyModifiers.Meta && key == Key.W);

    /// <summary>
    /// 상단 메뉴(파일 F · 보기 V · 필터 T · 슬라이드쇼 S · 설정 O) 단축키(Alt / Option + 문자)를 판별한다.
    /// macOS 의 Option 조합이나 한글 IME 환경에서도 안정적으로 동작하도록 PhysicalKey 도 함께 확인한다.
    /// </summary>
    public static TopMenuTarget? GetTopMenuTarget(Key key, PhysicalKey physicalKey, KeyModifiers modifiers)
    {
        if (modifiers != KeyModifiers.Alt)
        {
            return null;
        }

        return key switch
        {
            Key.F => TopMenuTarget.File,
            Key.V => TopMenuTarget.View,
            Key.T => TopMenuTarget.Filter,
            Key.S => TopMenuTarget.Slideshow,
            Key.O => TopMenuTarget.Settings,
            _ => physicalKey switch
            {
                PhysicalKey.F => TopMenuTarget.File,
                PhysicalKey.V => TopMenuTarget.View,
                PhysicalKey.T => TopMenuTarget.Filter,
                PhysicalKey.S => TopMenuTarget.Slideshow,
                PhysicalKey.O => TopMenuTarget.Settings,
                _ => null,
            },
        };
    }

    /// <summary>
    /// 메뉴 헤더 문자열(예: "정보(_A)...")에서 첫 번째 AccessKey('_' 다음 영문자)를 대문자로 추출한다.
    /// 이스케이프된 "__" 는 건너뛴다.
    /// </summary>
    public static char? ExtractAccessKey(object? header)
    {
        if (header is not string text)
        {
            return null;
        }

        for (var i = 0; i < text.Length - 1; i++)
        {
            if (text[i] != '_')
            {
                continue;
            }

            if (text[i + 1] == '_')
            {
                i++;
                continue;
            }

            var c = char.ToUpperInvariant(text[i + 1]);
            if (c is >= 'A' and <= 'Z')
            {
                return c;
            }
        }

        return null;
    }

    /// <summary>
    /// 키 입력에서 영문 AccessKey('A'..'Z')를 추출한다.
    /// macOS Option 조합이나 한글 IME 에서도 동작하도록 PhysicalKey 를 함께 확인한다.
    /// </summary>
    public static char? TryGetAsciiLetter(Key key, PhysicalKey physicalKey)
    {
        if (key is >= Key.A and <= Key.Z)
        {
            return (char)('A' + (key - Key.A));
        }

        return physicalKey switch
        {
            PhysicalKey.A => 'A',
            PhysicalKey.B => 'B',
            PhysicalKey.C => 'C',
            PhysicalKey.D => 'D',
            PhysicalKey.E => 'E',
            PhysicalKey.F => 'F',
            PhysicalKey.G => 'G',
            PhysicalKey.H => 'H',
            PhysicalKey.I => 'I',
            PhysicalKey.J => 'J',
            PhysicalKey.K => 'K',
            PhysicalKey.L => 'L',
            PhysicalKey.M => 'M',
            PhysicalKey.N => 'N',
            PhysicalKey.O => 'O',
            PhysicalKey.P => 'P',
            PhysicalKey.Q => 'Q',
            PhysicalKey.R => 'R',
            PhysicalKey.S => 'S',
            PhysicalKey.T => 'T',
            PhysicalKey.U => 'U',
            PhysicalKey.V => 'V',
            PhysicalKey.W => 'W',
            PhysicalKey.X => 'X',
            PhysicalKey.Y => 'Y',
            PhysicalKey.Z => 'Z',
            _ => null,
        };
    }

    /// <summary>
    /// 메뉴 항목을 클릭한 것과 동일하게 실행한다 (Click 핸들러 · Command · CheckBox 토글 모두 지원).
    /// </summary>
    public static void InvokeMenuItem(MenuItem item)
    {
        if (item.ToggleType == MenuItemToggleType.CheckBox && item.Command is null)
        {
            item.IsChecked = !item.IsChecked;
        }

        item.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, item));
    }
}
