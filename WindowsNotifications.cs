using System.Globalization;
using System.Runtime.InteropServices;
using Windows.UI.Notifications;
using Windows.UI.Notifications.Management;

namespace Pudding;

internal sealed record DockNotification(uint Id, DateTimeOffset Created, string Application, string Title, string Body)
{
    internal (uint Id, DateTimeOffset Created) Key => (Id, Created);

    public string DisplayTime
    {
        get
        {
            DateTime time = Created.LocalDateTime;
            return time.ToString(time.Date == DateTime.Today ? "HH:mm" : "M'月'd'日' HH:mm", CultureInfo.InvariantCulture);
        }
    }

    public bool HasMessage => Body.Length != 0;
}

internal sealed record NotificationSnapshot(UserNotificationListenerAccessStatus? Access, DockNotification[]? Entries);

internal sealed class WindowsNotifications
{
    private UserNotificationListener? _listener;

    private UserNotificationListener Listener => _listener ??= UserNotificationListener.Current;

    internal async Task<NotificationSnapshot> ReadAsync()
    {
        try
        {
            var access = Listener.GetAccessStatus();
            if (access != UserNotificationListenerAccessStatus.Allowed)
                return new NotificationSnapshot(access, null);

            var entries = await Listener.GetNotificationsAsync(NotificationKinds.Toast).AsTask().ConfigureAwait(false);
            return new NotificationSnapshot(access, entries.Select(ReadEntry).OfType<DockNotification>()
                .OrderByDescending(entry => entry.Created).ThenByDescending(entry => entry.Id).ToArray());
        }
        catch (Exception error) when (IsUnavailable(error)) { return new NotificationSnapshot(null, null); }
    }

    internal async Task RequestAccessAsync()
    {
        try { await Listener.RequestAccessAsync(); }
        catch (Exception error) when (IsUnavailable(error)) { }
    }

    internal bool Dismiss(DockNotification entry)
    {
        try
        {
            if (Listener.GetAccessStatus() != UserNotificationListenerAccessStatus.Allowed)
                return false;

            if (Listener.GetNotification(entry.Id) is { } current && current.CreationTime == entry.Created)
                Listener.RemoveNotification(entry.Id);
            return true;
        }
        catch (Exception error) when (IsUnavailable(error)) { return false; }
    }

    private static DockNotification? ReadEntry(UserNotification entry)
    {
        try
        {
            var visual = entry.Notification.Visual;
            var binding = visual.GetBinding(KnownNotificationBindings.ToastGeneric) ?? visual.Bindings.FirstOrDefault();
            var text = binding?.GetTextElements().Select(element => element.Text?.Trim())
                .OfType<string>().Where(line => line.Length > 0).ToArray() ?? [];

            string app = "应用通知";
            try
            {
                if (entry.AppInfo?.DisplayInfo?.DisplayName?.Trim() is { Length: > 0 } name)
                    app = name;
            }
            catch (Exception error) when (IsUnavailable(error)) { }

            return new DockNotification(entry.Id, entry.CreationTime, app,
                text.FirstOrDefault() ?? "通知", string.Join(Environment.NewLine, text.Skip(1)));
        }
        catch (Exception error) when (IsUnavailable(error)) { return null; }
    }

    private static bool IsUnavailable(Exception error) => error is COMException or UnauthorizedAccessException
        or InvalidOperationException or ArgumentException or NotImplementedException or NotSupportedException;
}
