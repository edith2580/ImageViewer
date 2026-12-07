using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using ImageViewer.Helpers;
using ImageViewer.ViewModels;

namespace ImageViewer.Views;

public partial class SettingsWindow : Window
{
    private enum DialogKeyUpAction
    {
        None,
        Close,
    }

    private readonly KeyUpActionGate<DialogKeyUpAction> _pendingKeyUpAction = new();

    public SettingsWindow(SettingsViewModel viewModel)
    {
        InitializeComponent();
        DataContext = viewModel;
        AddHandler(KeyDownEvent, OnPreviewKeyDown, RoutingStrategies.Tunnel);
        AddHandler(KeyUpEvent, OnPreviewKeyUp, RoutingStrategies.Tunnel);
        Deactivated += (_, _) => _pendingKeyUpAction.Reset();
        Opened += (_, _) =>
        {
            Activate();
            OkButton.Focus();
        };
    }

    private void OnPreviewKeyDown(object? sender, KeyEventArgs e)
    {
        if (KeyboardHelper.IsCloseDialogKey(e.Key, e.KeyModifiers))
        {
            _pendingKeyUpAction.Arm(e.Key, DialogKeyUpAction.Close);
            e.Handled = true;
        }
        else
        {
            _pendingKeyUpAction.CancelIfOtherKey(e.Key);
        }
    }

    private void OnPreviewKeyUp(object? sender, KeyEventArgs e)
    {
        if (!_pendingKeyUpAction.TryConsume(e.Key, out var action))
        {
            return;
        }

        e.Handled = true;
        if (action == DialogKeyUpAction.Close)
        {
            Close(false);
        }
    }

    private void OnOk(object? sender, RoutedEventArgs e) => Close(true);

    private void OnCancel(object? sender, RoutedEventArgs e) => Close(false);
}
