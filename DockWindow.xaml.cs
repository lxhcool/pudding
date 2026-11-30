using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Effects;
using System.Windows.Shapes;
using System.Windows.Threading;
using Microsoft.Win32.SafeHandles;
using Windows.Networking.Connectivity;

namespace Pudding;

public partial class DockWindow : Window
{
    private const double MenuAppIconSize = 13;
    private const double BackdropBottom = 130;
    private const double IndicatorCenterY = BackdropBottom - 5.5;
    private const double SystemStripEndPadding = 10;
    internal const double DockPopupGap = 8;
    private static readonly DockApp PuddingSettingsEntry = new("pudding:settings", "Pudding · Dock 设置", "", null);
    private static readonly DockApp RecycleBinEntry = new("pudding:recycle-bin", "回收站", "", null);
    private readonly DockAppearanceFile _appearanceFile = new();
    private readonly ShellApps _apps = new();
    private readonly List<DockApp> _pinned;
    private readonly List<Tile> _tiles = [];
    private readonly HashSet<string> _exitingApps = new(StringComparer.OrdinalIgnoreCase);
    private readonly HashSet<string> _openingApps = new(StringComparer.OrdinalIgnoreCase);
    private readonly Button _startButton;
    private readonly DispatcherTimer _windowTimer;
    private readonly DispatcherTimer _clockTimer;
    private readonly TranslateTransform _captionOffset = new();
    private readonly TranslateTransform _captionRevealOffset = new();
    private bool _captionHiding;
    private static readonly IEasingFunction IndicatorEase = CreateEaseOut();
    private static readonly DropShadowEffect ActiveIndicatorGlow = CreateActiveIndicatorGlow();
    private SolidColorBrush _openIndicatorBrush;
    private SolidColorBrush _minimizedIndicatorBrush;
    private SolidColorBrush _backgroundIndicatorBrush;
    private SolidColorBrush _activeBrush;
    private HwndSource? _source;
    private DockAppBar? _appBar;
    private DockBackdrop? _blurBackdrop;
    private bool _backdropUpdateQueued;
    private bool _appearanceUpdateQueued;
    private DockAppearance? _reservedAppearanceWhileEditing;
    private NativeWindows.WindowEventObserver? _foregroundObserver;
    private NativeWindows.MouseDownObserver? _mouseDownObserver;
    private nint _shellFullscreenWindow;
    private bool _arrangingWindows;
    private bool _placementQueued;
    private bool _windowGroupRefreshQueued;
    private readonly HashSet<nint> _trackedAppWindows = [];
    private bool _preparingFirstShow;
    private bool _closing;
    private bool _shellTaskbarHidden;
    private DockApp? _wallpaperEngine;
    private long _nextWallpaperCheck;
    private long _nextBackgroundCheck;
    private long _nextRecycleBinCheck;
    private RecycleBinStatus _recycleBinStatus;
    private Image? _recycleBinFace;
    private bool _emptyingRecycleBin;
    private HashSet<string> _runningBackgroundApps = new(StringComparer.OrdinalIgnoreCase);
    internal bool ShowWallpaperEngine { get; set; } = true;
    private nint _foregroundOnActivation;
    private nint _lastExternalForeground;
    private bool _startWasForeground;
    private bool _startPressCloses;
    private long _startRequestedUntil;
    private string? _raisedApp;
    private nint _raisedWindow;
    private long _launchRequestedUntil;
    private Button? _pressedButton;
    private nint _foregroundAtPress;
    private double _pointer = double.PositiveInfinity;
    private double _startScale = 1;
    private double _startVelocity;
    private double _density = 1;
    private bool _renderingHover;
    private TimeSpan? _lastHoverFrame;
    private DockIconLayout? _preparedLayout;
    private double _preparedWidth;
    private DockIconPlacement[] _restingIcons = [];
    private DockIconPlacement[] _hoveredIcons = [];
    private double[] _iconScales = [];
    private ContextMenu? _openMenu;
    private DockSettingsView? _settings;
    private readonly SolidColorBrush _statusPopupBrush = new();
    private readonly MenuBackdrop _quickControlsBackdrop;
    private FrameworkElement? _quickControlAnchor;
    private QuickControlsPanel? _quickControls;
    private QuickControlModules _quickControlModules = QuickControlModules.All;
    private Func<QuickControlModules, bool> _saveQuickControlModules = _ => false;
    private (Geometry Icon, string Name)? _networkStatus;
    private SystemVolume? _statusVolume;
    private long _nextStatusPoll;
    private long _nextNetworkPoll;
    private bool _watchingNetwork;
    private bool _inputModeChanging;

    public DockWindow()
    {
        InitializeComponent();
        Surface.RenderTransform = _entranceOffset;
        _activeBrush = (SolidColorBrush)FindResource("DockActiveIndicatorBrush");
        _openIndicatorBrush = (SolidColorBrush)FindResource("DockOpenIndicatorBrush");
        _minimizedIndicatorBrush = (SolidColorBrush)FindResource("DockMinimizedIndicatorBrush");
        _backgroundIndicatorBrush = (SolidColorBrush)FindResource("DockBackgroundIndicatorBrush");
        _quickControlsBackdrop = new MenuBackdrop(_statusPopupBrush);
        var captionTransform = new TransformGroup();
        captionTransform.Children.Add(_captionRevealOffset);
        captionTransform.Children.Add(_captionOffset);
        Caption.RenderTransform = captionTransform;
        _clockTimer = new DispatcherTimer(DispatcherPriority.Background);
        _clockTimer.Tick += (_, _) =>
        {
            UpdateClock(DateTime.Now);
            PositionDock();
            if (IsVisible)
            {
                RefreshInputBadge();
                PollSystemStrip();
            }
        };
        UpdateClock(DateTime.Now);
        InputBadge.Data = DockMenuIcons.InputUnavailable;
        NetworkBadge.Data = DockMenuIcons.StatusGlyph(DockMenuIcons.OfflineNetwork);
        VolumeBadge.Data = DockMenuIcons.StatusGlyph(DockMenuIcons.Volume);
        MusicNoteGlyph.Data = DockMenuIcons.Music;
        MusicPreviousGlyph.Data = DockMenuIcons.MusicPrevious;
        MusicNextGlyph.Data = DockMenuIcons.MusicNext;
        InitializeMusicSpectrum();
        InitializeMusicPolling();
        InitializeMusicLyrics();
        InitializeNotifications();
        QuickControlsPopup.CustomPopupPlacementCallback = (popup, _, _) =>
            PlaceDockPopup(popup, Backdrop, StatusPopupLeft, DockPopupGap);
        CalendarPopup.CustomPopupPlacementCallback = (popup, _, _) =>
            PlaceDockPopup(popup, Backdrop, StatusPopupLeft, DockPopupGap);
        PreviewKeyDown += DismissQuickControls;
        PuddingTheme.Changed += ApplyBackdropColor;
        ApplyBackdropColor();
        _pinned = DockPins.Read(_apps);

        var startGlyph = new System.Windows.Shapes.Path
        {
            Data = DockMenuIcons.Start,
            Width = 24,
            Height = 24,
            Stretch = Stretch.Uniform,
            Fill = new LinearGradientBrush(Color.FromRgb(111, 225, 247), Color.FromRgb(29, 150, 241), 90)
        };
        _startButton = CreateButton(startGlyph, "开始");
        AutomationProperties.SetHelpText(_startButton, "打开 Windows 开始菜单，右键打开快速链接菜单");
        _startButton.TabIndex = 0;
        _startButton.Click += (_, _) =>
        {
            nint foreground = TakeClickForeground(_startButton);
            ForgetRaisedWindow();
            bool startIsForeground = NativeWindows.IsStartMenuWindow(NativeWindows.GetForegroundWindow());
            bool close = _startPressCloses || startIsForeground ||
                Environment.TickCount64 < _startRequestedUntil ||
                _mouseDownObserver is not { IsActive: true } && NativeWindows.IsStartMenuWindow(foreground);
            _startPressCloses = false;
            _startRequestedUntil = 0;
            if (close)
            {
                if (startIsForeground)
                    Activate();
                _startWasForeground = false;
                PlayTileMotion(startGlyph, opening: false);
            }
            else if (NativeWindows.OpenStartMenu())
            {
                _startRequestedUntil = Environment.TickCount64 + 1500;
                PlayTileMotion(startGlyph, opening: true);
                _ = AlignStartMenuToDockAsync();
            }
            else
                ShowError("无法打开开始菜单", "Windows 桌面未响应，请稍后重试。");
        };
        _startButton.ContextMenu = CreateStartMenu();
        Surface.Children.Add(_startButton);

        InputButton.ContextMenu = CreateInputMenu();
        Backdrop.ContextMenu = CreateDockMenu();

        _windowTimer = new DispatcherTimer(DispatcherPriority.Background)
        {
            Interval = TimeSpan.FromSeconds(3)
        };
        _windowTimer.Tick += (_, _) =>
        {
            RefreshWindowGroups(forceBackgroundCheck: false);
            if (_musicTrack is null)
                _ = RefreshMusicAsync();
        };

        SourceInitialized += (_, _) =>
        {
            _source = HwndSource.FromHwnd(new WindowInteropHelper(this).Handle)!;
            _appBar = new DockAppBar(_source.Handle);
            _source.AddHook(WindowMessage);
            RememberForeground(NativeWindows.GetForegroundWindow());
            _foregroundObserver = new NativeWindows.WindowEventObserver(window =>
            {
                RememberForeground(window);
                QueueWindowGroupRefresh();
            }, (window, appeared) =>
            {
                if (appeared || _trackedAppWindows.Contains(window))
                    QueueWindowGroupRefresh();
            });
            if (!_foregroundObserver.Active)
                _windowTimer.Interval = TimeSpan.FromMilliseconds(750);
            _mouseDownObserver = new NativeWindows.MouseDownObserver((x, y) =>
            {
                // Explorer can dismiss the menu before WPF receives this same click.
                _startPressCloses = (_startWasForeground || Environment.TickCount64 < _startRequestedUntil) &&
                    PointerOverStartButton(x, y);
                if (QuickControlsPopup.IsOpen && _quickControls is { } controls &&
                    !ContainsScreenPoint(StatusButtons, x, y) && !ContainsScreenPoint(controls, x, y))
                    Dispatcher.InvokeAsync(() => CloseQuickControls(), DispatcherPriority.Input);
                if (CalendarPopup.IsOpen && !ContainsScreenPoint(SystemClock, x, y) && !ContainsScreenPoint(CalendarSurface, x, y))
                    Dispatcher.InvokeAsync(() => CloseCalendar(), DispatcherPriority.Input);
                if (NotificationsPopup.IsOpen && !ContainsScreenPoint(NotificationButton, x, y) &&
                    !ContainsScreenPoint(NotificationsSurface, x, y))
                    Dispatcher.InvokeAsync(() => CloseNotifications(), DispatcherPriority.Input);
                DismissWindowPreviewOutside(x, y);
            });
            QuickControlsPopup.StaysOpen = _mouseDownObserver.IsActive;
            CalendarPopup.StaysOpen = _mouseDownObserver.IsActive;
            NotificationsPopup.StaysOpen = _mouseDownObserver.IsActive;
        };
        Loaded += (_, _) =>
        {
            _blurBackdrop = DockBackdrop.TryCreate();
            ApplyBackdropColor();
            if (Surface.Opacity != 0)
                RefreshWindows();
            _ = RefreshMusicAsync();
            try
            {
                NetworkInformation.NetworkStatusChanged += OnNetworkStatusChanged;
                _watchingNetwork = true;
            }
            catch (Exception error) when (error is COMException or InvalidOperationException or UnauthorizedAccessException) { }
            PollSystemStrip();
            UpdateNotificationMonitoring();
            UpdateClock(DateTime.Now);
            _clockTimer.Start();
            _windowTimer.Start();
        };
        SizeChanged += (_, _) =>
        {
            if (!_preparingFirstShow)
                PositionDock();
        };
        LocationChanged += (_, _) =>
        {
            CloseWindowPreview(immediate: true);
            CloseStatusPopups(immediate: true);
            QueueBackdropUpdate();
        };
        IsVisibleChanged += (_, _) =>
        {
            if (!IsVisible)
                CloseWindowPreview(immediate: true);
            SyncMusicSpectrum();
            QueueBackdropUpdate();
        };
        Closing += (_, _) =>
        {
            _closing = true;
            PuddingTheme.Changed -= ApplyBackdropColor;
            CloseWindowPreview(immediate: true);
            StopEntrance();
            CompositionTarget.Rendering -= ApplyQueuedAppearance;
            _appearanceUpdateQueued = false;
            CloseStatusPopups(immediate: true);
            UpdateNotificationMonitoring();
            StopMusicLyrics();
            _musicTimer.Stop();
            _musicCoverLoad?.Cancel();
            SyncMusicSpectrum();
            if (_watchingNetwork)
                NetworkInformation.NetworkStatusChanged -= OnNetworkStatusChanged;
            _quickControls?.DisposeBluetooth();
            _settings?.Flush();
            _blurBackdrop?.Dispose();
            _mouseDownObserver?.Dispose();
            _foregroundObserver?.Dispose();
            _appBar?.Dispose();
        };
        Closed += (_, _) =>
        {
            _windowTimer.Stop();
            _clockTimer.Stop();
            StopAnimation();
            _source?.RemoveHook(WindowMessage);
        };
    }

    internal void ShowPrepared(Action? prepareTaskbar)
    {
        _preparingFirstShow = true;
        Surface.Opacity = 0;
        ContentRendered += RevealInitialDock;
        try
        {
            new WindowInteropHelper(this).EnsureHandle();
            RefreshWindows();
            prepareTaskbar?.Invoke();
            PositionDock();
            Show();
        }
        finally { _preparingFirstShow = false; }
    }

    private void RevealInitialDock(object? sender, EventArgs e)
    {
        ContentRendered -= RevealInitialDock;
        PositionDock();
        if (IsVisible && SystemParameters.ClientAreaAnimation)
            StartEntrance();
        Surface.Opacity = 1;
        UpdateBackdrop();
    }

