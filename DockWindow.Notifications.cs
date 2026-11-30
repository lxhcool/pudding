using System.Windows;
using System.Runtime.InteropServices;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Windows.UI.Notifications.Management;

namespace Pudding;

public partial class DockWindow
{
    private readonly WindowsNotifications _notificationSource = new();
    // The Windows change event is unreliable in standalone desktop processes. Query at a low rate and on opening.
    private readonly DispatcherTimer _notificationTimer = new(DispatcherPriority.Background) { Interval = TimeSpan.FromSeconds(3) };
    private readonly HashSet<(uint, DateTimeOffset)> _newNotifications = [];
    private DockNotification[] _notifications = [];
    private UserNotificationListenerAccessStatus? _notificationAccess;
    private Task? _notificationRefresh;
    private bool _notificationRefreshQueued;
    private bool _hasNotificationSnapshot;
    private MenuBackdrop? _notificationBackdrop;

    private bool NeedsNotifications => IsLoaded && !_closing &&
        (NotificationButton.Visibility == Visibility.Visible || NotificationsPopup.IsOpen);

    private void InitializeNotifications()
    {
        _notificationTimer.Tick += (_, _) => _ = RefreshNotificationsAsync();
        NotificationsPopup.CustomPopupPlacementCallback = (popup, _, _) =>
            PlaceDockPopup(popup, Backdrop, StatusPopupLeft, DockPopupGap);
    }

    internal void SetNotificationBellVisible(bool visible)
    {
        NotificationButton.Visibility = visible ? Visibility.Visible : Visibility.Collapsed;
        if (!visible)
        {
            _newNotifications.Clear();
            DisplayNotificationDot();
        }
        UpdateNotificationMonitoring();
        if (IsLoaded)
            QueuePlacement();
    }

    private void UpdateNotificationMonitoring()
    {
        if (!NeedsNotifications)
        {
            _notificationTimer.Stop();
            _hasNotificationSnapshot = false;
            _notifications = [];
            _newNotifications.Clear();
            NotificationsList.ItemsSource = null;
            EnableNotificationsButton.Visibility = Visibility.Collapsed;
            ShowNotificationStatus("正在读取通知…");
            return;
        }

        if (!_notificationTimer.IsEnabled)
        {
            _notificationTimer.Start();
            _ = RefreshNotificationsAsync();
        }
    }

    private Task RefreshNotificationsAsync()
    {
        if (!NeedsNotifications)
            return Task.CompletedTask;
        if (_notificationRefresh is { IsCompleted: false } active)
        {
            _notificationRefreshQueued = true;
            return active;
        }
        return _notificationRefresh = RefreshNotificationLoopAsync();
    }

    private async Task RefreshNotificationLoopAsync()
    {
        do
        {
            _notificationRefreshQueued = false;
            var snapshot = await _notificationSource.ReadAsync();
            if (NeedsNotifications)
                DisplayNotifications(snapshot);
        }
        while (_notificationRefreshQueued && NeedsNotifications);
    }

    internal void DisplayNotifications(NotificationSnapshot snapshot)
    {
        _notificationAccess = snapshot.Access;
        var entries = snapshot.Entries ?? [];
        if (snapshot.Entries is null || NotificationsPopup.IsOpen)
            _newNotifications.Clear();
        else if (_hasNotificationSnapshot)
        {
            var previous = _notifications.Select(entry => entry.Key).ToHashSet();
            _newNotifications.IntersectWith(entries.Select(entry => entry.Key));
            foreach (var entry in entries)
                if (!previous.Contains(entry.Key))
                    _newNotifications.Add(entry.Key);
        }
        _hasNotificationSnapshot = snapshot.Entries is not null;
        DisplayNotificationDot();

        if (!_notifications.SequenceEqual(entries))
        {
            _notifications = entries;
            NotificationsList.ItemsSource = entries;
        }

        string? status = snapshot.Access switch
        {
            UserNotificationListenerAccessStatus.Unspecified => "允许 Pudding 读取 Windows 通知后，可在这里查看。",
            UserNotificationListenerAccessStatus.Denied => "Windows 尚未允许 Pudding 读取通知。",
            UserNotificationListenerAccessStatus.Allowed when entries.Length == 0 => "暂无通知",
            UserNotificationListenerAccessStatus.Allowed => null,
            _ => "暂时无法读取 Windows 通知。"
        };
        ShowNotificationStatus(status);
        bool canEnable = snapshot.Access is UserNotificationListenerAccessStatus.Unspecified or UserNotificationListenerAccessStatus.Denied;
        EnableNotificationsButton.Visibility = canEnable ? Visibility.Visible : Visibility.Collapsed;
        EnableNotificationsButton.Content = snapshot.Access == UserNotificationListenerAccessStatus.Denied ? "权限设置" : "允许访问";
    }

