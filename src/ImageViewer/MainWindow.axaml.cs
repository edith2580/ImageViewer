using System.ComponentModel;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Input.Platform;
using Avalonia.Interactivity;
using Avalonia.Platform.Storage;
using Avalonia.Styling;
using Avalonia.Threading;
using Avalonia.VisualTree;
using ImageViewer.Helpers;
using ImageViewer.Models;
using ImageViewer.Services.Color;
using ImageViewer.ViewModels;
using ImageViewer.Views;

namespace ImageViewer;

public partial class MainWindow : Window
{
    private readonly MainViewModel _vm;

    // 이미지 좌상단 위치 (표시 영역 기준, DIP)
    private double _offsetX;
    private double _offsetY;

    // 마지막으로 배치에 사용한 크기 (크기 변경 시 화면 중심을 유지하기 위해 보관)
    private double _lastImageWidth;
    private double _lastImageHeight;
    private double _lastViewportWidth;
    private double _lastViewportHeight;

    private Point? _zoomAnchor;
    private Point _dragStart;
    private double _dragStartOffsetX;
    private double _dragStartOffsetY;
    private bool _isDragging;

    // 전체 화면 전환 전 상태
    private WindowState _restoreState;
    private PixelPoint _macRestorePosition;
    private double _macRestoreWidth;
    private double _macRestoreHeight;
    private MacFullScreenHelper.NsRect? _macRestoreFrame;
    private bool _macInFullScreen;

    // 휠 / 트랙패드 / Mos 부드러운 스크롤 자동 정규화 필터
    private readonly WheelStepFilter _navWheelFilter = WheelStepFilter.CreateForNavigation();
    private readonly WheelStepFilter _zoomWheelFilter = WheelStepFilter.CreateForZoom();

    // 고정 해제된 상단 · 하단 바를 불러내는 영역 = 각 바가 차지하는 높이 (DIP).
    private const double MinRevealZone = 24;
    private double _topBarExtent = 70;     // 타이틀바 32 + 메뉴바 38
    private double _bottomBarExtent = 170; // 컨트롤 줄 + 썸네일 + 아래 여백
    private bool _menuHover;
    private bool _barHover;
    private bool _openingTopMenu;
    private MenuItem? _pendingTopMenu;
    private readonly KeyUpActionGate<DeferredDialogAction> _pendingKeyUpAction = new();