    private nint WindowMessage(nint window, int message, nint wParam, nint lParam, ref bool handled)
    {
        if (message == 0x21)
        {
            RememberForeground(NativeWindows.GetForegroundWindow());
            _foregroundOnActivation = _lastExternalForeground;
            const int leftButtonDown = 0x0201;
            const int rightButtonDown = 0x0204;
            const int noActivate = 3;
            long mouseMessage = (lParam.ToInt64() >> 16) & 0xFFFF;
            if (mouseMessage == leftButtonDown || (mouseMessage == rightButtonDown && InputButton.IsMouseOver))
            {
                handled = true;
                return noActivate;
            }
        }
        else if (message == 0x06)
        {
            bool active = (wParam.ToInt64() & 0xFFFF) != 0;
            if (active)
            {
                RememberForeground(lParam);
                _foregroundOnActivation = _lastExternalForeground;
            }
            _appBar?.NotifyActivation(active);
        }
        else if (message == 0x47)
            _appBar?.NotifyPositionChanged();

        if (message is 0x1A or 0x7E or 0x02E0)
        {
            _appBar?.Invalidate();
            QueuePlacement();
        }
        else if ((uint)message == DockAppBar.TaskbarCreatedMessage)
        {
            _appBar?.ExplorerRestarted();
            _shellFullscreenWindow = 0;
            _arrangingWindows = false;
            QueuePlacement();
        }
        else if ((uint)message == DockAppBar.NotificationMessage)
        {
            switch ((int)wParam)
            {
                case 0:
                case 1:
                    _appBar?.Invalidate();
                    break;
                case 2:
                    _shellFullscreenWindow = lParam != 0 ? NativeWindows.GetForegroundWindow() : 0;
                    break;
                case 3:
                    _arrangingWindows = lParam != 0;
                    break;
            }
            QueuePlacement();
        }

        return 0;
    }

    private void QueuePlacement()
    {
        if (_closing || _placementQueued)
            return;

        _placementQueued = true;
        Dispatcher.InvokeAsync(() =>
        {
            _placementQueued = false;
            if (!_closing)
                UpdateSize();
        }, DispatcherPriority.Loaded);
    }

    private bool IsDockPopupOpen => QuickControlsPopup.IsOpen || CalendarPopup.IsOpen || NotificationsPopup.IsOpen;

    private void QueueWindowGroupRefresh()
    {
        if (_closing || !IsLoaded || _windowGroupRefreshQueued)
            return;
        _windowGroupRefreshQueued = true;
        Dispatcher.InvokeAsync(() =>
        {
            _windowGroupRefreshQueued = false;
            if (!_closing)
                RefreshWindowGroups(forceBackgroundCheck: false);
        }, DispatcherPriority.Background);
    }

    private void RefreshWindows() => RefreshWindowGroups(forceBackgroundCheck: true);

    internal void RefreshForTest() => RefreshWindows();
    internal DockApp ResolveAppForTest(OpenWindow window, IReadOnlyList<DockApp> pinned) => _apps.Resolve(window, pinned);
    internal int RecycleBinTileCountForTest() =>
        _tiles.Count(tile => ReferenceEquals(tile.Group.App, RecycleBinEntry) && Surface.Children.Contains(tile.Button));

    private void RefreshWindowGroups(bool forceBackgroundCheck)
    {
        RefreshInputBadge();
        if (_openMenu is null && _appearanceFile.Refresh())
        {
            ApplyBackdropColor();
            StartAnimation();
            _settings?.RefreshAppearance();
        }

        long now = Environment.TickCount64;
        if (now >= _nextWallpaperCheck)
        {
            _wallpaperEngine = WallpaperEngine.FindRunning();
            _nextWallpaperCheck = now + 2200;
        }

        var ordered = _pinned.Where(app => !app.Background).Select(app => new Group(app, true)).ToList();
        ordered.Insert(0, new Group(PuddingSettingsEntry, true));
        var background = _pinned.Where(app => app.Background).Select(app => new Group(app, true)).ToList();
        if (ShowWallpaperEngine && _wallpaperEngine is { } wallpaper &&
            !_pinned.Any(app => WallpaperEngine.SameInstallation(wallpaper, app.ImagePath)))
            background.Add(new Group(wallpaper, false));
        var groups = ordered.Concat(background).ToDictionary(group => group.App.Id, StringComparer.OrdinalIgnoreCase);
        var recycleBinGroup = new Group(RecycleBinEntry, false);
        groups.Add(RecycleBinEntry.Id, recycleBinGroup);

        _trackedAppWindows.Clear();
        foreach (var window in NativeWindows.Snapshot())
        {
            _trackedAppWindows.Add(window.Handle);
            var app = background.FirstOrDefault(group => WallpaperEngine.SameInstallation(group.App, window.ImagePath))?.App
                ?? _apps.Resolve(window, _pinned);
            if (!groups.TryGetValue(app.Id, out var group))
            {
                group = new Group(app, false);
                groups.Add(app.Id, group);
            }
            group.Windows.Add(window);
        }

        if (_runningTileOrder is { } order)
            foreach (string id in order.Keys.Where(id => !groups.TryGetValue(id, out var group) || group.Pinned).ToArray())
                order.Remove(id);
        var running = groups.Values.Where(group => !group.Pinned && !group.App.Background && !ReferenceEquals(group.App, RecycleBinEntry))
            .OrderBy(group => _runningTileOrder?.GetValueOrDefault(group.App.Id, int.MaxValue) ?? int.MaxValue)
            .ThenBy(group => group.App.Name, StringComparer.CurrentCultureIgnoreCase)
            .ThenBy(group => group.App.Id, StringComparer.OrdinalIgnoreCase);
        ordered.AddRange(running);
        ordered.AddRange(background);
        ordered.Add(recycleBinGroup);

        if (now >= _nextRecycleBinCheck)
        {
            RefreshRecycleBinStatus();
            _nextRecycleBinCheck = now + 2200;
        }

        bool structureChanged = !_tiles.Select(tile => tile.Group.App.Id)
            .SequenceEqual(ordered.Select(group => group.App.Id), StringComparer.OrdinalIgnoreCase);

        if (structureChanged && (_openMenu is not null || IsDockPopupOpen || _draggedTile is not null))
            return;

        bool windowPresenceChanged = !structureChanged && _tiles.Where((tile, index) =>
            (tile.Group.Windows.Count == 0) != (ordered[index].Windows.Count == 0)).Any();
        if (forceBackgroundCheck || structureChanged || windowPresenceChanged || now >= _nextBackgroundCheck)
        {
            _runningBackgroundApps = NativeWindows.RunningBackgroundAppIds(ordered
                .Where(group => group.Windows.Count == 0 &&
                    !ReferenceEquals(group.App, PuddingSettingsEntry) &&
                    !ReferenceEquals(group.App, RecycleBinEntry))
                .Select(group => group.App));
            _nextBackgroundCheck = now + 2200;
        }

        if (structureChanged)
        {
            _preparedLayout = null;
            var existing = _tiles.ToDictionary(tile => tile.Group.App.Id, StringComparer.OrdinalIgnoreCase);
            foreach (var tile in _tiles)
            {
                if (!groups.ContainsKey(tile.Group.App.Id))
                {
                    Surface.Children.Remove(tile.Button);
                    Surface.Children.Remove(tile.Indicator);
                }
            }
            _tiles.Clear();
            foreach (var group in ordered)
            {
                if (!existing.TryGetValue(group.App.Id, out Tile? tile))
                    tile = CreateTile(group);
                _tiles.Add(tile);
            }
        }

        nint foreground = ApplicationForeground();
        var settingsWindow = Application.Current.MainWindow as PuddingWindow;
        for (int i = 0; i < _tiles.Count; i++)
        {
            var tile = _tiles[i];
            tile.Group = ordered[i];
            tile.Button.TabIndex = i + 1;
            bool settingsEntry = ReferenceEquals(tile.Group.App, PuddingSettingsEntry);
            bool recycleBinEntry = ReferenceEquals(tile.Group.App, RecycleBinEntry);
            AppIndicatorState state = recycleBinEntry
                ? AppIndicatorState.Closed
                : ResolveIndicatorState(tile.Group, settingsEntry, settingsWindow, foreground);
            bool animateIndicator = tile.StateInitialized && tile.State != state &&
                IsVisible && IsLoaded && SystemParameters.ClientAreaAnimation;
            tile.State = state;
            tile.StateInitialized = true;
            ApplyIndicatorStyle(tile.Indicator, state, animateIndicator);
            if (settingsEntry || recycleBinEntry)
                continue;
            AutomationProperties.SetHelpText(tile.Button, _exitingApps.Contains(tile.Group.App.Id) ? "正在退出应用" : state switch
            {
                AppIndicatorState.Closed => "启动应用",
                AppIndicatorState.Background => "后台运行，点击打开应用",
                AppIndicatorState.Minimized => tile.Group.Windows.Count == 1 ? "已最小化，点击还原窗口" : $"{tile.Group.Windows.Count} 个已最小化窗口",
                _ => tile.Group.Windows.Count == 1 ? "切换到窗口" : $"{tile.Group.Windows.Count} 个窗口"
            });
        }
        UpdateSize();
        SyncWindowPreview();
    }

    private AppIndicatorState ResolveIndicatorState(Group group, bool settingsEntry, PuddingWindow? settingsWindow, nint foreground)
    {
        if (settingsEntry)
        {
            if (settingsWindow is not { IsVisible: true })
                return AppIndicatorState.Background;
            if (settingsWindow.WindowState == WindowState.Minimized)
                return AppIndicatorState.Minimized;
            return settingsWindow.IsActive ? AppIndicatorState.Active : AppIndicatorState.Open;
        }

        if (group.Windows.Count == 0)
            return _runningBackgroundApps.Contains(group.App.Id) ? AppIndicatorState.Background : AppIndicatorState.Closed;

        if (group.Windows.Any(window => window.Handle == foreground) && !NativeWindows.IsMinimized(foreground))
            return AppIndicatorState.Active;

        return group.Windows.All(window => NativeWindows.IsMinimized(window.Handle))
            ? AppIndicatorState.Minimized
            : AppIndicatorState.Open;
    }

    internal void ApplyIndicatorStyle(Border indicator, AppIndicatorState state, bool animate = false)
    {
        if (state == AppIndicatorState.Closed)
        {
            indicator.BeginAnimation(WidthProperty, null);
            indicator.BeginAnimation(HeightProperty, null);
            indicator.BeginAnimation(Canvas.TopProperty, null);
            indicator.Effect = null;
            indicator.Visibility = Visibility.Hidden;
            return;
        }

        (double targetWidth, double targetHeight, double radius, SolidColorBrush targetBrush) = state switch
        {
            AppIndicatorState.Background => (4d, 4d, 2d, _backgroundIndicatorBrush),
            AppIndicatorState.Minimized => (7d, 2d, 1d, _minimizedIndicatorBrush),
            AppIndicatorState.Open => (10d, 3d, 1.5d, _openIndicatorBrush),
            _ => (16d, 3d, 1.5d, _activeBrush)
        };
        double targetTop = IndicatorCenterY - targetHeight / 2;
        bool canAnimate = animate && indicator.Visibility == Visibility.Visible &&
            indicator.ActualWidth > 0 && indicator.ActualHeight > 0;

        indicator.CornerRadius = new CornerRadius(radius);
        indicator.BorderBrush = null;
        indicator.BorderThickness = new Thickness(0);
        indicator.Effect = state == AppIndicatorState.Active ? ActiveIndicatorGlow : null;
        indicator.Visibility = Visibility.Visible;

        if (canAnimate)
        {
            var duration = TimeSpan.FromMilliseconds(150);
            double fromWidth = indicator.ActualWidth;
            double fromHeight = indicator.ActualHeight;
            double fromTop = Canvas.GetTop(indicator);
            if (!double.IsFinite(fromTop))
                fromTop = targetTop;

            indicator.Width = targetWidth;
            indicator.Height = targetHeight;
            Canvas.SetTop(indicator, targetTop);

            indicator.BeginAnimation(WidthProperty, new DoubleAnimation(fromWidth, targetWidth, duration) { EasingFunction = IndicatorEase, FillBehavior = FillBehavior.Stop });
            indicator.BeginAnimation(HeightProperty, new DoubleAnimation(fromHeight, targetHeight, duration) { EasingFunction = IndicatorEase, FillBehavior = FillBehavior.Stop });
            indicator.BeginAnimation(Canvas.TopProperty, new DoubleAnimation(fromTop, targetTop, duration) { EasingFunction = IndicatorEase, FillBehavior = FillBehavior.Stop });

            Color fromColor = indicator.Background is SolidColorBrush current ? current.Color : targetBrush.Color;
            var animatedBrush = new SolidColorBrush(fromColor);
            indicator.Background = animatedBrush;
            animatedBrush.BeginAnimation(SolidColorBrush.ColorProperty, new ColorAnimation(fromColor, targetBrush.Color, duration) { EasingFunction = IndicatorEase });
        }
        else
        {
            indicator.BeginAnimation(WidthProperty, null);
            indicator.BeginAnimation(HeightProperty, null);
            indicator.BeginAnimation(Canvas.TopProperty, null);
            indicator.Width = targetWidth;
            indicator.Height = targetHeight;
            indicator.Background = targetBrush;
            Canvas.SetTop(indicator, targetTop);
        }
    }

    private static IEasingFunction CreateEaseOut()
    {
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        ease.Freeze();
        return ease;
    }

    private static DropShadowEffect CreateActiveIndicatorGlow()
    {
        var glow = new DropShadowEffect
        {
            Color = Color.FromRgb(52, 211, 153),
            BlurRadius = 7,
            ShadowDepth = 0,
            Opacity = 0.65
        };
        glow.Freeze();
        return glow;
    }

    private void RefreshRecycleBinStatus()
    {
        _recycleBinStatus = RecycleBin.Query();
        if (_recycleBinFace is { } face && RecycleBin.Icon(!_recycleBinStatus.IsEmpty) is { } icon)
            face.Source = icon;
    }