    private void DisplayNotificationDot()
    {
        bool hasNew = _newNotifications.Count > 0;
        NotificationDot.Visibility = hasNew ? Visibility.Visible : Visibility.Collapsed;
        AutomationProperties.SetName(NotificationButton, hasNew ? "有新通知" : "通知");
    }

    private void ToggleNotifications(object sender, RoutedEventArgs e)
    {
        if (NotificationsPopup.IsOpen && _notificationBackdrop?.IsClosing != true)
        {
            CloseNotifications();
            return;
        }
        OpenNotificationsPanel();
    }

    private void CloseNotifications(bool immediate = false)
    {
        if (!NotificationsPopup.IsOpen)
            return;
        if (immediate || _closing || _notificationBackdrop is null)
        {
            NotificationsPopup.IsOpen = false;
            return;
        }
        _notificationBackdrop.BeginClose(() => NotificationsPopup.IsOpen = false);
    }

    private void OpenNotificationsPanel()
    {
        CloseQuickControls();
        CloseCalendar();
        CloseOpenMenu();
        var dpi = VisualTreeHelper.GetDpi(Backdrop);
        var work = NativeWindows.WorkArea();
        NotificationsSurface.Width = Math.Min(328, Math.Max(1, work.Width / dpi.DpiScaleX - 16));
        if (PresentationSource.FromVisual(Backdrop) is not null)
            NotificationsScroll.MaxHeight = Math.Clamp((Backdrop.PointToScreen(new Point()).Y - work.Top) / dpi.DpiScaleY - 66, 0, 390);
        if (NotificationsPopup.IsOpen)
        {
            NotificationsOpened(this, EventArgs.Empty);
            return;
        }
        NotificationsPopup.IsOpen = true;
    }

    private void NotificationsOpened(object? sender, EventArgs e)
    {
        _newNotifications.Clear();
        DisplayNotificationDot();
        NotificationButton.SetResourceReference(Control.BackgroundProperty, "DockControlSelection");
        NotificationsSurface.Background = _statusPopupBrush;
        _notificationBackdrop ??= new MenuBackdrop(_statusPopupBrush);
        _notificationBackdrop.Open(NotificationsSurface);
        HideCaption(immediate: true);
        UpdateNotificationMonitoring();
        _ = RefreshNotificationsAsync();
        Dispatcher.InvokeAsync(() => { if (NotificationsPopup.IsOpen) Keyboard.Focus(SystemNotificationsLink); }, DispatcherPriority.Input);
    }

    private void NotificationsClosed(object? sender, EventArgs e)
    {
        _notificationBackdrop?.Close();
        NotificationButton.ClearValue(Control.BackgroundProperty);
        UpdateNotificationMonitoring();
    }

    private void DismissNotifications(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Escape)
            return;
        CloseNotifications();
        (NotificationButton.IsVisible ? NotificationButton : SystemClock).Focus();
        e.Handled = true;
    }

    private void OpenSystemNotifications(object sender, RoutedEventArgs e)
    {
        CloseNotifications(immediate: true);
        NativeWindows.SendWindowsShortcut('N');
    }

    private async void EnableNotifications(object sender, RoutedEventArgs e)
    {
        if (_notificationAccess == UserNotificationListenerAccessStatus.Denied)
        {
            try
            {
                if (await Windows.System.Launcher.LaunchUriAsync(new Uri("ms-settings:privacy-notifications")))
                    return;
            }
            catch (Exception error) when (error is COMException or UnauthorizedAccessException or InvalidOperationException) { }
            ShowNotificationStatus("请在 Windows 隐私设置中允许访问通知。");
            return;
        }

        EnableNotificationsButton.IsEnabled = false;
        try
        {
            await _notificationSource.RequestAccessAsync();
            await RefreshNotificationsAsync();
        }
        finally { EnableNotificationsButton.IsEnabled = true; }
    }

    private async void DismissNotificationEntry(object sender, RoutedEventArgs e)
    {
        if (sender is not Button { DataContext: DockNotification entry } button)
            return;
        button.IsEnabled = false;
        try
        {
            bool requested = _notificationSource.Dismiss(entry);
            await RefreshNotificationsAsync();
            if (!requested || _notifications.Any(item => item.Key == entry.Key))
                ShowNotificationStatus("这条通知暂时无法清除。");
        }
        finally { button.IsEnabled = true; }
    }

    private void ShowNotificationStatus(string? status)
    {
        NotificationsStatus.Text = status;
        NotificationsStatus.Visibility = status is null ? Visibility.Collapsed : Visibility.Visible;
    }
}
