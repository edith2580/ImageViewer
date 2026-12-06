using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using ImageViewer.Helpers;

namespace ImageViewer.Views;

/// <summary>대화 상자 안에서 키가 하는 일.</summary>
internal enum DialogKeyAction
{
    None,

    /// <summary>"예"(확인) 버튼으로 포커스.</summary>
    FocusPrimary,

    /// <summary>"아니오" 버튼으로 포커스.</summary>
    FocusSecondary,

    /// <summary>다른 버튼으로 포커스를 옮긴다.</summary>
    Toggle,

    /// <summary>포커스가 있는 버튼을 누른다.</summary>
    Activate,
}

public partial class MessageBoxWindow : Window
{
    public MessageBoxWindow()
    {
        InitializeComponent();
        AddHandler(KeyDownEvent, OnPreviewKeyDown, RoutingStrategies.Tunnel);
        Opened += (_, _) =>
        {
            Activate();

            // 키보드로 고를 수 있도록 처음부터 포커스 표시가 보이게 둔다.
            PrimaryButton.Focus(NavigationMethod.Directional);
        };
    }

    private bool IsYesNo => SecondaryButton.IsVisible;

    /// <summary>
    /// 키보드: ← / → 로 "예" / "아니오" 를 고르고(↑ / ↓ 는 서로 바꾸기) Enter · Space 로 포커스가 있는 버튼을 누른다.
    /// Esc 는 "아니오"(닫기). 기본 버튼(IsDefault)에 맡기면 포커스와 관계없이 Enter 가 항상 "예" 가 된다.
    /// </summary>
    private void OnPreviewKeyDown(object? sender, KeyEventArgs e)
    {
        if (KeyboardHelper.IsCloseDialogKey(e.Key, e.KeyModifiers))
        {
            Close(false);
            e.Handled = true;
            return;
        }

        if (e.KeyModifiers != KeyModifiers.None)
        {
            return;
        }

        switch (GetKeyAction(e.Key))
        {
            case DialogKeyAction.FocusPrimary:
                PrimaryButton.Focus(NavigationMethod.Directional);
                e.Handled = true;
                break;
            case DialogKeyAction.FocusSecondary when IsYesNo:
                SecondaryButton.Focus(NavigationMethod.Directional);
                e.Handled = true;
                break;
            case DialogKeyAction.Toggle when IsYesNo:
                (SecondaryButton.IsFocused ? PrimaryButton : SecondaryButton).Focus(NavigationMethod.Directional);
                e.Handled = true;
                break;
            case DialogKeyAction.Activate:
                Close(!(IsYesNo && SecondaryButton.IsFocused));
                e.Handled = true;
                break;
        }
    }

    internal static DialogKeyAction GetKeyAction(Key key) => key switch
    {
        Key.Left => DialogKeyAction.FocusPrimary,
        Key.Right => DialogKeyAction.FocusSecondary,
        Key.Up or Key.Down => DialogKeyAction.Toggle,
        Key.Enter or Key.Return or Key.Space => DialogKeyAction.Activate,
        _ => DialogKeyAction.None,
    };

    public static Task<bool> ShowAsync(Window? owner, string message, string title, bool isYesNo)
    {
        var dialog = new MessageBoxWindow
        {
            Title = title,
        };
        dialog.MessageText.Text = message;
        if (isYesNo)
        {
            dialog.PrimaryButton.Content = "예";
            dialog.SecondaryButton.IsVisible = true;
        }
        else
        {
            dialog.PrimaryButton.Content = "확인";
        }

        if (owner is { IsVisible: true })
        {
            return dialog.ShowDialog<bool>(owner);
        }

        var tcs = new TaskCompletionSource<bool>();
        dialog.WindowStartupLocation = WindowStartupLocation.CenterScreen;
        dialog.Closed += (_, _) => tcs.TrySetResult(false);
        dialog.Show();
        return tcs.Task;
    }

    private void OnPrimaryClick(object? sender, RoutedEventArgs e) => Close(true);

    private void OnSecondaryClick(object? sender, RoutedEventArgs e) => Close(false);
}
