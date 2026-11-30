using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Pudding;

internal partial class DockPage : UserControl
{
    private readonly PuddingRuntime _runtime;
    private DockWindow? _presentedDock;
    private string? _startupError;

    internal DockPage(PuddingRuntime runtime)
    {
        _runtime = runtime;
        InitializeComponent();
        TaskbarHint.Text = $"启用 Dock 时隐藏系统原生任务栏，按 {WindowsTaskbar.RecoveryShortcut} 可随时恢复";
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        _runtime.Changed += Refresh;
        Refresh();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _runtime.Changed -= Refresh;
        SettingsHost.Content = null;
        _presentedDock?.ReleaseSettingsView();
        _presentedDock = null;
    }

    private void Refresh()
    {
        bool enabled = _runtime.DockEnabled;
        DockSwitch.IsChecked = enabled;
        PowerLabel.Text = enabled ? "Dock 已启用" : "Dock 已关闭";
        PowerDot.Fill = enabled
            ? (Brush)FindResource("ShellSuccess")
            : new SolidColorBrush(Color.FromRgb(0x52, 0x52, 0x5E));

        TaskbarSwitch.IsChecked = _runtime.TaskbarHidden;
        TaskbarSwitch.IsEnabled = enabled;
        StartupSwitch.IsChecked = PuddingStartup.Enabled;
        NotificationBellSwitch.IsChecked = _runtime.ShowNotificationBell;

        DockStatus.Text = _startupError ?? _runtime.SaveError;
        DockStatus.Visibility = string.IsNullOrEmpty(DockStatus.Text) ? Visibility.Collapsed : Visibility.Visible;

        if (!ReferenceEquals(_presentedDock, _runtime.Dock))
        {
            SettingsHost.Content = null;
            _presentedDock?.ReleaseSettingsView();
            _presentedDock = _runtime.Dock;
            SettingsHost.Content = _presentedDock?.SettingsView;
        }

        UpdateSectionVisibility();
    }

    private void OnSectionChanged(object sender, RoutedEventArgs e)
    {
        if (GeneralSection is null)
            return;
        UpdateSectionVisibility();
    }

    private void UpdateSectionVisibility()
    {
        if (GeneralSection is null)
            return;

        bool isGeneral = GeneralTab.IsChecked == true;
        GeneralSection.Visibility = isGeneral ? Visibility.Visible : Visibility.Collapsed;

        if (isGeneral)
        {
            SettingsHost.Visibility = Visibility.Collapsed;
            DisabledPanel.Visibility = Visibility.Collapsed;
            return;
        }

        if (_runtime.DockEnabled && _presentedDock is { } dock)
        {
            dock.SettingsView.SetSection(PinsTab.IsChecked == true
                ? DockSettingsSection.Pins
                : DockSettingsSection.Appearance);
            SettingsHost.Visibility = Visibility.Visible;
            DisabledPanel.Visibility = Visibility.Collapsed;
        }
        else
        {
            SettingsHost.Visibility = Visibility.Collapsed;
            DisabledPanel.Visibility = Visibility.Visible;
        }
    }

    private void OnPowerChanged(object sender, RoutedEventArgs e) => _runtime.SetDockEnabled(DockSwitch.IsChecked == true);
    private void OnEnableFromEmpty(object sender, RoutedEventArgs e) => _runtime.SetDockEnabled(true);

    private void OnTaskbarChanged(object sender, RoutedEventArgs e)
    {
        _startupError = null;
        _runtime.SetTaskbarHidden(TaskbarSwitch.IsChecked == true);
        Refresh();
    }

    private void OnStartupChanged(object sender, RoutedEventArgs e)
    {
        _startupError = PuddingStartup.SetEnabled(StartupSwitch.IsChecked == true)
            ? null : "未能更新登录启动选项。";
        Refresh();
    }

    private void OnNotificationBellChanged(object sender, RoutedEventArgs e)
    {
        _startupError = null;
        _runtime.SetNotificationBellVisible(NotificationBellSwitch.IsChecked == true);
    }

    internal void Flush() => _presentedDock?.SettingsView.Flush();
}