    public MainWindow(MainViewModel viewModel)
    {
        InitializeComponent();
        _vm = viewModel;
        DataContext = viewModel;

        var isMac = OperatingSystem.IsMacOS();
        MacCaptionPanel.IsVisible = isMac;
        WinCaptionPanel.IsVisible = !isMac;
        if (isMac)
        {
            ApplyMacMenuGestures();
        }

        // 전체 화면에서 Avalonia 의 타이틀바 팝오버가 직접 그린 상단 바와 겹치지 않게 한다 (MainWindow.axaml 참고).
        if (Resources.TryGetResource("NoDrawnDecorations", null, out var decorations) && decorations is ControlTheme theme)
        {
            WindowDecorationsTheme = theme;
        }

        // Linux(X11/Ubuntu)에서는 ExtendClientAreaToDecorationsHint만으로 OS 기본 타이틀바가 숨겨지지 않으므로
        // SystemDecorations.None으로 중복 타이틀바를 제거하고 가장자리 리사이즈를 직접 처리한다.
        if (OperatingSystem.IsLinux())
        {
            WindowDecorations = WindowDecorations.None;
            AddHandler(PointerPressedEvent, OnLinuxResizePointerPressed, RoutingStrategies.Tunnel);
        }

        _vm.LayoutChanged += OnLayoutChanged;
        _vm.PropertyChanged += OnViewModelPropertyChanged;

        TopMenu.Closed += (_, _) =>
        {
            if (_openingTopMenu)
            {
                return;
            }

            _pendingTopMenu = null;
            if (!OwnedWindows.Any(w => w.IsVisible))
            {
                Viewport.Focus();
            }

            UpdateChrome(allowHide: true);
        };

        // 드롭다운 Popup 내부 MenuItem 에 포커스가 옮겨진 상태에서도 하위 단축키 · 상단 메뉴 전환 · Esc 가 동작하게 한다.
        foreach (var topItem in TopMenu.Items.OfType<MenuItem>())
        {
            foreach (var child in topItem.Items.OfType<MenuItem>())
            {
                child.AddHandler(KeyDownEvent, OnMenuKeyDown, RoutingStrategies.Tunnel);
            }
        }

        TopBar.SizeChanged += (_, _) =>
        {
            if (TopBar.Bounds.Height > 0)
            {
                _topBarExtent = TopBar.Bounds.Height;
            }
        };
        BottomBar.SizeChanged += (_, _) =>
        {
            if (BottomBar.Bounds.Height > 0)
            {
                _bottomBarExtent = BottomBar.Bounds.Height + BottomBar.Margin.Bottom;
            }

            UpdateChrome(allowHide: false);
        };

        // 하단 바는 숨겨져 있다가 나타나므로, 나타날 때와 썸네일 줄 폭이 바뀔 때(창 크기 변경) 현재 썸네일을 가운데로 맞춘다.
        BottomBar.PropertyChanged += (_, e) =>
        {
            if (e.Property == IsVisibleProperty && BottomBar.IsVisible)
            {
                Dispatcher.UIThread.Post(ScrollThumbnailIntoView, DispatcherPriority.Loaded);
            }
        };
        ThumbnailList.SizeChanged += (_, e) =>
        {
            if (e.WidthChanged)
            {
                Dispatcher.UIThread.Post(ScrollThumbnailIntoView, DispatcherPriority.Loaded);
            }
        };
        ComicThumbnailList.SizeChanged += (_, e) =>
        {
            if (e.WidthChanged)
            {
                Dispatcher.UIThread.Post(ScrollThumbnailIntoView, DispatcherPriority.Loaded);
            }
        };

        Viewport.SizeChanged += (_, _) => UpdateViewport();

        AddHandler(KeyDownEvent, OnPreviewKeyDown, RoutingStrategies.Tunnel);
        AddHandler(KeyUpEvent, OnPreviewKeyUp, RoutingStrategies.Tunnel);
        Deactivated += (_, _) => _pendingKeyUpAction.Reset();
        AddHandler(PointerEnteredEvent, OnWindowPointerMoved, RoutingStrategies.Tunnel);
        AddHandler(PointerMovedEvent, OnWindowPointerMoved, RoutingStrategies.Tunnel);
        PointerExited += OnWindowPointerExited;
        AddHandler(DragDrop.DragEnterEvent, OnDragOver, RoutingStrategies.Tunnel | RoutingStrategies.Bubble);
        AddHandler(DragDrop.DragOverEvent, OnDragOver, RoutingStrategies.Tunnel | RoutingStrategies.Bubble);
        AddHandler(DragDrop.DropEvent, OnDrop, RoutingStrategies.Tunnel | RoutingStrategies.Bubble);

        TopBar.AddHandler(PointerPressedEvent, OnTopBarPointerPressed, RoutingStrategies.Bubble);
        Viewport.AddHandler(PointerWheelChangedEvent, OnViewportPointerWheelChanged, RoutingStrategies.Tunnel);
        Viewport.AddHandler(PointerPressedEvent, OnViewportPointerPressed, RoutingStrategies.Bubble);
        Viewport.AddHandler(PointerMovedEvent, OnViewportPointerMoved, RoutingStrategies.Bubble);
        Viewport.AddHandler(PointerReleasedEvent, OnViewportPointerReleased, RoutingStrategies.Bubble);
        Viewport.PointerCaptureLost += OnViewportPointerCaptureLost;
        InfoPanel.AddHandler(PointerPressedEvent, OnInfoPanelPointerPressed, RoutingStrategies.Bubble);

        ThumbnailList.AddHandler(PointerWheelChangedEvent, OnThumbnailPointerWheelChanged, RoutingStrategies.Tunnel);
        ThumbnailList.AddHandler(PointerPressedEvent, OnThumbnailPointerPressed, RoutingStrategies.Tunnel);
        ComicThumbnailList.AddHandler(PointerWheelChangedEvent, OnComicThumbnailPointerWheelChanged, RoutingStrategies.Tunnel);
        ComicThumbnailList.AddHandler(PointerPressedEvent, OnComicThumbnailPointerPressed, RoutingStrategies.Tunnel);

        PropertyChanged += (_, e) =>
        {
            if (e.Property == WindowStateProperty)
            {
                OnWindowStateChanged(WindowState);
            }
            else if (e.Property == OffScreenMarginProperty)
            {
                UpdateMaximizedMargin();
            }
        };
        ScalingChanged += (_, _) => UpdateViewport();

        RestoreWindowPlacement();

        Opened += (_, _) =>
        {
            UpdateChrome(allowHide: true);
            Viewport.Focus();
            UpdateViewport();
            RefreshDisplayColor();
        };
        Closing += OnClosing;

        // 화면 색 관리: 창이 다른 모니터로 옮겨 가거나, 다시 활성화될 때(색 설정을 바꾸고 돌아온 경우) 모니터 프로필을 다시 읽는다.
        _displayColorTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(400) };
        _displayColorTimer.Tick += (_, _) =>
        {
            _displayColorTimer.Stop();
            RefreshDisplayColor();
        };
        PositionChanged += (_, _) => ScheduleDisplayColorRefresh();
        ScalingChanged += (_, _) => ScheduleDisplayColorRefresh();
        Activated += (_, _) => ScheduleDisplayColorRefresh();
    }

    private readonly DispatcherTimer _displayColorTimer;

    private void ScheduleDisplayColorRefresh()
    {
        _displayColorTimer.Stop();
        _displayColorTimer.Start();
    }

    private void RefreshDisplayColor() => _vm.UpdateDisplayColor(DisplayColorReader.Read(this));

    public MainViewModel ViewModel => _vm;

    #region 창 위치 저장 · 복원

    private void RestoreWindowPlacement()
    {
        var w = _vm.Settings.Window;
        Width = w.Width;
        Height = w.Height;

        if (w.Left is { } left && w.Top is { } top && IsOnScreen(left, top, w.Width, w.Height))
        {
            WindowStartupLocation = WindowStartupLocation.Manual;
            var scale = DesktopScaling;
            Position = new PixelPoint((int)Math.Round(left * scale), (int)Math.Round(top * scale));
        }
        else
        {
            WindowStartupLocation = WindowStartupLocation.CenterScreen;
        }

        if (w.IsMaximized)
        {
            WindowState = WindowState.Maximized;
        }
    }

    private bool IsOnScreen(double left, double top, double width, double height)
    {
        var scale = DesktopScaling;
        var titleBar = new PixelRect(
            (int)Math.Round((left + 40) * scale),
            (int)Math.Round(top * scale),
            Math.Max(1, (int)Math.Round((width - 80) * scale)),
            (int)Math.Round(30 * scale));
        return Screens.All.Any(s => s.Bounds.Intersects(titleBar));
    }

    private void SaveWindowPlacement()
    {
        var w = _vm.Settings.Window;
        var state = _vm.IsFullScreen ? _restoreState : WindowState;

        if (state == WindowState.Normal)
        {
            var scale = DesktopScaling;
            if (_macInFullScreen)
            {
                w.Left = _macRestorePosition.X / scale;
                w.Top = _macRestorePosition.Y / scale;
                w.Width = _macRestoreWidth;
                w.Height = _macRestoreHeight;
            }
            else
            {
                w.Left = Position.X / scale;
                w.Top = Position.Y / scale;
                w.Width = Width;
                w.Height = Height;
            }
        }

        w.IsMaximized = state == WindowState.Maximized;
    }

    private void OnClosing(object? sender, WindowClosingEventArgs e)
    {
        if (_macInFullScreen)
        {
            MacFullScreenHelper.SetFullScreenPresentation(false);
        }

        SaveWindowPlacement();
        _vm.SaveSettings();
        _vm.Dispose();
    }

    #endregion

    #region 전체 화면

    private void OnViewModelPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        switch (e.PropertyName)
        {
            case nameof(MainViewModel.IsFullScreen):
                ApplyFullScreen(_vm.IsFullScreen);
                UpdateChrome(allowHide: true);
                break;
            case nameof(MainViewModel.TopBarPinned):
            case nameof(MainViewModel.BottomBarPinned):
                UpdateChrome(allowHide: true);
                break;
            case nameof(MainViewModel.CurrentIndex):
                ScrollThumbnailIntoView();
                break;
            case nameof(MainViewModel.ThumbnailItems):
            case nameof(MainViewModel.ComicThumbnailItems):
            case nameof(MainViewModel.IsComicMode):
                Dispatcher.UIThread.Post(ScrollThumbnailIntoView, DispatcherPriority.Loaded);
                break;
        }
    }

    private void ApplyFullScreen(bool fullScreen)
    {
        if (OperatingSystem.IsMacOS())
        {
            ApplyMacFullScreen(fullScreen);
            Viewport.Focus();
            return;
        }

        if (fullScreen)
        {
            _restoreState = WindowState;
            WindowState = WindowState.FullScreen;
        }
        else
        {
            WindowState = _restoreState == WindowState.Maximized ? WindowState.Maximized : WindowState.Normal;
        }

        Viewport.Focus();
    }

    /// <summary>
    /// macOS 네이티브 전체 화면(toggleFullScreen:)은 OS 기본 회색 타이틀바/메뉴바가 직접 그린 상단 바와 겹친다.
    /// WindowDecorations(styleMask) 는 유지해 마우스 이동 추적과 포커스를 보존하면서,
    /// AppKit presentationOptions 로 메뉴바 · Dock 을 숨기고 NSWindow.setFrame:display: 로 현재 모니터 전체를 원자적으로 채운다.
    /// </summary>
    private void ApplyMacFullScreen(bool fullScreen)
    {
        if (fullScreen)
        {
            if (!_macInFullScreen)
            {
                _restoreState = WindowState;
                _macRestorePosition = Position;
                _macRestoreWidth = Width;
                _macRestoreHeight = Height;
                _macRestoreFrame = MacFullScreenHelper.GetWindowFrame(this);
            }

            if (WindowState == WindowState.Maximized)
            {
                WindowState = WindowState.Normal;
            }

            _macInFullScreen = true;
            MacFullScreenHelper.SetFullScreenPresentation(true);

            void FillScreen()
            {
                if (!_macInFullScreen)
                {
                    return;
                }

                if (MacFullScreenHelper.FillCurrentScreen(this))
                {
                    return;
                }

                var screen = Screens.ScreenFromWindow(this) ?? Screens.Primary;
                if (screen is not null)
                {
                    // Cocoa setContentSize 는 좌하단 기준이므로 크기를 먼저 바꾼 뒤 Position 을 맞춘다.
                    var scale = screen.Scaling > 0 ? screen.Scaling : DesktopScaling;
                    Width = screen.Bounds.Width / scale;
                    Height = screen.Bounds.Height / scale;
                    Position = screen.Bounds.Position;
                }
            }

            FillScreen();
            Dispatcher.UIThread.Post(FillScreen, DispatcherPriority.Loaded);
            OnWindowStateChanged(WindowState.FullScreen);
        }
        else
        {
            _macInFullScreen = false;
            MacFullScreenHelper.SetFullScreenPresentation(false);

            if (_macRestoreFrame is { IsValid: true } savedFrame &&
                MacFullScreenHelper.RestoreWindowFrame(this, savedFrame))
            {
                _macRestoreFrame = null;
            }
            else if (_macRestoreWidth > 0 && _macRestoreHeight > 0)
            {
                Width = _macRestoreWidth;
                Height = _macRestoreHeight;
                Position = _macRestorePosition;
            }

            WindowState = _restoreState == WindowState.Maximized ? WindowState.Maximized : WindowState.Normal;
            OnWindowStateChanged(WindowState);
        }
    }

    #endregion

    #region 상단 메뉴 · 하단 바 표시

    private bool IsMenuInUse =>
        _openingTopMenu ||
        TopMenu.IsOpen ||
        TopMenu.IsKeyboardFocusWithin ||
        TopMenu.Items.OfType<MenuItem>().Any(m => m.IsSubMenuOpen);

    private MenuItem? GetActiveTopMenuItem() =>
        _pendingTopMenu ?? TopMenu.Items.OfType<MenuItem>().FirstOrDefault(m => m.IsSubMenuOpen);

    private void OnMenuKeyDown(object? sender, KeyEventArgs e)
    {
        TryHandleTopMenuKeyDown(e);
    }

    private bool TryHandleTopMenuKeyDown(KeyEventArgs e)
    {
        // 상단 메뉴가 열려 있을 때 Esc 는 프로그램 종료 대신 메뉴만 닫는다.
        if (IsMenuInUse && e.Key == Key.Escape && e.KeyModifiers == KeyModifiers.None)
        {
            e.Handled = true;
            CloseTopMenu();
            return true;
        }

        if (KeyboardHelper.IsInputControlFocused(this))
        {
            return false;
        }

        // 열린 상단 메뉴의 하위 항목 단축키(예: Option+O 후 A, 또는 Option+O+A 동시 유지)를 우선 처리한다.
        if (GetActiveTopMenuItem() is { } openMenu &&
            e.KeyModifiers is KeyModifiers.None or KeyModifiers.Alt &&
            KeyboardHelper.TryGetAsciiLetter(e.Key, e.PhysicalKey) is { } letter)
        {
            var matched = openMenu.Items
                .OfType<MenuItem>()
                .FirstOrDefault(m => m.IsVisible && m.IsEnabled && KeyboardHelper.ExtractAccessKey(m.Header) == letter);

            if (matched is not null)
            {
                e.Handled = true;
                ActivateSubMenuItem(matched);
                return true;
            }
        }

        // 상단 메뉴 단축키(Alt/Option + F/V/T/S/O)는 상단 바가 숨겨져 있거나 다른 메뉴가 열려 있어도 동작한다.
        if (KeyboardHelper.GetTopMenuTarget(e.Key, e.PhysicalKey, e.KeyModifiers) is { } menuTarget)
        {
            e.Handled = true;
            OpenTopMenu(menuTarget);
            return true;
        }

        return false;
    }

    private void ActivateSubMenuItem(MenuItem item)
    {
        _pendingTopMenu = null;
        _openingTopMenu = false;

        if (!item.StaysOpenOnClick)
        {
            TopMenu.Close();
        }

        // 모달 다이얼로그를 여는 항목(정보 · 단축키 안내 · 설정 등)도 KeyDown 중첩 없이 안전하게 실행한다.
        Dispatcher.UIThread.Post(() =>
        {
            KeyboardHelper.InvokeMenuItem(item);
            UpdateChrome(allowHide: true);
        });
    }

    private void OpenTopMenu(TopMenuTarget target)
    {
        var menuItem = target switch
        {
            TopMenuTarget.File => TopMenuFile,
            TopMenuTarget.View => TopMenuView,
            TopMenuTarget.Filter => TopMenuFilter,
            TopMenuTarget.Slideshow => TopMenuSlideshow,
            TopMenuTarget.Settings => TopMenuSettings,
            _ => null,
        };

        if (menuItem is null)
        {
            return;
        }

        // 이미 같은 메뉴가 열려 있으면 닫고 본문으로 포커스를 되돌린다.
        if (menuItem.IsSubMenuOpen)
        {
            CloseTopMenu();
            return;
        }

        var wasHidden = !TopBar.IsVisible;
        _openingTopMenu = true;
        _pendingTopMenu = menuItem;
        if (wasHidden)
        {
            TopBar.IsVisible = true;
            UpdateChrome(allowHide: false);
        }

        void ActivateMenu()
        {
            try
            {
                // 레이아웃 대기 중 이미 하위 단축키로 닫혔거나 다른 메뉴로 바뀌었으면 중단한다.
                if (!ReferenceEquals(_pendingTopMenu, menuItem))
                {
                    return;
                }

                foreach (var item in TopMenu.Items.OfType<MenuItem>())
                {
                    if (!ReferenceEquals(item, menuItem) && item.IsSubMenuOpen)
                    {
                        item.Close();
                    }
                }

                if (!TopMenu.IsOpen)
                {
                    TopMenu.Open();
                }

                menuItem.Focus();
                menuItem.Open();
            }
            finally
            {
                if (ReferenceEquals(_pendingTopMenu, menuItem))
                {
                    _pendingTopMenu = null;
                    _openingTopMenu = false;
                }
            }
        }

        if (wasHidden)
        {
            // 숨겨져 있던 상단 바가 레이아웃을 마친 뒤 팝업을 열어야 메뉴 위치가 정확하다.
            Dispatcher.UIThread.Post(ActivateMenu, DispatcherPriority.Loaded);
        }
        else
        {
            ActivateMenu();
        }
    }

    private void CloseTopMenu()
    {
        _pendingTopMenu = null;
        _openingTopMenu = false;
        TopMenu.Close();
        if (!OwnedWindows.Any(w => w.IsVisible))
        {
            Viewport.Focus();
        }

        UpdateChrome(allowHide: true);
    }

    private void UpdateChrome(bool allowHide)
    {
        var menuVisible = _vm.TopBarPinned || _menuHover || IsMenuInUse || TopBar.IsPointerOver;
        var barVisible = _vm.BottomBarPinned || _barHover || BottomBar.IsKeyboardFocusWithin || BottomBar.IsPointerOver;

        if (menuVisible)
        {
            TopBar.IsVisible = true;
        }
        else if (allowHide)
        {
            TopBar.IsVisible = false;
        }

        if (barVisible)
        {
            BottomBar.IsVisible = true;
        }
        else if (allowHide)
        {
            BottomBar.IsVisible = false;
        }

        BottomBar.MaxWidth = Math.Max(200, RootGrid.Bounds.Width - 32);

        // 프레임 정보는 하단 바가 보이면 그 위에 둔다.
        var frameBottom = BottomBar.IsVisible && BottomBar.Bounds.Height > 0
            ? BottomBar.Bounds.Height + BottomBar.Margin.Bottom + 10
            : 14;
        if (Math.Abs(FrameInfo.Margin.Bottom - frameBottom) > 0.5)
        {
            FrameInfo.Margin = new Thickness(14, 0, 0, frameBottom);
        }

        // 정보 패널은 고정된 상단 바 아래에 둔다.
        var infoTop = (_vm.TopBarPinned ? TopBar.Bounds.Height : 0) + 12;
        if (Math.Abs(InfoPanel.Margin.Top - infoTop) > 0.5)
        {
            InfoPanel.Margin = new Thickness(12, infoTop, 0, 0);
        }

        // 업데이트 알림은 보이는 상단 바 아래에 둔다.
        var noticeTop = (TopBar.IsVisible ? TopBar.Bounds.Height : 0) + 12;
        if (Math.Abs(UpdateNotice.Margin.Top - noticeTop) > 0.5)
        {
            UpdateNotice.Margin = new Thickness(0, noticeTop, 16, 0);
        }
    }

    private void OnWindowPointerMoved(object? sender, PointerEventArgs e)
    {
        if (_isDragging)
        {
            return;
        }

        var p = e.GetPosition(RootGrid);
        var height = RootGrid.Bounds.Height;

        _menuHover = p.Y <= Math.Max(MinRevealZone, _topBarExtent);
        _barHover = p.Y >= height - Math.Max(MinRevealZone, _bottomBarExtent);
        UpdateChrome(allowHide: true);
    }

    private void OnWindowPointerExited(object? sender, PointerEventArgs e)
    {
        var p = e.GetPosition(RootGrid);
        var bounds = RootGrid.Bounds;
        if (bounds.Width > 0 && bounds.Height > 0 &&
            p.X >= 0 && p.X <= bounds.Width &&
            p.Y >= 0 && p.Y <= bounds.Height)
        {
            if (TopBar.IsPointerOver || p.Y <= Math.Max(MinRevealZone, _topBarExtent) ||
                BottomBar.IsPointerOver || p.Y >= bounds.Height - Math.Max(MinRevealZone, _bottomBarExtent))
            {
                return;
            }
        }

        _menuHover = false;
        _barHover = false;
        UpdateChrome(allowHide: true);
    }

    #endregion

    #region 직접 그린 타이틀바

    private void OnTopBarPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (!e.GetCurrentPoint(TopBar).Properties.IsLeftButtonPressed)
        {
            return;
        }

        if (e.Source is Control source &&
            (source.FindAncestorOfType<MenuItem>(includeSelf: true) is not null ||
             source.FindAncestorOfType<Button>(includeSelf: true) is not null ||
             source.FindAncestorOfType<Avalonia.Controls.Primitives.ToggleButton>(includeSelf: true) is not null))
        {
            return;
        }

        e.Handled = true;
        if (e.ClickCount == 2)
        {
            ToggleMaximize();
            return;
        }

        if (_vm.IsFullScreen)
        {
            return;
        }

        BeginMoveDrag(e);
    }

    private void OnMinimizeClick(object? sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;

    private void OnMaximizeClick(object? sender, RoutedEventArgs e) => ToggleMaximize();

    private void OnCloseClick(object? sender, RoutedEventArgs e) => Close();

    /// <summary>
    /// 최대화 버튼 · 타이틀바 더블클릭: 전체 화면이면 창 모드로 돌아가고, 아니면 최대화 / 복원한다.
    /// </summary>
    private void ToggleMaximize()
    {
        if (_vm.IsFullScreen)
        {
            _vm.IsFullScreen = false;
            return;
        }

        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
    }

    private void OnWindowStateChanged(WindowState state)
    {
        if (_macInFullScreen)
        {
            MacFullScreenHelper.SetFullScreenPresentation(state != WindowState.Minimized);
        }

        UpdateMaximizedMargin();

        // 전체 화면도 최대화처럼 "복원" 아이콘을 보여 주고, 누르면 창 모드로 돌아간다.
        var effectiveState = _vm.IsFullScreen ? WindowState.FullScreen : state;
        var (icon, tip) = CaptionButtonState(effectiveState, OperatingSystem.IsMacOS());
        if (this.TryFindResource(icon, ActualThemeVariant, out var resource) &&
            resource is Avalonia.Media.Geometry geometry)
        {
            MaximizeIcon.Data = geometry;
        }

        ToolTip.SetTip(MaximizeButton, tip);
        ToolTip.SetTip(MacMaximizeButton, tip);
    }

    private void ApplyMacMenuGestures()
    {
        MenuOpenFolder.InputGesture = new KeyGesture(Key.O, KeyModifiers.Meta | KeyModifiers.Shift);
        MenuOpenFile.InputGesture = new KeyGesture(Key.O, KeyModifiers.Meta);
        MenuExit.InputGesture = new KeyGesture(Key.Q, KeyModifiers.Meta);
        MenuResetZoom.InputGesture = new KeyGesture(Key.D0, KeyModifiers.Meta);
        MenuFullScreen.InputGesture = new KeyGesture(Key.F, KeyModifiers.Control | KeyModifiers.Meta);
        MenuSettings.InputGesture = new KeyGesture(Key.OemComma, KeyModifiers.Meta);
        ContextDeleteFile.InputGesture = new KeyGesture(Key.Back, KeyModifiers.Meta);
        ContextFullScreen.InputGesture = new KeyGesture(Key.F, KeyModifiers.Control | KeyModifiers.Meta);
        ContextExit.InputGesture = new KeyGesture(Key.Q, KeyModifiers.Meta);
        ToolTip.SetTip(ResetZoomButton, "배율 초기화 (⌘0)");
    }

    /// <summary>창 상태에 맞는 최대화 버튼 아이콘(리소스 키)과 도움말.</summary>
    internal static (string Icon, string Tip) CaptionButtonState(WindowState state, bool isMacOs = false) => state switch
    {
        WindowState.FullScreen => ("IconRestore", isMacOs ? "창 모드로 전환 (⌃⌘F)" : "창 모드로 전환 (Alt+Enter)"),
        WindowState.Maximized => ("IconRestore", "이전 크기로 복원"),
        _ => ("IconMaximize", "최대화"),
    };

    private void UpdateMaximizedMargin()
    {
        var margin = WindowState == WindowState.Maximized && !_vm.IsFullScreen
            ? OffScreenMargin
            : new Thickness(0);

        if (RootGrid.Margin != margin)
        {
            RootGrid.Margin = margin;
        }
    }

    #endregion

    #region 키보드

    private void OnPreviewKeyDown(object? sender, KeyEventArgs e)
    {
        // 팝업 다이얼로그가 열려 있으면 메인 창 단축키(특히 Esc 종료 · Enter 목록 열기)를 실행하지 않고,
        // 포커스가 메인 창에 남아 있는 환경(Linux 등)에서도 Esc 로 열린 다이얼로그를 닫는다.
        if (OwnedWindows.LastOrDefault(w => w.IsVisible) is { } activeDialog)
        {
            _pendingKeyUpAction.Reset();
            if (KeyboardHelper.IsCloseDialogKey(e.Key, e.KeyModifiers))
            {
                activeDialog.Close();
            }

            e.Handled = true;
            return;
        }

        if (TryHandleTopMenuKeyDown(e))
        {
            _pendingKeyUpAction.Reset();
            return;
        }

        if (KeyboardHelper.IsInputControlFocused(this) ||
            FocusManager?.GetFocusedElement() is MenuItem)
        {
            _pendingKeyUpAction.Reset();
            return;
        }

        // 모달 대화 상자를 여는 단축키(Enter 이미지 목록 · Del 삭제 확인 · Ctrl+O 열기 등)는
        // KeyDown 에서 예약하고 KeyUp 에서 실행한다. Wayland(Avalonia.Wayland)에서 KeyDown 도중
        // ShowDialog 로 부모 창이 비활성화되면 키 반복 타이머가 멈추지 않아 창이 무한 반복으로
        // 열렸다 닫히는 현상(Avalonia #22060, #22317)을 방지한다.
        var deferred = KeyboardHelper.GetDeferredDialogAction(e.Key, e.KeyModifiers);
        if (deferred != DeferredDialogAction.None)
        {
            _pendingKeyUpAction.Arm(e.Key, deferred);
            e.Handled = true;
            return;
        }

        _pendingKeyUpAction.CancelIfOtherKey(e.Key);

        var action = KeyboardHelper.GetAction(e.Key, e.KeyModifiers);
        if (action == ShortcutAction.None)
        {
            return;
        }

        e.Handled = true;
        switch (action)
        {
            case ShortcutAction.ToggleFullScreen:
                _vm.ToggleFullScreenCommand.Execute(null);
                break;
            case ShortcutAction.Exit:
                Close();
                break;
            case ShortcutAction.ToggleMenus:
                _vm.ToggleMenusCommand.Execute(null);
                break;
            case ShortcutAction.PreviousPage:
                _vm.PreviousPageCommand.Execute(null);
                break;
            case ShortcutAction.NextPage:
                _vm.NextPageCommand.Execute(null);
                break;
            case ShortcutAction.PreviousSource:
                _vm.PreviousSourceCommand.Execute(null);
                break;
            case ShortcutAction.NextSource:
                _vm.NextSourceCommand.Execute(null);
                break;
            case ShortcutAction.RotateClockwise:
                _vm.RotateClockwiseCommand.Execute(null);
                break;
            case ShortcutAction.RotateCounterClockwise:
                _vm.RotateCounterClockwiseCommand.Execute(null);
                break;
            case ShortcutAction.FlipHorizontal:
                _vm.FlipHorizontalCommand.Execute(null);
                break;
            case ShortcutAction.FlipVertical:
                _vm.FlipVerticalCommand.Execute(null);
                break;
            case ShortcutAction.ToggleInfoPanel:
                _vm.ToggleInfoPanelCommand.Execute(null);
                break;
            case ShortcutAction.ToggleComicMode:
                _vm.ToggleComicModeCommand.Execute(null);
                break;
            case ShortcutAction.ToggleComicDirection:
                _vm.ToggleComicDirectionCommand.Execute(null);
                break;
            case ShortcutAction.ToggleComicBlankPage:
                _vm.ToggleComicBlankPageCommand.Execute(null);
                break;
            case ShortcutAction.Previous:
                _vm.PreviousCommand.Execute(null);
                break;
            case ShortcutAction.Next:
                _vm.NextCommand.Execute(null);
                break;
            case ShortcutAction.First:
                _vm.FirstCommand.Execute(null);
                break;
            case ShortcutAction.Last:
                _vm.LastCommand.Execute(null);
                break;
            case ShortcutAction.ModeOriginal:
                _vm.SetDisplayModeCommand.Execute(DisplayMode.Original);
                break;
            case ShortcutAction.ModeFitWidth:
                _vm.SetDisplayModeCommand.Execute(DisplayMode.FitWidth);
                break;
            case ShortcutAction.ModeFitHeight:
                _vm.SetDisplayModeCommand.Execute(DisplayMode.FitHeight);
                break;
            case ShortcutAction.ModeFill:
                _vm.SetDisplayModeCommand.Execute(DisplayMode.Fill);
                break;
            case ShortcutAction.FilterNone:
                _vm.SetFilterCommand.Execute(ImageFilter.None);
                break;
            case ShortcutAction.FilterSmooth:
                _vm.SetFilterCommand.Execute(ImageFilter.Smooth);
                break;
            case ShortcutAction.FilterSmoothSharpen:
                _vm.SetFilterCommand.Execute(ImageFilter.SmoothSharpen);
                break;
            case ShortcutAction.ZoomIn:
                ZoomAt(null, zoomIn: true);
                break;
            case ShortcutAction.ZoomOut:
                ZoomAt(null, zoomIn: false);
                break;
            case ShortcutAction.ToggleSlideShow:
                _vm.ToggleSlideShowCommand.Execute(null);
                break;
            case ShortcutAction.Minimize:
                WindowState = WindowState.Minimized;
                break;
            default:
                e.Handled = false;
                break;
        }
    }

    private void OnPreviewKeyUp(object? sender, KeyEventArgs e)
    {
        if (OwnedWindows.Any(w => w.IsVisible))
        {
            _pendingKeyUpAction.Reset();
            e.Handled = true;
            return;
        }

        if (!_pendingKeyUpAction.TryConsume(e.Key, out var deferred))
        {
            return;
        }

        e.Handled = true;
        Dispatcher.UIThread.Post(() => ExecuteDeferredDialogAction(deferred));
    }

    private void ExecuteDeferredDialogAction(DeferredDialogAction action)
    {
        if (OwnedWindows.Any(w => w.IsVisible))
        {
            return;
        }

        switch (action)
        {
            case DeferredDialogAction.OpenImageList:
                _vm.ShowImageListCommand.Execute(null);
                break;
            case DeferredDialogAction.DeleteFile:
                _vm.DeleteCurrentFileCommand.Execute(null);
                break;
            case DeferredDialogAction.OpenSettings:
                _vm.ShowSettingsCommand.Execute(null);
                break;
            case DeferredDialogAction.OpenFile:
                _vm.OpenFileCommand.Execute(null);
                break;
            case DeferredDialogAction.OpenFolder:
                _vm.OpenFolderCommand.Execute(null);
                break;
        }
    }

    private async void OnShowShortcuts(object? sender, RoutedEventArgs e)
    {
        var dialog = new ShortcutsWindow();
        await dialog.ShowDialog(this);
    }

    private async void OnShowAbout(object? sender, RoutedEventArgs e)
    {
        var dialog = new AboutWindow(Services.AboutInfo.Create(), _vm.Update);
        await dialog.ShowDialog(this);
    }

    #endregion

    #region 표시 영역 · 이동(Pan) · 확대

    private void UpdateViewport()
    {
        var dpi = DesktopScaling;
        _vm.UpdateViewport(Viewport.Bounds.Width, Viewport.Bounds.Height, dpi);
        PositionImage(isNewImage: false);
    }

    private void OnLayoutChanged(object? sender, LayoutChangedEventArgs e) => PositionImage(e.IsNewImage);

    private void PositionImage(bool isNewImage)
    {
        var vw = Viewport.Bounds.Width;
        var vh = Viewport.Bounds.Height;
        var w = _vm.DisplayWidth;
        var h = _vm.DisplayHeight;

        if (isNewImage || _lastImageWidth <= 0 || _lastImageHeight <= 0)
        {
            _offsetX = (vw - w) / 2;
            _offsetY = h > vh ? 0 : (vh - h) / 2;
        }
        else
        {
            var anchor = _zoomAnchor ?? new Point(_lastViewportWidth / 2, _lastViewportHeight / 2);
            var fx = (anchor.X - _offsetX) / _lastImageWidth;
            var fy = (anchor.Y - _offsetY) / _lastImageHeight;

            var newAnchor = _zoomAnchor ?? new Point(vw / 2, vh / 2);
            _offsetX = newAnchor.X - fx * w;
            _offsetY = newAnchor.Y - fy * h;
        }

        _zoomAnchor = null;
        _lastImageWidth = w;
        _lastImageHeight = h;
        _lastViewportWidth = vw;
        _lastViewportHeight = vh;
        ClampAndApply();
    }

    private void ClampAndApply()
    {
        var vw = Viewport.Bounds.Width;
        var vh = Viewport.Bounds.Height;
        var w = _vm.DisplayWidth;
        var h = _vm.DisplayHeight;

        _offsetX = w <= vw ? (vw - w) / 2 : Math.Clamp(_offsetX, vw - w, 0);
        _offsetY = h <= vh ? (vh - h) / 2 : Math.Clamp(_offsetY, vh - h, 0);

        Canvas.SetLeft(DisplaySurface, _offsetX);
        Canvas.SetTop(DisplaySurface, _offsetY);

        Viewport.Cursor = _isDragging
            ? new Cursor(StandardCursorType.SizeAll)
            : (_vm.IsFullScreen && CanPan ? new Cursor(StandardCursorType.Hand) : Cursor.Default);
        UpdateChrome(allowHide: false);
    }

    private void ZoomAt(Point? anchor, bool zoomIn)
    {
        _zoomAnchor = anchor;
        if (zoomIn)
        {
            _vm.ZoomInCommand.Execute(null);
        }
        else
        {
            _vm.ZoomOutCommand.Execute(null);
        }

        _zoomAnchor = null;
    }

    private void OnViewportPointerWheelChanged(object? sender, PointerWheelEventArgs e)
    {
        e.Handled = true;
        var modifiers = e.KeyModifiers;

        if (modifiers.HasFlag(KeyModifiers.Shift))
        {
            var panDelta = WheelScrollHelper.ScaleContinuousDelta(e.Delta.Y);
            if (Math.Abs(panDelta) > 0)
            {
                _offsetY += panDelta * 60.0;
                ClampAndApply();
            }

            return;
        }

        var zoom = _vm.MouseWheelAction == MouseWheelAction.Zoom;
        if (modifiers.HasFlag(KeyModifiers.Control) || modifiers.HasFlag(KeyModifiers.Meta))
        {
            zoom = !zoom;
        }

        if (zoom)
        {
            _navWheelFilter.Reset();
            var step = _zoomWheelFilter.Process(e.Delta.Y);
            if (step != 0)
            {
                ZoomAt(e.GetPosition(Viewport), step > 0);
            }
        }
        else
        {
            _zoomWheelFilter.Reset();
            var step = _navWheelFilter.Process(e.Delta.Y);
            if (step > 0)
            {
                _vm.PreviousCommand.Execute(null);
            }
            else if (step < 0)
            {
                _vm.NextCommand.Execute(null);
            }
        }
    }

    private void OnViewportPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        var point = e.GetCurrentPoint(Viewport);
        var props = point.Properties;

        if (props.PointerUpdateKind == PointerUpdateKind.XButton1Pressed)
        {
            _vm.PreviousCommand.Execute(null);
            e.Handled = true;
            return;
        }

        if (props.PointerUpdateKind == PointerUpdateKind.XButton2Pressed)
        {
            _vm.NextCommand.Execute(null);
            e.Handled = true;
            return;
        }

        if (props.IsMiddleButtonPressed)
        {
            Viewport.Focus();
            if (CanPan)
            {
                StartPan(e);
            }

            e.Handled = true;
            return;
        }

        if (!props.IsLeftButtonPressed)
        {
            return;
        }

        Viewport.Focus();
        e.Handled = true;

        if (e.ClickCount == 2)
        {
            if (!_vm.IsFullScreen)
            {
                WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
            }

            return;
        }

        if (_vm.IsFullScreen)
        {
            if (CanPan)
            {
                StartPan(e);
            }

            return;
        }

        BeginMoveDrag(e);
    }

    /// <summary>
    /// 정보 패널의 메타 정보 항목을 왼쪽 클릭하면 클립보드에 복사한다.
    /// 다른 항목 · 빈 곳은 처리하지 않아 Viewport 로 전달된다 (창 이동 · 더블클릭 최대화).
    /// </summary>
    private void OnInfoPanelPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (e.GetCurrentPoint(InfoPanel).Properties.PointerUpdateKind != PointerUpdateKind.LeftButtonPressed ||
            (e.Source as StyledElement)?.DataContext is not MetadataItem { IsCopyable: true } item ||
            Clipboard is not { } clipboard)
        {
            return;
        }

        e.Handled = true;
        _ = _vm.CopyMetadataAsync(item, text => clipboard.SetTextAsync(text));
    }

    private void StartPan(PointerPressedEventArgs e)
    {
        _dragStart = e.GetPosition(Viewport);
        _dragStartOffsetX = _offsetX;
        _dragStartOffsetY = _offsetY;
        e.Pointer.Capture(Viewport);
        _isDragging = true;
        ClampAndApply();
    }

    private bool CanPan =>
        _vm.CurrentBitmap is not null &&
        (_vm.DisplayWidth > Viewport.Bounds.Width + 0.5 || _vm.DisplayHeight > Viewport.Bounds.Height + 0.5);

    private void OnViewportPointerMoved(object? sender, PointerEventArgs e)
    {
        if (!_isDragging)
        {
            return;
        }

        var p = e.GetPosition(Viewport);
        _offsetX = _dragStartOffsetX + (p.X - _dragStart.X);
        _offsetY = _dragStartOffsetY + (p.Y - _dragStart.Y);
        ClampAndApply();
    }

    private void OnViewportPointerReleased(object? sender, PointerReleasedEventArgs e)
    {
        if (_isDragging && e.InitialPressMouseButton is MouseButton.Left or MouseButton.Middle)
        {
            e.Pointer.Capture(null);
            _isDragging = false;
            ClampAndApply();
        }
    }

    private void OnViewportPointerCaptureLost(object? sender, PointerCaptureLostEventArgs e)
    {
        _isDragging = false;
        ClampAndApply();
    }

    #endregion

    #region 썸네일

    /// <summary>현재 이미지의 썸네일을 하단 썸네일 줄의 가운데로 스크롤한다 (처음 · 끝 근처는 가능한 만큼).</summary>
    private void ScrollThumbnailIntoView()
    {
        if (_vm.IsComicMode)
        {
            ThumbnailStripHelper.CenterOnIndex(ComicThumbnailList, _vm.ComicThumbnailSelectedIndex);
        }
        else
        {
            ThumbnailStripHelper.CenterOnIndex(ThumbnailList, _vm.CurrentIndex);
        }
    }

    private void OnThumbnailPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (!e.GetCurrentPoint(ThumbnailList).Properties.IsLeftButtonPressed)
        {
            return;
        }

        if (e.Source is Control source &&
            source.FindAncestorOfType<ListBoxItem>(includeSelf: true) is { DataContext: ThumbnailItemViewModel item })
        {
            e.Handled = true;
            _ = _vm.GoToAsync(item.Index);
            Viewport.Focus();
        }
    }

    private void OnComicThumbnailPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (!e.GetCurrentPoint(ComicThumbnailList).Properties.IsLeftButtonPressed)
        {
            return;
        }

        if (e.Source is Control source &&
            source.FindAncestorOfType<ListBoxItem>(includeSelf: true) is { DataContext: ComicThumbnailItemViewModel item })
        {
            e.Handled = true;
            _ = _vm.GoToAsync(item.StartIndex);
            Viewport.Focus();
        }
    }

    private void OnThumbnailPointerWheelChanged(object? sender, PointerWheelEventArgs e) =>
        ScrollListBoxByWheel(ThumbnailList, e);

    private void OnComicThumbnailPointerWheelChanged(object? sender, PointerWheelEventArgs e) =>
        ScrollListBoxByWheel(ComicThumbnailList, e);

    private static void ScrollListBoxByWheel(ListBox listBox, PointerWheelEventArgs e)
    {
        if (listBox.FindDescendantOfType<ScrollViewer>() is { } scroll)
        {
            var delta = WheelScrollHelper.GetHorizontalStripDelta(e.Delta);
            scroll.Offset = new Vector(
                Math.Max(0, scroll.Offset.X - delta * 48),
                scroll.Offset.Y);
            e.Handled = true;
        }
    }

    #endregion

    #region 드래그 앤 드롭

    private void OnDragOver(object? sender, DragEventArgs e)
    {
        var hasPayload =
            OperatingSystem.IsLinux() ||
            e.DataTransfer.Contains(DataFormat.File) ||
            e.DataTransfer.Contains(DataFormat.Text) ||
            e.DataTransfer.Formats.Count > 0;

        if (!hasPayload)
        {
            e.DragEffects = DragDropEffects.None;
        }
        else if (e.DragEffects.HasFlag(DragDropEffects.Copy))
        {
            e.DragEffects = DragDropEffects.Copy;
        }
        else if (e.DragEffects.HasFlag(DragDropEffects.Link))
        {
            e.DragEffects = DragDropEffects.Link;
        }
        else if (e.DragEffects.HasFlag(DragDropEffects.Move))
        {
            e.DragEffects = DragDropEffects.Move;
        }
        else
        {
            e.DragEffects = DragDropEffects.Copy;
        }

        e.Handled = true;
    }

    private async void OnDrop(object? sender, DragEventArgs e)
    {
        if (e.Handled)
        {
            return;
        }

        e.Handled = true;
        var path = ExtractDropPath(e.DataTransfer);
        if (path is not null)
        {
            Activate();
            await _vm.OpenPathAsync(path);
        }
    }

    private static string? ExtractDropPath(IDataTransfer data)
    {
        var files = data.TryGetFiles();
        if (files is not null)
        {
            foreach (var item in files)
            {
                var local = item.TryGetLocalPath();
                if (!string.IsNullOrEmpty(local))
                {
                    return local;
                }

                if (item.Path is { IsFile: true } uri)
                {
                    return uri.LocalPath;
                }
            }
        }

        var text = data.TryGetText();
        if (ParseDropText(text) is { } fromText)
        {
            return fromText;
        }

        // Linux(X11/Wayland) 파일 관리자가 text/uri-list, x-special/gnome-copied-files 등으로 전달하는 경우
        foreach (var item in data.Items)
        {
            foreach (var format in item.Formats)
            {
                if (format is DataFormat<string> stringFormat)
                {
                    if (ParseDropText(item.TryGetRaw(stringFormat) as string) is { } parsed)
                    {
                        return parsed;
                    }
                }
                else if (format is DataFormat<byte[]> bytesFormat &&
                         item.TryGetRaw(bytesFormat) is byte[] bytes &&
                         bytes.Length > 0)
                {
                    var decoded = System.Text.Encoding.UTF8.GetString(bytes).TrimEnd('\0');
                    if (ParseDropText(decoded) is { } parsed)
                    {
                        return parsed;
                    }
                }
            }
        }

        return null;
    }

    private static string? ParseDropText(string? text)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            return null;
        }

        foreach (var rawLine in text.Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            if (rawLine.StartsWith('#') ||
                rawLine.Equals("copy", StringComparison.OrdinalIgnoreCase) ||
                rawLine.Equals("cut", StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            if (Uri.TryCreate(rawLine, UriKind.Absolute, out var uri) && uri.IsFile)
            {
                return uri.LocalPath;
            }

            if (rawLine.StartsWith("file://", StringComparison.OrdinalIgnoreCase))
            {
                var unescaped = Uri.UnescapeDataString(rawLine["file://".Length..]);
                if (File.Exists(unescaped) || Directory.Exists(unescaped))
                {
                    return unescaped;
                }
            }

            if (File.Exists(rawLine) || Directory.Exists(rawLine))
            {
                return rawLine;
            }
        }

        return null;
    }

    private void OnLinuxResizePointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (WindowState != WindowState.Normal || !e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
        {
            return;
        }

        var edge = HitTestResizeEdge(e.GetPosition(this));
        if (edge is { } resizeEdge)
        {
            e.Handled = true;
            BeginResizeDrag(resizeEdge, e);
        }
    }

    private WindowEdge? HitTestResizeEdge(Point p)
    {
        const double border = 6;
        var w = Bounds.Width;
        var h = Bounds.Height;
        if (w <= border * 2 || h <= border * 2)
        {
            return null;
        }

        var left = p.X <= border;
        var right = p.X >= w - border;
        var top = p.Y <= border;
        var bottom = p.Y >= h - border;

        return (left, right, top, bottom) switch
        {
            (true, _, true, _) => WindowEdge.NorthWest,
            (_, true, true, _) => WindowEdge.NorthEast,
            (true, _, _, true) => WindowEdge.SouthWest,
            (_, true, _, true) => WindowEdge.SouthEast,
            (true, _, _, _) => WindowEdge.West,
            (_, true, _, _) => WindowEdge.East,
            (_, _, true, _) => WindowEdge.North,
            (_, _, _, true) => WindowEdge.South,
            _ => null,
        };
    }

    #endregion
}