    private async Task EmptyRecycleBinAsync()
    {
        if (_emptyingRecycleBin)
            return;
        _emptyingRecycleBin = true;
        try
        {
            nint owner = new WindowInteropHelper(this).Handle;
            await Task.Run(() => RecycleBin.Empty(owner));
        }
        finally
        {
            _emptyingRecycleBin = false;
            if (!_closing)
            {
                RefreshRecycleBinStatus();
                _nextRecycleBinCheck = Environment.TickCount64 + 2200;
            }
        }
    }

    private Tile CreateTile(Group group)
    {
        bool settingsEntry = ReferenceEquals(group.App, PuddingSettingsEntry);
        bool recycleBinEntry = ReferenceEquals(group.App, RecycleBinEntry);
        var image = settingsEntry ? null : recycleBinEntry ? RecycleBin.Icon(!_recycleBinStatus.IsEmpty) : _apps.Icon(group.App);
        if (image is null && !recycleBinEntry && group.Windows.FirstOrDefault() is { } window)
            image = ShellApps.LoadWindowIcon(window.Handle);
        FrameworkElement face = settingsEntry ? new PuddingDockIcon() : image is null
            ? new TextBlock
            {
                Text = group.App.Name[..1],
                FontSize = 25,
                FontWeight = FontWeights.SemiBold,
                Foreground = (Brush)FindResource("TextBrush")
            }
            : CreateImage(image, Appearance.IconSize);

        var button = CreateButton(face, group.App.Name);
        var indicator = new Border
        {
            Width = 6, Height = 3, CornerRadius = new CornerRadius(2), IsHitTestVisible = false,
            RenderTransform = new TranslateTransform()
        };
        var tile = new Tile(group, button, face, indicator);
        indicator.SizeChanged += (_, _) =>
        {
            if (tile.CenterX > 0)
                ((TranslateTransform)indicator.RenderTransform).X = tile.CenterX - indicator.ActualWidth / 2;
        };
        Panel.SetZIndex(button, 1);
        Panel.SetZIndex(indicator, 1);
        Surface.Children.Add(button);
        Surface.Children.Add(indicator);

        if (settingsEntry)
        {
            AutomationProperties.SetHelpText(button, "打开 Dock 设置，右键打开 Pudding 菜单");
            var settingsMenu = CreateIconMenu(button);
            PopulateDockMenu(settingsMenu);
            button.ContextMenu = settingsMenu;
            button.Click += (_, _) =>
            {
                TakeClickForeground(button);
                if (_openMenu is { } current)
                    current.IsOpen = false;
                ShowSettings();
            };
            return tile;
        }

        if (recycleBinEntry)
        {
            _recycleBinFace = face as Image;
            AutomationProperties.SetHelpText(button, "打开回收站，右键清空回收站，也可拖入文件删除");
            var binMenu = CreateIconMenu(button);
            var openItem = CreateIconMenuItem("打开回收站", DockMenuIcons.Windows, () =>
            {
                if (!RecycleBin.Open())
                    ShowError("无法打开回收站", "Windows 未能打开回收站窗口。");
            });
            var emptyItem = CreateIconMenuItem("清空回收站", DockMenuIcons.Close, () => _ = EmptyRecycleBinAsync());
            emptyItem.Style = (Style)FindResource("DockDangerMenuItem");
            binMenu.Items.Add(openItem);
            binMenu.Items.Add(new Separator { Style = (Style)FindResource("DockMenuSeparator") });
            binMenu.Items.Add(emptyItem);
            button.ContextMenu = binMenu;
            button.ContextMenuOpening += (_, _) =>
            {
                RefreshRecycleBinStatus();
                _nextRecycleBinCheck = Environment.TickCount64 + 2200;
                emptyItem.IsEnabled = !_emptyingRecycleBin && !_recycleBinStatus.IsEmpty;
                if (emptyItem.Header is TextBlock label)
                    label.Text = _emptyingRecycleBin ? "正在清空…" : "清空回收站";
            };
            button.Click += (_, _) =>
            {
                TakeClickForeground(button);
                if (_openMenu is { } current)
                {
                    current.IsOpen = false;
                    return;
                }
                if (RecycleBin.Open())
                    PlayTileMotion(face, opening: true);
                else
                    ShowError("无法打开回收站", "Windows 未能打开回收站窗口。");
            };
            button.AllowDrop = true;
            button.PreviewDragOver += (_, args) =>
            {
                if (args.Data.GetDataPresent(TileDragFormat) || !args.Data.GetDataPresent(DataFormats.FileDrop))
                    return;
                args.Handled = true;
                args.Effects = DragDropEffects.Move;
                DropMarker.Visibility = Visibility.Collapsed;
            };
            button.PreviewDrop += (_, args) =>
            {
                if (args.Data.GetDataPresent(TileDragFormat) || args.Data.GetData(DataFormats.FileDrop) is not string[] paths || paths.Length == 0)
                    return;
                args.Handled = true;
                nint owner = new WindowInteropHelper(this).Handle;
                if (RecycleBin.MoveToRecycleBin(owner, paths))
                {
                    PlayTileMotion(face, opening: false);
                    RefreshRecycleBinStatus();
                    _nextRecycleBinCheck = Environment.TickCount64 + 2200;
                }
            };
            return tile;
        }

        button.MouseEnter += (_, _) => BeginWindowPreviewHover(tile);
        button.MouseLeave += (_, _) => EndWindowPreviewHover(tile);
        button.PreviewMouseLeftButtonDown += (_, e) =>
        {
            _dragCandidate = tile;
            _dragOrigin = e.GetPosition(Surface);
        };
        button.PreviewMouseLeftButtonUp += (_, _) => _dragCandidate = null;
        button.Click += (_, _) => InvokeTile(tile);
        var appMenu = CreateIconMenu(button);
        button.ContextMenu = appMenu;
        button.ContextMenuOpening += (_, _) =>
        {
            var app = tile.Group.App;
            var windows = tile.Group.Windows;
            bool wallpaper = WallpaperEngine.IsPlayer(app.ImagePath);

            var open = CreateMenuItem(app.Name, () => OpenApplication(tile));
            if (image is not null)
                open.Icon = CreateImage(image, MenuAppIconSize);
            open.IsEnabled = tile.Group.Windows.Count > 0 || tile.Group.App.LaunchItem.Length > 0;

            var pin = CreateIconMenuItem(tile.Group.Pinned ? "从 Dock 取消固定" : "固定到 Dock",
                tile.Group.Pinned ? DockMenuIcons.Unpin : DockMenuIcons.Pin,
                () => SetPinned(tile.Group.App, !tile.Group.Pinned));
            pin.IsEnabled = tile.Group.Pinned || tile.Group.App.LaunchItem.Length > 0;
            appMenu.Items.Clear();
            appMenu.ClearValue(MaxHeightProperty);
            var jumpList = ShellJumpLists.Read(app, windows);
            if (jumpList.Count > 0)
            {
                AddJumpListItems(appMenu, jumpList, image);
                FitMenuAboveDock(appMenu);
                appMenu.Items.Add(new Separator { Style = (Style)FindResource("DockMenuSeparator") });
            }
            if (wallpaper)
            {
                appMenu.Items.Add(CreateMenuItem("更换壁纸", () => OpenWallpaperBrowser(tile)));
                if (app.ImagePath is { } player && NativeWindows.HasRunningAppImage(player))
                {
                    appMenu.Items.Add(CreateMenuItem("暂停壁纸", () => ControlWallpaper(tile, "pause")));
                    appMenu.Items.Add(CreateMenuItem("继续播放壁纸", () => ControlWallpaper(tile, "play")));
                }
            }
            else
                appMenu.Items.Add(open);
            string? filePath = ShellApps.ResolveFilePath(app, windows);
            if (!wallpaper && filePath is not null)
            {
                string adminTarget = !string.IsNullOrWhiteSpace(app.LaunchItem) &&
                    System.IO.Path.IsPathFullyQualified(app.LaunchItem) && File.Exists(app.LaunchItem)
                    ? app.LaunchItem
                    : filePath;
                appMenu.Items.Add(CreateIconMenuItem("以管理员身份运行", DockMenuIcons.Shield, () =>
                {
                    if (!ShellApps.RunAsAdministrator(adminTarget, out bool cancelled) && !cancelled)
                        ShowError("无法以管理员身份运行", app.Name);
                }));
            }
            appMenu.Items.Add(pin);
            if (wallpaper && !tile.Group.Pinned)
                appMenu.Items.Add(CreateMenuItem("隐藏此常驻图标", () => ((App)Application.Current).Runtime.HideWallpaperEngine()));
            var trayIcon = app.Background || windows.Count == 0 ? TrayIcons.FindVisibleIcon(app) : null;
            if (trayIcon is not null)
            {
                appMenu.Items.Add(CreateIconMenuItem("打开原托盘菜单", DockMenuIcons.Windows,
                    () => Dispatcher.InvokeAsync(async () =>
                    {
                        if (!await TrayIcons.OpenContextMenuAsync(trayIcon))
                            ShowError("无法打开原托盘菜单", $"Windows 未能将焦点移到 {app.Name} 的托盘图标。");
                    }, DispatcherPriority.Input)));
            }
            if (windows.Count > 1)
            {
                appMenu.Items.Add(CreateIconMenuItem("选择窗口…", DockMenuIcons.Windows,
                    () => Dispatcher.InvokeAsync(() => ShowWindowMenu(tile))));
            }
            if (filePath is not null)
            {
                appMenu.Items.Add(new Separator { Style = (Style)FindResource("DockMenuSeparator") });
                appMenu.Items.Add(CreateIconMenuItem("打开文件所在的位置", DockMenuIcons.Folder, () =>
                {
                    if (!ShellApps.OpenFileLocation(filePath))
                        ShowError("无法打开文件位置", filePath);
                }));
                appMenu.Items.Add(CreateIconMenuItem("复制文件地址", DockMenuIcons.CopyPath, () =>
                {
                    try
                    {
                        Clipboard.SetText(filePath);
                        _ = ShowDockTipAsync(button, "已复制文件地址");
                    }
                    catch (ExternalException)
                    {
                        _ = ShowDockTipAsync(button, "剪贴板暂不可用，请重试。");
                    }
                }));
                appMenu.Items.Add(CreateIconMenuItem("属性", DockMenuIcons.Properties, () =>
                {
                    if (!ShellApps.ShowFileProperties(filePath, new WindowInteropHelper(this).Handle))
                        ShowError("无法打开属性", filePath);
                }));
            }
            bool canExit = CanExitApplication(app, windows);
            if (windows.Count > 0 || canExit)
                appMenu.Items.Add(new Separator { Style = (Style)FindResource("DockMenuSeparator") });
            if (windows.Count > 0)
            {
                var closeWindow = CreateIconMenuItem(windows.Count > 1 ? "关闭窗口…" : "关闭窗口", DockMenuIcons.Close,
                    () => Dispatcher.InvokeAsync(() => CloseAppWindow(tile)));
                closeWindow.Style = (Style)FindResource("DockDangerMenuItem");
                appMenu.Items.Add(closeWindow);
                if (windows.Count > 1)
                {
                    var closeAll = CreateIconMenuItem("关闭所有窗口", DockMenuIcons.Close,
                        () => Dispatcher.InvokeAsync(() => CloseAllAppWindows(tile)));
                    closeAll.Style = (Style)FindResource("DockDangerMenuItem");
                    appMenu.Items.Add(closeAll);
                }
            }
            if (canExit || _exitingApps.Contains(app.Id))
            {
                var exit = CreateIconMenuItem(_exitingApps.Contains(app.Id) ? "正在退出…" : "退出应用", DockMenuIcons.Exit,
                    () => Dispatcher.InvokeAsync(() => ExitApplicationAsync(app, button)));
                exit.Style = (Style)FindResource("DockDangerMenuItem");
                exit.Tag = "exit-application";
                exit.IsEnabled = !_exitingApps.Contains(app.Id);
                appMenu.Items.Add(exit);
            }
        };
        return tile;
    }

    private Button CreateButton(FrameworkElement child, string name)
    {
        Button button = new()
        {
            Content = child,
            Style = (Style)FindResource("DockButton"),
            RenderTransform = new MatrixTransform()
        };
        AutomationProperties.SetName(button, name);
        button.PreviewMouseLeftButtonDown += (_, _) =>
        {
            CloseWindowPreview();
            _pressedButton = button;
            _foregroundAtPress = ForegroundForClick();
        };
        button.PreviewKeyDown += (_, _) => _pressedButton = null;
        return button;
    }

    private void InvokeTile(Tile tile)
    {
        nint foreground = TakeClickForeground(tile.Button);
        if (_openMenu is { } currentMenu)
        {
            bool sameTile = ReferenceEquals(currentMenu.PlacementTarget, tile.Button);
            currentMenu.IsOpen = false;
            if (sameTile)
                return;
        }

        RefreshWindows();
        var windows = _tiles.FirstOrDefault(item => ShellApps.SameId(item.Group.App.Id, tile.Group.App.Id))
            ?.Group.Windows ?? [];
        bool repeat = ShellApps.SameId(_raisedApp, tile.Group.App.Id);
        if (!repeat)
            ForgetRaisedWindow();

        nint owner = NativeWindows.RootOwner(foreground);
        var active = windows.FirstOrDefault(window =>
            (window.Handle == foreground || window.Handle == owner) && !NativeWindows.IsMinimized(window.Handle));
        if (active is null && repeat)
            active = windows.FirstOrDefault(window =>
                (_raisedWindow == 0 || window.Handle == _raisedWindow) && !NativeWindows.IsMinimized(window.Handle));

        if (active is not null)
        {
            SwitchWindow(tile, active, minimize: true);
            return;
        }

        switch (windows.Count)
        {
            case 0:
                if (WallpaperEngine.IsPlayer(tile.Group.App.ImagePath))
                {
                    OpenWallpaperBrowser(tile);
                    return;
                }
                _ = OpenBackgroundApplicationAsync(tile);
                break;
            case 1:
                SwitchWindow(tile, windows[0], minimize: false);
                break;
            default:
                ShowWindowMenu(tile);
                break;
        }
    }

