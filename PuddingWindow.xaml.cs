using System.ComponentModel;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;

namespace Pudding;

internal partial class PuddingWindow : Window
{
    private readonly PuddingRuntime _runtime;
    private bool _ready;
    internal PuddingFeature CurrentFeature { get; private set; }

    internal PuddingWindow(PuddingRuntime runtime, PuddingFeature feature)
    {
        _runtime = runtime;
        InitializeComponent();
        Icon = BrandIcon.Source = PuddingIconArtwork.Source;
        var workArea = SystemParameters.WorkArea;
        MinWidth = Math.Min(MinWidth, workArea.Width);
        MinHeight = Math.Min(MinHeight, workArea.Height);
        Width = Math.Min(Width, workArea.Width);
        Height = Math.Min(Height, workArea.Height);
        VersionLabel.Text = "v" + Assembly.GetExecutingAssembly().GetName().Version?.ToString(3);
        HomeTaskbarHint.Text = $"恢复快捷键 {WindowsTaskbar.RecoveryShortcut}";
        _runtime.Changed += RefreshStatus;
        PuddingTheme.Changed += RefreshStatus;
        SourceInitialized += (_, _) =>
        {
            int preference = 2;
            DwmSetWindowAttribute(new WindowInteropHelper(this).Handle, 33, ref preference, sizeof(int));
        };
        _ready = true;
        Navigate(feature);
        RefreshStatus();
    }

    internal void Navigate(PuddingFeature feature)
    {
        if (!_ready) return;
        if (CurrentFeature == feature && FeatureHost.Content is not null) return;
        CurrentFeature = feature;
        (FeatureHost.Content as IDisposable)?.Dispose();
        HomeNav.IsChecked = feature == PuddingFeature.Home;
        DockNav.IsChecked = feature == PuddingFeature.Dock;
        LightingNav.IsChecked = feature == PuddingFeature.Lighting;
        HeaderContext.Text = feature switch
        {
            PuddingFeature.Dock => "设置 / Dock",
            PuddingFeature.Lighting => "设置 / 灯光",
            _ => "概览"
        };
        FeatureHost.Content = feature switch
        {
            PuddingFeature.Dock => new DockPage(_runtime),
            PuddingFeature.Lighting => new Lighting.LightingPage(),
            _ => null
        };
        HomePage.Visibility = feature == PuddingFeature.Home ? Visibility.Visible : Visibility.Collapsed;
        FeatureHost.Visibility = feature == PuddingFeature.Home ? Visibility.Collapsed : Visibility.Visible;
        if (feature == PuddingFeature.Home)
            RefreshStatus();
    }

    private void OnNavigate(object sender, RoutedEventArgs e)
    {
        if (_ready && sender is RadioButton { Tag: string name } && Enum.TryParse<PuddingFeature>(name, out var feature) && CurrentFeature != feature)
            Navigate(feature);
    }

    private void OnOpenFeature(object sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: string name } && Enum.TryParse<PuddingFeature>(name, out var feature))
            Navigate(feature);
    }

    private void OnHomeDockToggle(object sender, RoutedEventArgs e)
    {
        _runtime.SetDockEnabled(HomeDockSwitch.IsChecked == true);
    }

    private void OnThemeChanged(object sender, RoutedEventArgs e)
    {
        if (!_ready || sender is not RadioButton { Tag: string tag } ||
            !Enum.TryParse<PuddingThemeMode>(tag, out var mode) || _runtime.Theme == mode)
            return;
        _runtime.SetTheme(mode);
    }

    private void RefreshStatus()
    {
        bool enabled = _runtime.DockEnabled;
        HomeDockSwitch.IsChecked = enabled;
        HomeDockStatus.Text = enabled ? "运行中" : "已关闭";
        var activeBrush = (Brush)FindResource("ShellSuccess");
        var activeSoft = (Brush)FindResource("ShellSuccessSoft");
        var mutedBrush = (Brush)FindResource("ShellMuted");
        var offSoft = (Brush)FindResource("ShellElevated");

        HomeDockStatus.Foreground = enabled ? activeBrush : mutedBrush;
        HomeDockStatusDot.Fill = enabled ? activeBrush : mutedBrush;
        HomeDockStatusPill.Background = enabled ? activeSoft : offSoft;
        NavDockDot.Fill = enabled ? activeBrush : mutedBrush;

        HomeTaskbarState.Text = _runtime.TaskbarHidden ? "已隐藏" : "正常显示";
        HomeStartupState.Text = PuddingStartup.Enabled ? "已开启" : "未开启";
        HomeBellState.Text = _runtime.ShowNotificationBell ? "已显示" : "已隐藏";

        ThemeSystemTab.IsChecked = _runtime.Theme == PuddingThemeMode.System;
        ThemeDarkTab.IsChecked = _runtime.Theme == PuddingThemeMode.Dark;
        ThemeLightTab.IsChecked = _runtime.Theme == PuddingThemeMode.Light;
        ThemeStateHint.Text = _runtime.Theme switch
        {
            PuddingThemeMode.Dark => "固定使用深色黑夜主题",
            PuddingThemeMode.Light => "固定使用明亮白天主题",
            _ => PuddingTheme.IsLight ? "跟随系统（当前：白天）" : "跟随系统（当前：黑夜）"
        };
    }

    internal void Flush()
    {
        if (FeatureHost.Content is DockPage dock) dock.Flush();
    }

    private void OnClosing(object? sender, CancelEventArgs e)
    {
        if (!((App)Application.Current).IsExiting) Flush();
    }

    private void OnClosed(object? sender, EventArgs e)
    {
        _runtime.Changed -= RefreshStatus;
        PuddingTheme.Changed -= RefreshStatus;
        (FeatureHost.Content as IDisposable)?.Dispose();
        FeatureHost.Content = null;
        _runtime.Dock?.ReleaseSettingsView();
    }

    private void OnMinimize(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;
    private void OnMaximize(object sender, RoutedEventArgs e) => WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
    private void OnCloseInterface(object sender, RoutedEventArgs e) => Close();
    private void OnExit(object sender, RoutedEventArgs e) => ((App)Application.Current).RequestExit();

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(nint window, int attribute, ref int value, int size);
}
