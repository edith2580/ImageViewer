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
    private enum DialogKeyUpAction
    {
        None,
        Activate,
        Close,
    }

    private readonly KeyUpActionGate<DialogKeyUpAction> _pendingKeyUpAction = new();

    public MessageBoxWindow()
    {
        InitializeComponent();
        AddHandler(KeyDownEvent, OnPreviewKeyDown, RoutingStrategies.Tunnel);
        AddHandler(KeyUpEvent, OnPreviewKeyUp, RoutingStrategies.Tunnel);
        Deactivated += (_, _) => _pendingKeyUpAction.Reset();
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
    /// Esc 는 "아니오"(닫기). 닫는 키는 KeyUp 에서 실행해 Wayland 에서 키 반복이 부모 창으로 새는 것을 방지한다.
    /// </summary>
    private void OnPreviewKeyDown(object? sender, KeyEventArgs e)
    {
        if (KeyboardHelper.IsCloseDialogKey(e.Key, e.KeyModifiers))
        {
            _pendingKeyUpAction.Arm(e.Key, DialogKeyUpAction.Close);
            e.Handled = true;
            return;
        }

        if (e.KeyModifiers != KeyModifiers.None)
        {
            _pendingKeyUpAction.CancelIfOtherKey(e.Key);
            return;
        }

        switch (GetKeyAction(e.Key))
        {
            case DialogKeyAction.FocusPrimary:
                _pendingKeyUpAction.CancelIfOtherKey(e.Key);
                PrimaryButton.Focus(NavigationMethod.Directional);
                e.Handled = true;
                break;
            case DialogKeyAction.FocusSecondary when IsYesNo:
                _pendingKeyUpAction.CancelIfOtherKey(e.Key);
                SecondaryButton.Focus(NavigationMethod.Directional);
                e.Handled = true;
                break;
            case DialogKeyAction.Toggle when IsYesNo:
                _pendingKeyUpAction.CancelIfOtherKey(e.Key);
                (SecondaryButton.IsFocused ? PrimaryButton : SecondaryButton).Focus(NavigationMethod.Directional);
                e.Handled = true;
                break;
            case DialogKeyAction.Activate:
                _pendingKeyUpAction.Arm(e.Key, DialogKeyUpAction.Activate);
                e.Handled = true;
                break;
            default:
                _pendingKeyUpAction.CancelIfOtherKey(e.Key);
                break;
        }
    }

    private void OnPreviewKeyUp(object? sender, KeyEventArgs e)
    {
        if (!_pendingKeyUpAction.TryConsume(e.Key, out var action))
        {
            return;
        }

        e.Handled = true;
        Close(action == DialogKeyUpAction.Activate && !(IsYesNo && SecondaryButton.IsFocused));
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