    private void OpenWallpaperBrowser(Tile tile)
    {
        if (WallpaperEngine.OpenBrowser(tile.Group.App))
            PlayTileMotion(tile.Face, opening: true);
        else
            _ = ShowDockTipAsync(tile.Button, "未能打开 Wallpaper Engine 的壁纸列表。");
    }

    private void ControlWallpaper(Tile tile, string command)
    {
        if (!WallpaperEngine.Control(tile.Group.App, command))
            _ = ShowDockTipAsync(tile.Button, "Wallpaper Engine 未能接收命令。");
    }

    internal void HideAutomaticWallpaperIcon()
    {
        ShowWallpaperEngine = false;
        RefreshWindows();
    }

    private void OpenApplication(Tile tile)
    {
        if (tile.Group.Windows.FirstOrDefault() is { } window)
            SwitchWindow(tile, window, minimize: false);
        else
            _ = OpenBackgroundApplicationAsync(tile);
    }

    private async Task OpenBackgroundApplicationAsync(Tile tile)
    {
        var app = tile.Group.App;
        if (_exitingApps.Contains(app.Id) || !_openingApps.Add(app.Id))
            return;
        try
        {
            // Ordinary pinned applications can also be hidden in the tray.
            // Restore their existing main window before invoking a single-instance launcher.
            if (NativeWindows.FindHiddenAppWindow(app.ImagePath) is { } hidden)
            {
                NativeWindows.SwitchTo(hidden.Handle, minimize: false);
                if (await WaitForWindowAsync())
                    return;
            }
            if (TrayIcons.FindIcon(app, requireVisible: !_shellTaskbarHidden) is { } trayIcon &&
                TrayIcons.Invoke(trayIcon) && await WaitForWindowAsync())
                return;
            if (ShellApps.SameId(_raisedApp, app.Id) && Environment.TickCount64 < _launchRequestedUntil)
                return;
            LaunchApplication(tile);
        }
        finally { _openingApps.Remove(app.Id); }

        async Task<bool> WaitForWindowAsync()
        {
            bool restored = false;
            for (int attempt = 0; attempt < 10 && !_closing; attempt++)
            {
                await Task.Delay(50);
                var window = NativeWindows.Snapshot().FirstOrDefault(window =>
                    ShellApps.SameId(_apps.Resolve(window, _pinned).Id, app.Id));
                if (window is null)
                    continue;
                restored = true;
                if (!NativeWindows.SwitchTo(window.Handle, minimize: false))
                    continue;
                _raisedApp = app.Id;
                _raisedWindow = window.Handle;
                _launchRequestedUntil = 0;
                PlayTileMotion(tile.Face, opening: true);
                RefreshWindows();
                return true;
            }
            if (restored && !_closing)
            {
                RefreshWindows();
                await ShowDockTipAsync(tile.Button, $"{app.Name} 的窗口已恢复，请再次点击切换。");
            }
            return restored || _closing;
        }
    }

    private void LaunchApplication(Tile tile)
    {
        if (!_apps.Launch(tile.Group.App))
        {
            ShowError("无法启动", tile.Group.App.Name);
            return;
        }

        _raisedApp = tile.Group.App.Id;
        _raisedWindow = 0;
        _launchRequestedUntil = Environment.TickCount64 + 6000;
        PlayTileMotion(tile.Face, opening: true);
    }

    private void ShowWindowMenu(Tile tile, Action<OpenWindow>? selectWindow = null)
    {
        if (tile.Group.Windows.Count == 0 || !Surface.Children.Contains(tile.Button))
            return;

        var menu = CreateIconMenu(tile.Button);
        var image = _apps.Icon(tile.Group.App);
        selectWindow ??= window => SwitchWindow(tile, window, minimize: false);
        foreach (var window in tile.Group.Windows)
        {
            var item = CreateMenuItem(window.Title, () => selectWindow(window));
            if (image is not null)
                item.Icon = CreateImage(image, MenuAppIconSize);
            menu.Items.Add(item);
        }
        menu.IsOpen = true;
        PlayTileMotion(tile.Face, opening: true);
    }

    private void SwitchWindow(Tile tile, OpenWindow window, bool minimize)
    {
        if (NativeWindows.SwitchTo(window.Handle, minimize))
        {
            ForgetRaisedWindow();
            if (!minimize)
            {
                _raisedApp = tile.Group.App.Id;
                _raisedWindow = window.Handle;
            }
            PlayTileMotion(tile.Face, opening: !minimize);
            Dispatcher.InvokeAsync(RefreshWindows, DispatcherPriority.Background);
        }
        else
            ShowError(minimize ? "无法最小化窗口" : "无法切换窗口", window.Title);
    }

    private void CloseAppWindow(Tile tile)
    {
        RefreshWindows();
        if (!Surface.Children.Contains(tile.Button))
            return;

        if (tile.Group.Windows.Count == 1)
            CloseWindow(tile.Group.Windows[0]);
        else if (tile.Group.Windows.Count > 1)
            ShowWindowMenu(tile, CloseWindow);
    }

    private void CloseWindow(OpenWindow window)
    {
        if (!NativeWindows.Snapshot().Any(current =>
                current.Handle == window.Handle && current.ProcessId == window.ProcessId))
            return;

        if (!NativeWindows.RequestClose(window.Handle))
        {
            ShowError("无法关闭窗口", window.Title);
            return;
        }
        if (_raisedWindow == window.Handle)
            ForgetRaisedWindow();
    }

    private void CloseAllAppWindows(Tile tile)
    {
        RefreshWindows();
        if (!Surface.Children.Contains(tile.Button))
            return;

        List<string> failures = [];
        foreach (var window in tile.Group.Windows)
        {
            if (!NativeWindows.IsSameWindow(window))
                continue;
            if (!NativeWindows.RequestClose(window))
                failures.Add(window.Title);
            else if (_raisedWindow == window.Handle)
                ForgetRaisedWindow();
        }
        if (failures.Count > 0)
            ShowError("部分窗口无法关闭", string.Join(Environment.NewLine, failures));
    }

    private bool CanExitImage(DockApp app, string? image) =>
        NativeWindows.CanExitAppImage(image) && (AppExitPolicy.HasCooperativeTrayExit(image) ||
            !_pinned.Concat(_apps.Catalog).Any(other =>
                ShellApps.SameId(other.ImagePath, image) && !ShellApps.SameId(other.Id, app.Id)));

    private bool CanExitApplication(DockApp app, IReadOnlyList<OpenWindow> windows)
    {
        if (app.Id.Contains('!'))
            return NativeWindows.PackagedAppProcessImages(app.Id).Count > 0;
        return windows.Any(window => CanExitImage(app, window.ImagePath)) ||
            app.ImagePath is { } path && CanExitImage(app, path) && NativeWindows.HasRunningAppImage(path);
    }

    private async Task ExitApplicationAsync(DockApp app, Button button)
    {
        if (_closing || !_exitingApps.Add(app.Id))
            return;

        UpdateExitFeedback();

        var targets = new Dictionary<uint, SafeProcessHandle>();
        var imageTargets = new Dictionary<uint, string>();
        try
        {
            var groups = NativeWindows.Snapshot().ToLookup(window => WallpaperEngine.SameInstallation(app, window.ImagePath)
                ? app.Id : _apps.Resolve(window, _pinned).Id,
                StringComparer.OrdinalIgnoreCase);
            var windows = groups[app.Id].ToArray();
            var otherWindows = groups.Where(group => !ShellApps.SameId(group.Key, app.Id)).SelectMany(group => group).ToArray();
            var otherPids = otherWindows.Select(window => window.ProcessId).ToHashSet();
            var otherImages = otherWindows.Select(window => window.ImagePath).ToHashSet(StringComparer.OrdinalIgnoreCase);
            bool packaged = app.Id.Contains('!');

            if (!packaged)
                foreach (var window in windows)
                    AddTarget(window.ProcessId, window.ImagePath);

            var images = packaged ? [] : windows.Select(window => window.ImagePath).Append(app.ImagePath).OfType<string>()
                .Where(image => CanExitImage(app, image) && !otherImages.Contains(image))
                .Distinct(StringComparer.OrdinalIgnoreCase).ToArray();
            DiscoverTargets();

            string? cooperativeImage = images.FirstOrDefault(AppExitPolicy.HasCooperativeTrayExit);
            var frameOwners = windows.Where(window => targets.ContainsKey(window.ProcessId) && window.OwnerProcessId != window.ProcessId)
                .ToDictionary(window => window.Handle, window => window.OwnerProcessId);
            if (targets.Count == 0)
            {
                await ShowDockTipAsync(button, $"找不到可退出的 {app.Name} 进程。");
                return;
            }

            var running = Running();
            var restartRequested = new HashSet<uint>();
            bool trayCommand = !_shellTaskbarHidden && TrayIcons.FindVisibleIcon(app) is { } trayIcon &&
                await TrayIcons.OpenExitMenuAsync(trayIcon, app, running);
            if (trayCommand)
                running = await WaitForExitAsync();
            if (_closing)
                return;
            if (running.Count > 0 && !trayCommand)
            {
                var matching = imageTargets.Where(pair => ShellApps.SameId(pair.Value, cooperativeImage) && running.Contains(pair.Key))
                    .Select(pair => pair.Key).ToHashSet();
                uint primary = cooperativeImage is null ? 0 : AppExitPolicy.PrimaryProcess(cooperativeImage, matching, windows);
                uint[] roots = primary != 0 ? [primary] : NativeWindows.RootProcessIds(running);
                foreach (uint pid in roots)
                {
                    if (!targets.TryGetValue(pid, out var main))
                        continue;
                    restartRequested.Add(pid);
                    bool? requested = await RestartManager.RequestProcessExitAsync(pid, main);
                    // Fall back to WM_CLOSE only if Restart Manager could not send
                    // a shutdown. Do not send a second close after a save/cancel dialog.
                    if (requested is null)
                        foreach (var window in windows.Where(window => window.ProcessId == pid))
                            NativeWindows.RequestClose(window);
                }
                running = await WaitForExitAsync();
            }

            if (_closing)
                return;
            if (running.Count > 0 && NativeWindows.VisibleAppWindows(running, frameOwners).Count == 0)
            {
                bool requested = false;
                foreach (uint pid in NativeWindows.RootProcessIds(running))
                {
                    if (!restartRequested.Add(pid) || !targets.TryGetValue(pid, out var process))
                        continue;
                    requested = true;
                    await RestartManager.RequestProcessExitAsync(pid, process);
                }
                if (requested)
                    running = await WaitForExitAsync();
            }

            if (_closing)
                return;
            if (running.Count > 0 && NativeWindows.VisibleAppWindows(running, frameOwners).Count == 0)
            {
                bool terminated = false;
                foreach (uint pid in NativeWindows.RootProcessIds(running))
                    if (imageTargets.TryGetValue(pid, out string? image))
                        terminated |= NativeWindows.TerminateAppProcess(pid, image);
                if (terminated)
                    running = await WaitForExitAsync(8);

                if (!_closing && running.Count > 0 && NativeWindows.VisibleAppWindows(running, frameOwners).Count == 0)
                {
                    bool terminatedChildren = false;
                    foreach (uint pid in running.ToArray())
                        if (imageTargets.TryGetValue(pid, out string? image))
                            terminatedChildren |= NativeWindows.TerminateAppProcess(pid, image);
                    if (terminatedChildren)
                        running = await WaitForExitAsync(8);
                }
            }

            if (_closing)
                return;
            running = Running();
            bool remains = running.Count > 0;
            if (remains && NativeWindows.VisibleAppWindows(running, frameOwners).Count == 0)
                await ShowDockTipAsync(button, $"{app.Name} 仍在后台运行。应用没有完成退出。");
            else if (remains)
                await ShowDockTipAsync(button, $"{app.Name} 仍在运行，请检查应用窗口。");

            if (ShellApps.SameId(_raisedApp, app.Id))
                ForgetRaisedWindow();
            if (!_closing)
                RefreshWindows();

            void AddTarget(uint pid, string? image)
            {
                if (image is not null && !otherPids.Contains(pid) && !targets.ContainsKey(pid) &&
                    (packaged || CanExitImage(app, image)) &&
                    NativeWindows.OpenAppExitProcess(pid, image) is { } process)
                {
                    targets.Add(pid, process);
                    imageTargets.Add(pid, image);
                }
            }
            void DiscoverTargets()
            {
                var candidates = packaged ? NativeWindows.PackagedAppProcessImages(app.Id) :
                    NativeWindows.AppProcessImages(images, targets.Where(pair => NativeWindows.IsAppProcessRunning(pair.Value))
                        .ToDictionary(pair => pair.Key, pair => imageTargets[pair.Key]));
                foreach (var pair in candidates)
                {
                    // A PID can be reused after its old handle has signalled exit.
                    if (targets.TryGetValue(pair.Key, out var old) && !NativeWindows.IsAppProcessRunning(old))
                    {
                        old.Dispose();
                        targets.Remove(pair.Key);
                        imageTargets.Remove(pair.Key);
                    }
                    AddTarget(pair.Key, pair.Value);
                }
            }
            HashSet<uint> Running()
            {
                DiscoverTargets();
                return targets.Where(pair => NativeWindows.IsAppProcessRunning(pair.Value))
                    .Select(pair => pair.Key).ToHashSet();
            }

            async Task<HashSet<uint>> WaitForExitAsync(int maxSteps = 16)
            {
                var pending = Running();
                int quietSteps = 0;
                for (int step = 0; step < maxSteps && quietSteps < 3 && !_closing; step++)
                {
                    await Task.Delay(75);
                    pending = Running();
                    quietSteps = pending.Count == 0 ? quietSteps + 1 : 0;
                }
                return pending;
            }

        }
        finally
        {
            foreach (var process in targets.Values)
                process.Dispose();
            _exitingApps.Remove(app.Id);
            UpdateExitFeedback();
        }

        void UpdateExitFeedback()
        {
            bool pending = _exitingApps.Contains(app.Id);
            foreach (var tile in _tiles.Where(tile => ShellApps.SameId(tile.Group.App.Id, app.Id)))
            {
                AutomationProperties.SetHelpText(tile.Button, pending ? "正在退出应用" : tile.Group.Windows.Count switch
                {
                    0 => "启动应用",
                    1 => "切换到窗口",
                    _ => $"{tile.Group.Windows.Count} 个窗口"
                });
                if (tile.Button.ContextMenu is not { } menu) continue;
                var items = menu.Items.OfType<MenuItem>().Where(item => item.Tag as string == "exit-application").ToArray();
                if (items.Length == 0) continue;
                bool running = pending || CanExitApplication(app, tile.Group.Windows);
                foreach (var item in items)
                {
                    string label = pending ? "正在退出…" : running ? "退出应用" : "已退出";
                    if (item.Header is TextBlock text) text.Text = label;
                    else item.Header = label;
                    AutomationProperties.SetName(item, label);
                    item.IsEnabled = !pending && running;
                }
            }
        }
    }

    private void ForgetRaisedWindow()
    {
        _raisedApp = null;
        _raisedWindow = 0;
        _launchRequestedUntil = 0;
    }

    private static void PlayTileMotion(FrameworkElement face, bool opening)
    {
        if (!SystemParameters.ClientAreaAnimation)
            return;

        if (face.RenderTransform is not TranslateTransform offset)
        {
            offset = new TranslateTransform();
            face.RenderTransform = offset;
        }

        var motion = new DoubleAnimationUsingKeyFrames { FillBehavior = FillBehavior.Stop };
        motion.KeyFrames.Add(new LinearDoubleKeyFrame(offset.Y, KeyTime.FromTimeSpan(TimeSpan.Zero)));
        motion.KeyFrames.Add(new EasingDoubleKeyFrame(opening ? -4 : 2.5,
            KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(75)), new QuadraticEase { EasingMode = EasingMode.EaseOut }));
        motion.KeyFrames.Add(new EasingDoubleKeyFrame(0,
            KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(165)), new QuadraticEase { EasingMode = EasingMode.EaseInOut }));
        offset.BeginAnimation(TranslateTransform.YProperty, motion);
    }

    private nint ApplicationForeground()
    {
        nint foreground = NativeWindows.GetForegroundWindow();
        RememberForeground(foreground);
        return _lastExternalForeground;
    }

    private void RememberForeground(nint foreground)
    {
        if (foreground == 0)
            return;

        if (NativeWindows.IsPuddingWindow(foreground))
        {
            _startWasForeground = false;
            return;
        }

        if (foreground != _lastExternalForeground || !_startWasForeground)
            _startWasForeground = NativeWindows.IsStartMenuWindow(foreground);
        if (_startWasForeground)
            _startRequestedUntil = 0;
        _lastExternalForeground = foreground;
    }

    private bool PointerOverStartButton(int x, int y)
    {
        if (!IsVisible || _source is not { IsDisposed: false })
            return false;

        var position = _startButton.PointFromScreen(new Point(x, y));
        return new Rect(_startButton.RenderSize).Contains(position);
    }

    private nint ForegroundForClick()
    {
        nint foreground = NativeWindows.GetForegroundWindow();
        if (NativeWindows.IsPuddingWindow(foreground))
            return _foregroundOnActivation;

        RememberForeground(foreground);
        return foreground;
    }

    private nint TakeClickForeground(Button button)
    {
        nint foreground = ReferenceEquals(_pressedButton, button) ? _foregroundAtPress : ForegroundForClick();
        _pressedButton = null;
        _foregroundOnActivation = 0;
        return foreground;
    }

    private void SetPinned(DockApp app, bool pinned)
    {
        var updated = _pinned.Where(item => !ShellApps.SameId(item.Id, app.Id)).ToList();
        if (pinned)
            updated.Add(app);

        try
        {
            SavePinned(updated);
        }
        catch (IOException)
        {
            ShowError("无法保存固定应用", app.Name);
        }
        catch (UnauthorizedAccessException)
        {
            ShowError("无法保存固定应用", app.Name);
        }
    }

    private void SavePinned(IReadOnlyList<DockApp> updated)
    {
        DockPins.Write(updated);
        foreach (var previous in _pinned)
            if (!updated.Any(app => ShellApps.SameId(app.LaunchItem, previous.LaunchItem)))
                DockPins.DeleteShortcut(previous.LaunchItem);
        _pinned.Clear();
        _pinned.AddRange(updated);
        _settings?.RefreshPinned(_pinned);
        RefreshWindows();
    }

    private void ShowSettings()
    {
        ((App)Application.Current).ShowFeature(PuddingFeature.Dock);
    }

    internal DockSettingsView SettingsView => _settings ??= new(_apps, _pinned, _appearanceFile, QueueAppearanceUpdate, SavePinned);
    internal void ReleaseSettingsView()
    {
        var settings = _settings;
        _settings = null;
        settings?.Flush();
        if (_reservedAppearanceWhileEditing is not null)
            QueueAppearanceUpdate();
    }

    private void QueueAppearanceUpdate()
    {
        if (_closing)
            return;

        if (_settings?.IsAppearanceVisible == true)
            _reservedAppearanceWhileEditing ??= _appearanceFile.Committed;
        else
            _reservedAppearanceWhileEditing = null;

        if (_appearanceUpdateQueued)
            return;
        _appearanceUpdateQueued = true;
        CompositionTarget.Rendering += ApplyQueuedAppearance;
    }

    private void ApplyQueuedAppearance(object? sender, EventArgs e)
    {
        CompositionTarget.Rendering -= ApplyQueuedAppearance;
        _appearanceUpdateQueued = false;
        if (_closing) return;
        UpdateSize();
        StartAnimation();
    }


    private ContextMenu CreateStartMenu()
    {
        var menu = CreateIconMenu(_startButton);
        menu.Style = (Style)FindResource("StartMenuStyle");
        _startButton.ContextMenuOpening += (_, _) => FitMenuAboveDock(menu);

        StartLinks.Populate(menu, ShowError);
        return menu;
    }

    private void RefreshInputBadge()
    {
        if (!_inputModeChanging)
            UpdateInputBadge(InputProfiles.ModeBadge(ForegroundForInput()));
    }

    private nint ForegroundForInput()
    {
        nint foreground = ForegroundForClick();
        return foreground != 0 ? foreground : _lastExternalForeground;
    }

    private void UpdateInputBadge(string? badge)
    {
        if (badge is null)
            return;
        InputBadge.Data = DockMenuIcons.InputGlyph(badge);
        AutomationProperties.SetName(InputButton, $"输入法，{badge}");
    }

    private async void ToggleInputMode(object sender, RoutedEventArgs e)
    {
        if (_inputModeChanging)
            return;

        nint target = ForegroundForInput();
        CloseOpenMenu();
        CloseStatusPopups();
        _inputModeChanging = true;
        try
        {
            string? switched = await WaitForInputTargetAsync(target)
                ? await InputProfiles.ToggleModeAsync(target, allowTrayFallback: !_shellTaskbarHidden)
                : null;
            if (!_closing)
            {
                UpdateInputBadge(switched);
                InputButton.ToolTip = switched is not null ? "左键切换中英，右键查看输入法设置" : "暂未确认中英切换。请选中输入框，或右键查看输入法设置。";
            }
        }
        finally { _inputModeChanging = false; }
    }

    private async Task<bool> WaitForInputTargetAsync(nint target)
    {
        if (target == 0 || NativeWindows.IsMinimized(target))
            return false;

        // Windows can briefly report no foreground window during click activation.
        for (int attempt = 0; attempt < 6 && !_closing; attempt++)
        {
            nint foreground = NativeWindows.GetForegroundWindow();
            if (foreground == target)
                return true;
            if (foreground != 0 && !NativeWindows.IsPuddingWindow(foreground))
                return false;
            if (attempt == 1)
                NativeWindows.SwitchTo(target, minimize: false);
            await Task.Delay(25);
        }
        return false;
    }

    private DockMenu CreateInputMenu()
    {
        var menu = CreateMenu(InputButton, InputPopupLeft, _statusPopupBrush, DockPopupGap);
        menu.Style = (Style)FindResource("InputMenuStyle");
        menu.Background = _statusPopupBrush;
        InputProfile? currentProfile = null;
        var settings = CreateInputSettingsButton();
        AutomationProperties.SetName(settings, "输入法设置");
        settings.Click += (_, _) =>
        {
            menu.IsOpen = false;
            if (!InputProfiles.OpenSettings(currentProfile, new WindowInteropHelper(this).Handle))
                ShowError("无法打开输入法设置", currentProfile?.Name ?? "Windows 输入法设置");
        };
        menu.Tag = settings;
        menu.Opened += (_, _) => InputButton.SetResourceReference(Control.BackgroundProperty, "DockControlSelection");
        menu.Closed += (_, _) => InputButton.ClearValue(Control.BackgroundProperty);
        InputButton.ContextMenuOpening += (_, _) => currentProfile = PopulateInputMenu(menu);
        return menu;
    }

    private Button CreateInputSettingsButton()
    {
        var button = new Button { Style = (Style)FindResource("InputMenuSettingsButton") };
        var content = new DockPanel { LastChildFill = true };

        var gearPath = new System.Windows.Shapes.Path
        {
            Data = DockMenuIcons.Settings,
            StrokeThickness = 1.5,
            StrokeStartLineCap = PenLineCap.Round,
            StrokeEndLineCap = PenLineCap.Round,
            StrokeLineJoin = PenLineJoin.Round
        };
        gearPath.SetBinding(System.Windows.Shapes.Path.StrokeProperty,
            new System.Windows.Data.Binding(nameof(Button.Foreground)) { Source = button });
        var gearCanvas = new Canvas { Width = 24, Height = 24 };
        gearCanvas.Children.Add(gearPath);
        var gearBox = new Viewbox { Width = 14, Height = 14, Margin = new Thickness(0, 0, 9, 0), Child = gearCanvas };
        DockPanel.SetDock(gearBox, Dock.Left);
        content.Children.Add(gearBox);

        var chevronGeometry = Geometry.Parse("M 9,5 L 16,12 L 9,19");
        chevronGeometry.Freeze();
        var chevronPath = new System.Windows.Shapes.Path
        {
            Data = chevronGeometry,
            StrokeThickness = 1.7,
            StrokeStartLineCap = PenLineCap.Round,
            StrokeEndLineCap = PenLineCap.Round,
            StrokeLineJoin = PenLineJoin.Round
        };
        chevronPath.SetBinding(System.Windows.Shapes.Path.StrokeProperty,
            new System.Windows.Data.Binding(nameof(Button.Foreground)) { Source = button });
        var chevronCanvas = new Canvas { Width = 24, Height = 24 };
        chevronCanvas.Children.Add(chevronPath);
        var chevronBox = new Viewbox { Width = 11, Height = 11, Opacity = 0.65, Margin = new Thickness(8, 0, 0, 0), Child = chevronCanvas };
        DockPanel.SetDock(chevronBox, Dock.Right);
        content.Children.Add(chevronBox);

        content.Children.Add(new TextBlock { Text = "输入法设置", VerticalAlignment = VerticalAlignment.Center });
        button.Content = content;
        return button;
    }

    private InputProfile? PopulateInputMenu(DockMenu menu)
    {
        nint target = ForegroundForInput();

        IReadOnlyList<InputProfile> profiles = [];
        try { profiles = InputProfiles.Read(); }
        catch (Exception error) when (error is COMException or InvalidOperationException or UnauthorizedAccessException) { }

        var rowStyle = (Style)FindResource("InputMenuRow");
        menu.Items.Clear();
        if (profiles.Count == 0)
        {
            menu.Items.Add(new MenuItem
            {
                Style = (Style)FindResource("InputMenuEmptyRow"),
                Header = "暂时无法读取输入法"
            });
        }
        foreach (var profile in profiles)
        {
            var item = CreateInputMenuItem(menu, profile, target, rowStyle);
            menu.Items.Add(item);
        }
        FitMenuAboveDock(menu);
        return profiles.FirstOrDefault(profile => profile.Active);
    }

    private MenuItem CreateInputMenuItem(DockMenu menu, InputProfile profile, nint target, Style rowStyle)
    {
        bool showLanguage = !string.IsNullOrWhiteSpace(profile.Language) &&
            !string.Equals(profile.Name, profile.Language, StringComparison.CurrentCultureIgnoreCase);

        var header = new DockPanel { LastChildFill = true };
        string monogram = InputLanguageBadge(profile.Native.Language);
        var badge = new Border
        {
            Width = 26,
            Height = 26,
            CornerRadius = new CornerRadius(6),
            Margin = new Thickness(0, 0, 10, 0),
            VerticalAlignment = VerticalAlignment.Center,
            BorderThickness = new Thickness(1),
            Background = (Brush)FindResource(profile.Active ? "InputMenuActiveBadgeBrush" : "InputMenuBadgeBrush"),
            BorderBrush = (Brush)FindResource(profile.Active ? "InputMenuActiveBadgeBorderBrush" : "InputMenuBadgeBorderBrush"),
            Child = new TextBlock
            {
                Text = monogram,
                FontSize = monogram.Length > 1 ? 10.5 : 11.5,
                FontWeight = profile.Active ? FontWeights.SemiBold : FontWeights.Medium,
                Foreground = (Brush)FindResource(profile.Active ? "InputMenuActiveBadgeTextBrush" : "InputMenuBadgeTextBrush"),
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center
            }
        };
        DockPanel.SetDock(badge, Dock.Left);
        header.Children.Add(badge);

        var labels = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        labels.Children.Add(new TextBlock
        {
            Text = profile.Name,
            FontWeight = profile.Active ? FontWeights.SemiBold : FontWeights.Normal,
            Foreground = (Brush)FindResource(profile.Active ? "InputMenuActiveTextBrush" : "TextBrush"),
            TextTrimming = TextTrimming.CharacterEllipsis
        });
        if (showLanguage)
        {
            labels.Children.Add(new TextBlock
            {
                Text = profile.Language,
                FontSize = 11,
                Foreground = (Brush)FindResource("InputMenuSubtitleBrush"),
                Margin = new Thickness(0, 1, 0, 0),
                TextTrimming = TextTrimming.CharacterEllipsis
            });
        }
        header.Children.Add(labels);

        var item = new MenuItem
        {
            Style = rowStyle,
            Header = header,
            IsChecked = profile.Active,
            ToolTip = showLanguage ? $"{profile.Name}\n{profile.Language}" : profile.Name
        };
        if (profile.Active)
        {
            var check = new System.Windows.Shapes.Path
            {
                Data = DockMenuIcons.Check,
                Stroke = _activeBrush,
                StrokeThickness = 1.9,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round,
                StrokeLineJoin = PenLineJoin.Round
            };
            var canvas = new Canvas { Width = 24, Height = 24 };
            canvas.Children.Add(check);
            item.Icon = new Viewbox { Child = canvas };
            AutomationProperties.SetName(item, $"{profile.Name}，当前");
            item.Click += (_, _) => menu.IsOpen = false;
        }
        else
        {
            AutomationProperties.SetName(item, profile.Name);
            item.Click += (_, _) => _ = SwitchInputProfileAsync(menu, profile, target);
        }
        return item;
    }

    private static string InputLanguageBadge(ushort language)
    {
        switch (language & 0x3ff)
        {
            case 0x04: return "中";
            case 0x09: return "EN";
            case 0x11: return "日";
            case 0x12: return "한";
        }
        try
        {
            string code = CultureInfo.GetCultureInfo(language).TwoLetterISOLanguageName.ToUpperInvariant();
            if (code.Length is > 0 and <= 2)
                return code;
        }
        catch (CultureNotFoundException) { }
        return "A";
    }

    private double InputPopupLeft(double width)
    {
        double dockLeft = Canvas.GetLeft(Backdrop);
        double dockRight = dockLeft + Backdrop.ActualWidth;
        double centered = InputButton.TranslatePoint(new Point(), Surface).X + (InputButton.ActualWidth - width) / 2;
        return Math.Clamp(centered, dockLeft, Math.Max(dockLeft, dockRight - width));
    }

    private async Task SwitchInputProfileAsync(DockMenu menu, InputProfile profile, nint target)
    {
        if (_inputModeChanging)
            return;

        _inputModeChanging = true;
        try
        {
            menu.IsOpen = false;
            await Dispatcher.Yield(DispatcherPriority.Input);
            if (await WaitForInputTargetAsync(target) && await InputProfiles.ActivateAsync(profile, target))
            {
                UpdateInputBadge(InputProfiles.ModeBadge(target));
                return;
            }
        }
        finally { _inputModeChanging = false; }

        await ShowDockTipAsync(InputButton, $"未能切换到{profile.Name}，请重试。");
    }

    private async Task ShowDockTipAsync(FrameworkElement anchor, string message)
    {
        if (!anchor.IsVisible)
            anchor = Backdrop;
        if (_closing || !anchor.IsVisible || PresentationSource.FromVisual(Backdrop) is null)
            return;

        var surface = new Border
        {
            Style = (Style)FindResource("DockMenuSurface"),
            Padding = new Thickness(12, 7, 12, 7),
            MaxWidth = 280,
            Child = new TextBlock
            {
                Text = message,
                Foreground = (Brush)FindResource("TextBrush"),
                FontFamily = new FontFamily("Segoe UI, Microsoft YaHei UI"),
                FontSize = 12,
                TextWrapping = TextWrapping.Wrap
            }
        };
        var backdrop = new MenuBackdrop(_statusPopupBrush);
        var popup = new Popup
        {
            PlacementTarget = Backdrop,
            Placement = PlacementMode.Custom,
            AllowsTransparency = true,
            Focusable = false,
            StaysOpen = true,
            IsHitTestVisible = false,
            Child = surface,
            CustomPopupPlacementCallback = (size, _, _) => PlaceDockPopup(size, Backdrop,
                width => CenteredPopupLeft(anchor, width), DockPopupGap)
        };
        popup.Opened += (_, _) => backdrop.Open(surface);
        popup.Closed += (_, _) => backdrop.Close();
        popup.IsOpen = true;
        await Task.Delay(TimeSpan.FromSeconds(2));
        if (_closing || !popup.IsOpen)
            popup.IsOpen = false;
        else
            backdrop.BeginClose(() => popup.IsOpen = false);
    }

    internal void ConfigureQuickControls(QuickControlModules modules, Func<QuickControlModules, bool> save)
    {
        _quickControlModules = modules;
        _saveQuickControlModules = save;
        _quickControls?.ConfigureModules(modules, save);
    }

    internal QuickControlsPanel QuickControls
    {
        get
        {
            if (_quickControls is { } existing)
                return existing;

            var panel = _quickControls = new QuickControlsPanel();
            panel.ConfigureModules(_quickControlModules, _saveQuickControlModules);
            panel.ConfigureBackgroundApps(_apps, () => _pinned, SetPinned);
            panel.PreviewKeyDown += DismissQuickControls;
            panel.StateChanged += () =>
            {
                _statusVolume = panel.CurrentVolume;
                RefreshSystemStrip();
            };
            QuickControlsPopup.Child = panel;
            return panel;
        }
    }

    private void ToggleQuickControls(object sender, RoutedEventArgs e)
    {
        if (sender is not Button { Tag: QuickControlPage page } button)
            return;
        if (QuickControlsPopup.IsOpen && !_quickControlsBackdrop.IsClosing && ReferenceEquals(button, _quickControlAnchor))
        {
            CloseQuickControls();
            return;
        }
        OpenQuickControls(page, button);
    }

    private void CloseQuickControls(bool immediate = false)
    {
        if (!QuickControlsPopup.IsOpen)
            return;
        if (immediate || _closing)
        {
            QuickControlsPopup.IsOpen = false;
            return;
        }
        _quickControlsBackdrop.BeginClose(() => QuickControlsPopup.IsOpen = false);
    }

    private void CloseStatusPopups(bool immediate = false)
    {
        CloseQuickControls(immediate);
        CloseCalendar(immediate);
        CloseNotifications(immediate);
    }

    private void CloseOpenMenu(bool immediate = false)
    {
        if (_openMenu is DockMenu dockMenu)
            dockMenu.CloseAnimated(immediate || _closing);
        else if (_openMenu is { } menu)
            menu.IsOpen = false;
    }

    private void OpenQuickControls(QuickControlPage page, FrameworkElement anchor)
    {
        if (_closing || !Backdrop.IsVisible || PresentationSource.FromVisual(Backdrop) is null)
            return;

        CloseOpenMenu();
        CloseCalendar();
        CloseNotifications();
        ClearSystemSelection();
        _quickControlAnchor = anchor;
        if (anchor is Button button)
            button.SetResourceReference(Control.BackgroundProperty, "DockControlSelection");

        var work = NativeWindows.WorkArea();
        RefreshNetworkStatus();
        var dpi = VisualTreeHelper.GetDpi(Backdrop);
        QuickControls.Width = Math.Clamp(work.Width / dpi.DpiScaleX - 16, 1, QuickControls.MaxWidth);
        QuickControls.PanelSurface.Background = _statusPopupBrush;
        double dockTop = Backdrop.PointToScreen(new Point()).Y;
        QuickControls.MaxHeight = Math.Max(1, (dockTop - work.Top) / dpi.DpiScaleY - 16);
        QuickControls.Begin(page);
        if (QuickControlsPopup.IsOpen)
        {
            QuickControlsOpened(this, EventArgs.Empty);
            return;
        }
        QuickControlsPopup.IsOpen = true;
    }

    private double StatusPopupLeft(double width) => Canvas.GetLeft(Backdrop) + Backdrop.ActualWidth - width;

    private double CenteredPopupLeft(FrameworkElement anchor, double width)
    {
        double dockLeft = Canvas.GetLeft(Backdrop);
        double dockRight = dockLeft + Backdrop.ActualWidth;
        double anchorCenter = anchor.TranslatePoint(new Point(anchor.ActualWidth / 2, 0), Surface).X;
        double centered = anchorCenter - width / 2;
        return Math.Clamp(centered, dockLeft, Math.Max(dockLeft, dockRight - width));
    }

    private void QuickControlsOpened(object? sender, EventArgs e)
    {
        HideCaption(immediate: true);
        _pointer = double.PositiveInfinity;
        StartAnimation();
        _quickControlsBackdrop.Open(QuickControls.PanelSurface);
        Dispatcher.InvokeAsync(() =>
        {
            if (QuickControlsPopup.IsOpen)
                Keyboard.Focus(QuickControls);
        }, DispatcherPriority.Input);
    }

    private void QuickControlsClosed(object? sender, EventArgs e)
    {
        _quickControls?.End();
        _quickControlsBackdrop.Close();
        ClearSystemSelection();
    }

    private void ClearSystemSelection()
    {
        if (_quickControlAnchor is Button button)
            button.ClearValue(Control.BackgroundProperty);
        _quickControlAnchor = null;
    }

    private void DismissQuickControls(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Escape || !QuickControlsPopup.IsOpen)
            return;
        var anchor = _quickControlAnchor;
        CloseQuickControls();
        anchor?.Focus();
        e.Handled = true;
    }

    private void PollSystemStrip()
    {
        long now = Environment.TickCount64;
        if (now < _nextStatusPoll || QuickControlsPopup.IsOpen)
            return;
        _nextStatusPoll = now + 2500;
        if (_networkStatus is null || !_watchingNetwork && now >= _nextNetworkPoll)
            RefreshNetworkStatus();
        var volume = SystemAudio.Read();
        if (volume == _statusVolume)
            return;
        _statusVolume = volume;
        RefreshSystemStrip();
    }

    private void OnNetworkStatusChanged(object sender) => Dispatcher.InvokeAsync(() =>
    {
        if (!_closing)
            RefreshNetworkStatus();
    }, DispatcherPriority.Background);

    private void RefreshNetworkStatus()
    {
        _nextNetworkPoll = Environment.TickCount64 + 10000;
        var status = ReadNetworkStatus();
        if (_networkStatus == status)
            return;
        _networkStatus = status;
        RefreshSystemStrip();
    }

    private void RefreshSystemStrip()
    {
        var (networkIcon, networkName) = _networkStatus ?? (DockMenuIcons.OfflineNetwork, "网络未连接");
        NetworkBadge.Data = DockMenuIcons.StatusGlyph(networkIcon);
        NetworkBadge.Opacity = networkIcon == DockMenuIcons.OfflineNetwork ? 0.65 : 1;
        var volume = _statusVolume;
        VolumeBadge.Opacity = volume.HasValue ? 1 : 0.55;
        VolumeBadge.Data = DockMenuIcons.StatusGlyph(volume is { Muted: true } ? DockMenuIcons.Muted : DockMenuIcons.Volume);
        string volumeText = volume is { } current ? current.Muted ? "已静音" : $"音量 {current.Level * 100:0}%" : "音量不可用";
        QuickControlsButton.ToolTip = $"{networkName} · {volumeText}";
    }

    private static (Geometry Icon, string Name) ReadNetworkStatus()
    {
        try
        {
            var profile = NetworkInformation.GetInternetConnectionProfile();
            if (profile is null || profile.GetNetworkConnectivityLevel() == NetworkConnectivityLevel.None)
                profile = NetworkInformation.GetConnectionProfiles()
                    .FirstOrDefault(item => item.GetNetworkConnectivityLevel() != NetworkConnectivityLevel.None);
            if (profile is not null)
                return (profile.IsWlanConnectionProfile ? DockMenuIcons.Wifi : DockMenuIcons.WiredNetwork, profile.ProfileName);
        }
        catch (Exception error) when (error is COMException or InvalidOperationException or UnauthorizedAccessException)
        {
            return (DockMenuIcons.OfflineNetwork, "网络状态不可用");
        }
        return (DockMenuIcons.OfflineNetwork, "网络未连接");
    }

    internal void UpdateClock(DateTime now)
    {
        ClockTime.Text = now.ToString("HH:mm:ss", CultureInfo.InvariantCulture);
        UpdateCalendarDate(now.Date);
        _clockTimer.Interval = TimeSpan.FromMilliseconds(1000 - now.Millisecond);
    }

    private static bool ContainsScreenPoint(FrameworkElement element, int x, int y) =>
        PresentationSource.FromVisual(element) is not null &&
        new Rect(element.RenderSize).Contains(element.PointFromScreen(new Point(x, y)));

    private ContextMenu CreateDockMenu()
    {
        double clickX = 0;
        Backdrop.ContextMenuOpening += (_, args) => clickX = Math.Clamp(args.CursorLeft, 0, Backdrop.ActualWidth);
        var menu = CreateMenu(Backdrop, popupWidth => Canvas.GetLeft(Backdrop) +
            Math.Min(clickX, Math.Max(0, Backdrop.ActualWidth - popupWidth)));
        PopulateDockMenu(menu);
        return menu;
    }

    private void PopulateDockMenu(DockMenu menu)
    {
        menu.Items.Add(CreateIconMenuItem("打开 Pudding…", DockMenuIcons.Home, () => ((App)Application.Current).ShowFeature(PuddingFeature.Home)));
        menu.Items.Add(CreateIconMenuItem("Dock 设置…", DockMenuIcons.Settings, ShowSettings));
        menu.Items.Add(CreateIconMenuItem("常驻应用…", DockMenuIcons.Pin, () =>
            Dispatcher.InvokeAsync(() => OpenQuickControls(QuickControlPage.Background, StatusButtons), DispatcherPriority.Background)));
        var themeMenu = new MenuItem
        {
            Header = "主题",
            Style = (Style)FindResource("StartMenuItem")
        };
        MenuItem CreateThemeOption(string label, PuddingThemeMode mode)
        {
            var option = new MenuItem
            {
                Header = label,
                Style = (Style)FindResource("StartMenuItem"),
                Tag = mode
            };
            option.Click += (_, _) => ((App)Application.Current).Runtime.SetTheme(mode);
            return option;
        }
        var themeSystem = CreateThemeOption("跟随系统", PuddingThemeMode.System);
        var themeDark = CreateThemeOption("黑夜", PuddingThemeMode.Dark);
        var themeLight = CreateThemeOption("白天", PuddingThemeMode.Light);
        themeMenu.Items.Add(themeSystem);
        themeMenu.Items.Add(themeDark);
        themeMenu.Items.Add(themeLight);
        DockMenu.UseSubmenuBackdrop(themeMenu);
        menu.Items.Add(themeMenu);
        menu.Items.Add(new Separator { Style = (Style)FindResource("DockMenuSeparator") });
        menu.Items.Add(CreateIconMenuItem("任务管理器", DockMenuIcons.TaskManager, () =>
        {
            if (!StartLinks.OpenTaskManager())
                ShowError("无法打开任务管理器", "Windows 未能启动任务管理器。");
        }));
        const string hideTaskbar = "隐藏 Windows 任务栏";
        const string showTaskbar = "恢复 Windows 任务栏";
        var taskbar = CreateIconMenuItem(hideTaskbar, DockMenuIcons.Taskbar, () =>
        {
            var runtime = ((App)Application.Current).Runtime;
            runtime.SetTaskbarHidden(!runtime.TaskbarHidden);
            if (runtime.SaveError is { } error)
                _ = ShowDockTipAsync(Backdrop, error);
        });
        menu.Items.Add(taskbar);
        menu.Opened += (_, _) =>
        {
            string action = _shellTaskbarHidden ? showTaskbar : hideTaskbar;
            ((TextBlock)taskbar.Header).Text = action;
            AutomationProperties.SetName(taskbar, action);
            var currentTheme = ((App)Application.Current).Runtime.Theme;
            themeSystem.Header = currentTheme == PuddingThemeMode.System ? "✓  跟随系统" : "跟随系统";
            themeDark.Header = currentTheme == PuddingThemeMode.Dark ? "✓  黑夜" : "黑夜";
            themeLight.Header = currentTheme == PuddingThemeMode.Light ? "✓  白天" : "白天";
        };
        var closeDock = CreateIconMenuItem("关闭 Dock", DockMenuIcons.Close, () => ((App)Application.Current).Runtime.SetDockEnabled(false));
        closeDock.Style = (Style)FindResource("DockDangerMenuItem");
        menu.Items.Add(closeDock);
        menu.Items.Add(new Separator { Style = (Style)FindResource("DockMenuSeparator") });
        var exitPudding = CreateIconMenuItem("退出 Pudding", DockMenuIcons.Exit, () => ((App)Application.Current).RequestExit());
        exitPudding.Style = (Style)FindResource("DockDangerMenuItem");
        menu.Items.Add(exitPudding);
    }

    private static MenuItem CreateMenuItem(string text, Action action)
    {
        var item = new MenuItem
        {
            Header = new TextBlock
            {
                Text = text,
                TextTrimming = TextTrimming.CharacterEllipsis
            }
        };
        AutomationProperties.SetName(item, text);
        item.Click += (_, _) => action();
        return item;
    }

    private void AddJumpListItems(DockMenu menu, IReadOnlyList<ShellJumpGroup> jumpList, ImageSource? appIcon)
    {
        var headingStyle = (Style)FindResource("JumpListHeading");
        foreach (var group in jumpList)
        {
            var heading = new MenuItem { Style = headingStyle, Header = new TextBlock
            {
                Text = group.Title,
                TextTrimming = TextTrimming.CharacterEllipsis
            } };
            AutomationProperties.SetName(heading, group.Title);
            menu.Items.Add(heading);
            foreach (var entry in group.Entries)
            {
                void LaunchEntry()
                {
                    if (!ShellJumpLists.Invoke(entry, new WindowInteropHelper(this).Handle))
                        ShowError("无法打开此条目", entry.Title);
                }
                var icon = entry.IconPath is { } path ? ShellApps.LoadShortcutIcon(path, entry.IconIndex) : null;
                if (icon is null && group.Title == "任务")
                    icon = appIcon;
                var item = icon is null
                    ? CreateIconMenuItem(entry.Title, DockMenuIcons.File, LaunchEntry)
                    : CreateMenuItem(entry.Title, LaunchEntry);
                if (icon is not null)
                    item.Icon = CreateImage(icon, MenuAppIconSize);
                item.ToolTip = entry.Title;
                menu.Items.Add(item);
            }
        }
    }

    private void FitMenuAboveDock(DockMenu menu)
    {
        if (PresentationSource.FromVisual(Backdrop) is null)
            return;
        double top = Backdrop.PointToScreen(new Point()).Y;
        double scale = VisualTreeHelper.GetDpi(Backdrop).DpiScaleY;
        menu.MaxHeight = Math.Max(96, (top - NativeWindows.WorkArea().Top) / scale - 10);
    }

    private static MenuItem CreateIconMenuItem(string text, Geometry geometry, Action action, Brush? iconBrush = null)
    {
        var item = CreateMenuItem(text, action);
        var icon = new System.Windows.Shapes.Path
        {
            Data = geometry,
            StrokeThickness = 1.5,
            StrokeStartLineCap = PenLineCap.Round,
            StrokeEndLineCap = PenLineCap.Round,
            StrokeLineJoin = PenLineJoin.Round
        };
        if (iconBrush is null)
            icon.SetBinding(System.Windows.Shapes.Path.StrokeProperty,
                new System.Windows.Data.Binding(nameof(MenuItem.Foreground)) { Source = item });
        else
            icon.Stroke = iconBrush;
        // Retain the source artwork's margins on its common 24-unit grid.
        var canvas = new Canvas { Width = 24, Height = 24 };
        canvas.Children.Add(icon);
        item.Icon = new Viewbox { Child = canvas };
        return item;
    }

    private void ShowError(string title, string detail)
    {
        MessageBox.Show(this, detail, $"Pudding · {title}", MessageBoxButton.OK, MessageBoxImage.Warning);
    }

    private DockMenu CreateIconMenu(Button button) =>
        CreateMenu(button, width => CenteredPopupLeft(button, width));

    private async Task AlignStartMenuToDockAsync()
    {
        nint moved = 0;
        for (int attempt = 0; attempt < 30 && !_closing; attempt++)
        {
            await Task.Delay(15);
            if (_closing || !IsVisible || PresentationSource.FromVisual(Backdrop) is null)
                return;

            nint foreground = NativeWindows.GetForegroundWindow();
            if (!NativeWindows.IsStartMenuWindow(foreground))
            {
                if (moved != 0)
                    return;
                continue;
            }

            if (!NativeWindows.GetWindowRect(foreground, out var rect) || rect.Width <= 0 || rect.Height <= 0)
                continue;

            var dpi = VisualTreeHelper.GetDpi(Backdrop);
            var work = NativeWindows.WorkArea();
            Point dockTopLeft = Backdrop.PointToScreen(new Point(0, 0));
            Point startTopLeft = _startButton.PointToScreen(new Point(0, 0));
            int edge = (int)Math.Ceiling(8 * dpi.DpiScaleX);
            int left = Math.Clamp((int)Math.Round(dockTopLeft.X), work.Left + edge,
                Math.Max(work.Left + edge, work.Right - rect.Width - edge));
            double anchorTop = Math.Min(dockTopLeft.Y, startTopLeft.Y);
            int top = Math.Max(work.Top + edge, (int)Math.Floor(anchorTop - rect.Height - 10 * dpi.DpiScaleY));
            if (rect.Left != left || rect.Top != top)
                NativeWindows.TryMoveWindow(foreground, left, top);
            moved = foreground;
            if (attempt >= 8)
                return;
        }
    }

    private DockMenu CreateMenu(FrameworkElement anchor, Func<double, double> surfaceLeft, SolidColorBrush? tint = null, double gap = DockPopupGap)
    {
        var menu = new DockMenu(tint)
        {
            Style = (Style)FindResource("DockMenuStyle"),
            PlacementTarget = anchor,
            Placement = PlacementMode.Custom,
            CustomPopupPlacementCallback = (popup, _, _) => PlaceDockPopup(popup, anchor, surfaceLeft, gap)
        };
        ContextMenuService.SetPlacement(anchor, PlacementMode.Custom);
        TrackMenu(menu);
        return menu;
    }

    private CustomPopupPlacement[] PlaceDockPopup(Size popup, FrameworkElement anchor, Func<double, double> surfaceLeft, double gap)
    {
        // WPF supplies popup dimensions in device pixels.
        var dpi = VisualTreeHelper.GetDpi(anchor);
        Point origin = anchor.TranslatePoint(new Point(), Surface);
        double anchorTop = Canvas.GetTop(Backdrop);
        double desiredSurfaceLeft = surfaceLeft(popup.Width / dpi.DpiScaleX);
        double left = (desiredSurfaceLeft - origin.X) * dpi.DpiScaleX;
        if (PresentationSource.FromVisual(Surface) is not null)
        {
            var work = NativeWindows.WorkArea();
            double edge = Math.Ceiling(8 * dpi.DpiScaleX);
            double originScreenX = Surface.PointToScreen(origin).X;
            double minLeft = work.Left + edge - originScreenX;
            double maxLeft = Math.Max(minLeft, work.Right - popup.Width - edge - originScreenX);
            left = Math.Clamp(left, minLeft, maxLeft);
        }
        double top = (anchorTop - origin.Y) * dpi.DpiScaleY;
        double bottom = (Canvas.GetTop(Backdrop) + Backdrop.ActualHeight - origin.Y) * dpi.DpiScaleY;
        double gapPixels = gap * dpi.DpiScaleY;
        return
        [
            new CustomPopupPlacement(new Point(left, top - popup.Height - gapPixels), PopupPrimaryAxis.Horizontal),
            new CustomPopupPlacement(new Point(left, bottom + gapPixels), PopupPrimaryAxis.Horizontal)
        ];
    }

    private void TrackMenu(ContextMenu menu)
    {
        menu.Opened += (_, _) =>
        {
            CloseWindowPreview(immediate: true);
            CloseStatusPopups();
            _openMenu = menu;
            StopAnimation();
            HideCaption(immediate: true);
        };
        menu.Closed += (_, _) =>
        {
            if (!ReferenceEquals(_openMenu, menu))
                return;

            _openMenu = null;
            if (_closing)
                return;
            _pointer = double.PositiveInfinity;
            RefreshWindows();
            StartAnimation();
        };
    }

    private void MovePointer(object sender, MouseEventArgs e)
    {
        if (_openMenu is not null || IsDockPopupOpen || _draggedTile is not null || DropMarker.IsVisible || _windowPreview is not null)
            return;
        _pointer = SystemStrip.IsMouseOver ? double.PositiveInfinity : e.GetPosition(Surface).X;
        StartAnimation();
    }

    private void LeaveDock(object sender, MouseEventArgs e)
    {
        _pointer = double.PositiveInfinity;
        if (_openMenu is null && _draggedTile is null && !DropMarker.IsVisible && _windowPreview is null)
            StartAnimation();
    }

    private void StartAnimation()
    {
        if (_renderingHover || _closing || !IsVisible || _openMenu is not null)
            return;
        _lastHoverFrame = null;
        _renderingHover = true;
        CompositionTarget.Rendering += AnimateDock;
    }

    private void StopAnimation()
    {
        if (!_renderingHover)
            return;
        CompositionTarget.Rendering -= AnimateDock;
        _renderingHover = false;
    }

    private void AnimateDock(object? sender, EventArgs e)
    {
        if (e is not RenderingEventArgs frame || frame.RenderingTime == _lastHoverFrame)
            return;
        double elapsed = _lastHoverFrame is { } last ? (frame.RenderingTime - last).TotalSeconds : 1d / 60;
        _lastHoverFrame = frame.RenderingTime;
        if (!UpdateHover(Math.Clamp(elapsed, 0.001, 0.05)))
            StopAnimation();
    }

    private bool UpdateHover(double elapsed)
    {
        if (_preparedLayout is not { } layout)
            return false;
        double pointer = _pointer - Canvas.GetLeft(Backdrop);
        bool moving = AdvanceScale(ref _startScale, ref _startVelocity, layout.TargetScale(0, pointer), elapsed);
        for (int i = 0; i < _tiles.Count; i++)
        {
            var tile = _tiles[i];
            moving |= AdvanceScale(ref tile.Scale, ref tile.Velocity, layout.TargetScale(i + 1, pointer), elapsed);
        }

        RenderIcons(layout);
        return moving;
    }

    private static bool AdvanceScale(ref double scale, ref double velocity, double target, double elapsed)
    {
        const double frequency = 22;
        double offset = scale - target;
        double decay = Math.Exp(-frequency * elapsed);
        double initial = velocity + frequency * offset;
        scale = target + (offset + initial * elapsed) * decay;
        velocity = (velocity - frequency * initial * elapsed) * decay;
        if (Math.Abs(scale - target) >= .002 || Math.Abs(velocity) >= .03)
            return true;

        scale = target;
        velocity = 0;
        return false;
    }

    private DockAppearance Appearance => _appearanceFile.Current;

    private void ApplyBackdropColor()
    {
        _activeBrush = (SolidColorBrush)FindResource("DockActiveIndicatorBrush");
        _openIndicatorBrush = (SolidColorBrush)FindResource("DockOpenIndicatorBrush");
        _minimizedIndicatorBrush = (SolidColorBrush)FindResource("DockMinimizedIndicatorBrush");
        _backgroundIndicatorBrush = (SolidColorBrush)FindResource("DockBackgroundIndicatorBrush");
        foreach (var tile in _tiles)
            ApplyIndicatorStyle(tile.Indicator, tile.State);

        if (ColorConverter.ConvertFromString(Appearance.Background) is Color color)
        {
            _statusPopupBrush.Color = PuddingTheme.StatusPopupTint(color);
            Color surfaceColor = PuddingTheme.DockBackdropFallback(color);
            if (_blurBackdrop is not null)
            {
                Color glass = PuddingTheme.DockGlassTint(color);
                _blurBackdrop.SetTint(glass.A, glass.R, glass.G, glass.B);
                surfaceColor.A = 1; // Keep the WPF hit target without drawing a second tinted surface.
            }
            var brush = new SolidColorBrush(surfaceColor);
            brush.Freeze();
            Backdrop.Background = brush;
        }
    }

    private void QueueBackdropUpdate()
    {
        if (_closing || _blurBackdrop is null || _backdropUpdateQueued)
            return;

        _backdropUpdateQueued = true;
        Dispatcher.InvokeAsync(() =>
        {
            _backdropUpdateQueued = false;
            UpdateBackdrop();
        }, DispatcherPriority.Render);
    }

    private void UpdateBackdrop()
    {
        if (_closing || _source is not { IsDisposed: false } || _blurBackdrop is null)
            return;
        if (!IsVisible || !IsLoaded || Surface.Opacity == 0)
        {
            _blurBackdrop.Hide();
            return;
        }

        double left = Canvas.GetLeft(Backdrop);
        double top = Canvas.GetTop(Backdrop);
        if (!double.IsFinite(left) || !double.IsFinite(top) || !double.IsFinite(Backdrop.Width))
            return;

        Point a = Surface.PointToScreen(new Point(left, top));
        Point b = Surface.PointToScreen(new Point(left + Backdrop.Width, top + Backdrop.Height));
        int x = (int)Math.Round(a.X);
        int y = (int)Math.Round(a.Y);
        int radius = (int)Math.Round(Appearance.CornerRadius * VisualTreeHelper.GetDpi(this).DpiScaleX);
        if (NativeWindows.GetWindowRect(_source.Handle, out var bounds))
            _blurBackdrop.Place(_source.Handle, x, y, (int)Math.Round(b.X) - x, (int)Math.Round(b.Y) - y, radius, bounds);
    }

    private DockIconLayout IconLayout => new(Appearance, _tiles.Count + 1, _density);

    private void UpdateSize()
    {
        double scale = _source?.CompositionTarget?.TransformToDevice.M11 ?? VisualTreeHelper.GetDpi(this).DpiScaleX;
        double available = NativeWindows.WorkArea().Width / scale - 16;
        SystemStrip.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        double systemStripWidth = SystemStrip.DesiredSize.Width + SystemStripEndPadding;
        double fixedWidth = 2 * Appearance.HorizontalPadding + _tiles.Count * DockIconLayout.Gap + systemStripWidth;
        _density = Math.Clamp((available - fixedWidth) / ((_tiles.Count + 1) * (Appearance.IconSize + DockIconLayout.CellPadding)), 0.2, 1);
        // Reserve a transparent host large enough for every icon size. Preview
        // changes then resize only the visuals, not the layered native window.
        double maxDensity = Math.Clamp((available - fixedWidth) /
            ((_tiles.Count + 1) * (DockControls.MaximumIconSize + DockIconLayout.CellPadding)), 0.2, 1);
        var largestLayout = new DockIconLayout(Appearance with { IconSize = DockControls.MaximumIconSize }, _tiles.Count + 1, maxDensity);
        double width = Math.Ceiling(Math.Max(largestLayout.Width + systemStripWidth, Math.Min(available, 230)));
        if (Width != width)
            Width = width;
        LayoutDock(systemStripWidth);
        if (!_preparingFirstShow)
            PositionDock();
    }

    private void PositionDock()
    {
        if (_closing || _source is not { IsDisposed: false } || (!IsLoaded && !_preparingFirstShow))
            return;

        double scale = _source.CompositionTarget?.TransformToDevice.M22 ?? VisualTreeHelper.GetDpi(this).DpiScaleY;
        int gap = (int)Math.Round(Appearance.BottomGap * scale);
        // Keep maximized windows steady while the appearance editor is visible,
        // including when a new preview value is saved on disk.
        var reservation = _reservedAppearanceWhileEditing ?? _appearanceFile.Committed;
        int reserveHeight = (int)Math.Round(reservation.BottomGap * scale) + (int)Math.Ceiling(reservation.EffectiveHeight * scale);
        var display = NativeWindows.PrimaryDisplay();
        var reserved = _appBar?.Reserve(display.Screen, reserveHeight);

        if (!_preparingFirstShow && (_arrangingWindows || NativeWindows.IsPrimaryFullscreen(display, _shellFullscreenWindow)))
        {
            StopEntrance();
            CloseStatusPopups(immediate: true);
            _blurBackdrop?.Hide();
            CloseOpenMenu(immediate: true);
            _pointer = double.PositiveInfinity;
            StopAnimation();
            if (IsVisible)
                Hide();
            return;
        }

        bool topmost = _shellTaskbarHidden || reserved.HasValue;
        if (Topmost != topmost)
            Topmost = topmost;
        int transparentInset = (int)Math.Round((Height - BackdropBottom) * scale);
        var available = reserved ?? display.Work;
        if (_shellTaskbarHidden)
            available.Bottom = display.Screen.Bottom;
        NativeWindows.PositionDock(_source.Handle, available, gap - transparentInset);
        if (!IsVisible && !_preparingFirstShow)
        {
            Show();
            StartAnimation();
        }
        QueueBackdropUpdate();
    }

    internal void SetShellTaskbarHidden(bool hidden)
    {
        _shellTaskbarHidden = hidden;
        _appBar?.Invalidate();
        QueuePlacement();
    }

    private void LayoutDock(double systemStripWidth)
    {
        var layout = IconLayout;
        if (_preparedLayout != layout || _preparedWidth != Width)
        {
            _preparedLayout = layout;
            _preparedWidth = Width;
            double backdropWidth = layout.Width + systemStripWidth;
            double left = (Width - backdropWidth) / 2;
            double top = BackdropBottom - layout.Height;
            Backdrop.Width = backdropWidth;
            Backdrop.Height = layout.Height;
            Backdrop.CornerRadius = new CornerRadius(layout.Appearance.CornerRadius);
            SetLeft(Backdrop, left);
            Canvas.SetTop(Backdrop, top);
            double controlsInset = Math.Min(4, layout.Appearance.HorizontalPadding);
            SetLeft(SystemStrip, left + layout.Width - controlsInset);
            Canvas.SetTop(SystemStrip, top + (layout.Height - SystemStrip.DesiredSize.Height) / 2);
            QueueMusicSpectrumPlacement();
            QueueBackdropUpdate();

            if (_iconScales.Length != layout.Count)
            {
                _iconScales = new double[layout.Count];
                _restingIcons = new DockIconPlacement[layout.Count];
                _hoveredIcons = new DockIconPlacement[layout.Count];
            }
            Array.Fill(_iconScales, 1);
            layout.Arrange(_iconScales, _restingIcons);
            PlaceIcon(_startButton, _restingIcons[0], left, top);
            for (int i = 0; i < _tiles.Count; i++)
            {
                var tile = _tiles[i];
                PlaceIcon(tile.Button, _restingIcons[i + 1], left, top);
            }
        }
        RenderIcons(layout);
    }

    private void RenderIcons(DockIconLayout layout)
    {
        double left = Canvas.GetLeft(Backdrop);
        double top = Canvas.GetTop(Backdrop);
        _iconScales[0] = _startScale;
        for (int i = 0; i < _tiles.Count; i++)
            _iconScales[i + 1] = _tiles[i].Scale;
        layout.Arrange(_iconScales, _hoveredIcons);

        RenderIcon(_startButton, _restingIcons[0], _hoveredIcons[0]);
        int hoveredIndex = _startButton.IsMouseOver ? 0 : -1;
        for (int i = 0; i < _tiles.Count; i++)
        {
            var tile = _tiles[i];
            var position = _hoveredIcons[i + 1];
            RenderIcon(tile.Button, _restingIcons[i + 1], position);
            tile.CenterX = left + position.Left + position.Size / 2;
            double indicatorWidth = tile.Indicator.ActualWidth > 0 ? tile.Indicator.ActualWidth : tile.Indicator.Width;
            ((TranslateTransform)tile.Indicator.RenderTransform).X = tile.CenterX - indicatorWidth / 2;
            if (tile.Button.IsMouseOver)
                hoveredIndex = i + 1;
        }

        if (hoveredIndex < 0 || _openMenu is not null || IsDockPopupOpen || _windowPreview is not null || double.IsPositiveInfinity(_pointer))
        {
            HideCaption(immediate: _openMenu is not null || IsDockPopupOpen || _windowPreview is not null);
            return;
        }

        var hovered = hoveredIndex == 0 ? _startButton : _tiles[hoveredIndex - 1].Button;
        string name = AutomationProperties.GetName(hovered);
        if (hoveredIndex > 0)
        {
            var tile = _tiles[hoveredIndex - 1];
            if (ReferenceEquals(tile.Group.App, RecycleBinEntry))
            {
                if (!_recycleBinStatus.IsEmpty)
                    name += $" · {_recycleBinStatus.Items} 个项目";
            }
            else
            {
                int count = tile.Group.Windows.Count;
                name += tile.State switch
                {
                    AppIndicatorState.Background => " · 后台运行",
                    AppIndicatorState.Minimized when count > 1 => $" · {count} 个已最小化窗口",
                    AppIndicatorState.Minimized => " · 已最小化",
                    _ when count > 1 => $" · {count} 个窗口",
                    _ => ""
                };
            }
        }
        bool wasHidden = Caption.Visibility != Visibility.Visible || _captionHiding;
        if (CaptionText.Text != name || wasHidden)
        {
            _captionHiding = false;
            CaptionText.Text = name;
            Caption.Visibility = Visibility.Visible;
            Caption.Measure(new Size(230, 26));
            if (wasHidden && SystemParameters.ClientAreaAnimation)
            {
                var duration = TimeSpan.FromMilliseconds(140);
                _captionRevealOffset.BeginAnimation(TranslateTransform.YProperty,
                    new DoubleAnimation(6, 0, duration) { EasingFunction = IndicatorEase });
                Caption.BeginAnimation(OpacityProperty,
                    new DoubleAnimation(0, 1, duration) { EasingFunction = IndicatorEase });
            }
            else
            {
                _captionRevealOffset.BeginAnimation(TranslateTransform.YProperty, null);
                _captionRevealOffset.Y = 0;
                Caption.BeginAnimation(OpacityProperty, null);
                Caption.Opacity = 1;
            }
        }
        var hoveredPosition = _hoveredIcons[hoveredIndex];
        double tooltipX = left + hoveredPosition.Left + (hoveredPosition.Size - Caption.DesiredSize.Width) / 2;
        _captionOffset.X = Math.Clamp(tooltipX, 0, Math.Max(0, Width - Caption.DesiredSize.Width));
        _captionOffset.Y = Math.Max(0, top + hoveredPosition.Top - 33);
    }

    private void HideCaption(bool immediate = false)
    {
        if (Caption.Visibility != Visibility.Visible)
            return;
        if (immediate || !SystemParameters.ClientAreaAnimation)
        {
            _captionHiding = false;
            Caption.BeginAnimation(OpacityProperty, null);
            _captionRevealOffset.BeginAnimation(TranslateTransform.YProperty, null);
            _captionRevealOffset.Y = 0;
            Caption.Opacity = 1;
            Caption.Visibility = Visibility.Collapsed;
            return;
        }
        if (_captionHiding)
            return;
        _captionHiding = true;
        var duration = TimeSpan.FromMilliseconds(100);
        var fade = new DoubleAnimation(Caption.Opacity, 0, duration) { EasingFunction = IndicatorEase };
        fade.Completed += (_, _) =>
        {
            if (!_captionHiding)
                return;
            _captionHiding = false;
            Caption.Visibility = Visibility.Collapsed;
            Caption.BeginAnimation(OpacityProperty, null);
            Caption.Opacity = 1;
            _captionRevealOffset.BeginAnimation(TranslateTransform.YProperty, null);
            _captionRevealOffset.Y = 0;
        };
        Caption.BeginAnimation(OpacityProperty, fade);
        _captionRevealOffset.BeginAnimation(TranslateTransform.YProperty,
            new DoubleAnimation(_captionRevealOffset.Y, 4, duration) { EasingFunction = IndicatorEase });
    }

    private static void RenderIcon(Button button, DockIconPlacement resting, DockIconPlacement position)
    {
        double scale = position.Size / resting.Size;
        if (button.Content is PuddingDockIcon icon)
            icon.SetMagnified(scale > 1.001);
        var transform = (MatrixTransform)button.RenderTransform;
        transform.Matrix = new Matrix(scale, 0, 0, scale,
            position.Left - resting.Left + resting.HitPadding - position.HitPadding,
            position.Top - resting.Top + resting.HitPadding - position.HitPadding);
    }

    private static void PlaceIcon(Button button, DockIconPlacement position, double left, double top)
    {
        button.Width = button.Height = position.Size + 2 * position.HitPadding;
        SetLeft(button, left + position.Left - position.HitPadding);
        Canvas.SetTop(button, top + position.Top - position.HitPadding);
        var face = (FrameworkElement)button.Content;
        if (face is TextBlock label)
            label.FontSize = position.Size * 0.62;
        else
            face.Width = face.Height = position.Size;
    }

    private static void SetLeft(UIElement item, double position) => Canvas.SetLeft(item, position);

    private static Image CreateImage(ImageSource source, double size) => new()
    {
        Source = source,
        Width = size,
        Height = size,
        Stretch = Stretch.Uniform,
        IsHitTestVisible = false
    };

    private sealed record Group(DockApp App, bool Pinned)
    {
        internal List<OpenWindow> Windows { get; } = [];
    }

    internal enum AppIndicatorState
    {
        Closed,
        Background,
        Minimized,
        Open,
        Active
    }

    private sealed class Tile(Group group, Button button, FrameworkElement face, Border indicator)
    {
        internal Group Group { get; set; } = group;
        internal Button Button { get; } = button;
        internal FrameworkElement Face { get; } = face;
        internal Border Indicator { get; } = indicator;
        internal AppIndicatorState State { get; set; }
        internal bool StateInitialized { get; set; }
        internal double CenterX { get; set; }
        internal bool RunningInBackground => State == AppIndicatorState.Background;
        internal double Scale = 1;
        internal double Velocity;
    }
}
