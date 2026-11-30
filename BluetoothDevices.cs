using Windows.Devices.Bluetooth;
using Windows.Devices.Bluetooth.GenericAttributeProfile;
using Windows.Devices.Enumeration;

namespace Pudding;

internal sealed record BluetoothEntry(DeviceInformation Device, bool LowEnergy, Guid Container, bool Connected)
{
    internal string Name => Device.Name;
    internal bool Paired => Device.Pairing.IsPaired;
}

internal sealed class BluetoothDevices : IDisposable
{
    private const string IsConnected = "System.Devices.Aep.IsConnected";
    private const string ContainerId = "System.Devices.Aep.ContainerId";
    private static readonly string[] Properties = [IsConnected, ContainerId, "System.Devices.Aep.CanPair"];
    private readonly Dictionary<string, GattSession> _sessions = new(StringComparer.Ordinal);
    private bool _disposed;

    internal static async Task<IReadOnlyList<BluetoothEntry>> ScanAsync(CancellationToken token)
    {
        var groups = await Task.WhenAll(FindAsync(BluetoothDevice.GetDeviceSelector(), false, token),
            FindAsync(BluetoothLEDevice.GetDeviceSelector(), true, token));
        return groups.SelectMany(group => group).Where(item => !string.IsNullOrWhiteSpace(item.Name) &&
                (item.Paired || item.Device.Pairing.CanPair))
            .GroupBy(item => item.Container == Guid.Empty ? item.Device.Id : item.Container.ToString())
            .Select(group => group.OrderByDescending(item => item.Connected).ThenByDescending(item => item.Paired)
                .ThenBy(item => item.LowEnergy).First())
            .OrderByDescending(item => item.Connected).ThenByDescending(item => item.Paired).ThenBy(item => item.Name).ToArray();
    }

    private static async Task<IEnumerable<BluetoothEntry>> FindAsync(string selector, bool lowEnergy, CancellationToken token)
    {
        var entries = new Dictionary<string, DeviceInformation>();
        var watcher = DeviceInformation.CreateWatcher(selector, Properties, DeviceInformationKind.AssociationEndpoint);
        var finished = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        watcher.Added += (_, entry) => { lock (entries) entries[entry.Id] = entry; };
        watcher.Updated += (_, update) =>
        {
            lock (entries)
                if (entries.TryGetValue(update.Id, out var entry))
                    entry.Update(update);
        };
        watcher.Removed += (_, update) => { lock (entries) entries.Remove(update.Id); };
        watcher.EnumerationCompleted += (_, _) => finished.TrySetResult();
        watcher.Stopped += (_, _) => finished.TrySetResult();
        watcher.Start();
        try
        {
            // Some Bluetooth scans take longer than the time available in this flyout.
            await Task.WhenAny(finished.Task, Task.Delay(TimeSpan.FromSeconds(10), token));
            token.ThrowIfCancellationRequested();
            lock (entries)
                return entries.Values.Select(entry => new BluetoothEntry(entry, lowEnergy,
                    entry.Properties.TryGetValue(ContainerId, out object? id) && id is Guid container ? container : Guid.Empty,
                    entry.Properties.TryGetValue(IsConnected, out var connected) && connected is true)).ToArray();
        }
        finally
        {
            if (watcher.Status is DeviceWatcherStatus.Started or DeviceWatcherStatus.EnumerationCompleted)
                watcher.Stop();
        }
    }

    internal async Task<string> ConnectAsync(BluetoothEntry entry)
    {
        if (!entry.Paired)
        {
            var pairing = await entry.Device.Pairing.PairAsync();
            if (pairing.Status is not (DevicePairingResultStatus.Paired or DevicePairingResultStatus.AlreadyPaired))
                return pairing.Status == DevicePairingResultStatus.PairingCanceled ? "已取消配对。" : "配对未完成，请确认设备仍在配对模式。";
        }

        if (entry.LowEnergy)
            return await ConnectLowEnergyAsync(entry);

        using var classic = await BluetoothDevice.FromIdAsync(entry.Device.Id);
        if (classic?.ConnectionStatus == BluetoothConnectionStatus.Connected)
            return "已连接。";
        var requested = await Task.Run(() => SystemAudio.RequestBluetoothReconnect(entry.Container));
        if (requested)
        {
            for (int attempt = 0; attempt < 20; attempt++)
            {
                if (classic?.ConnectionStatus == BluetoothConnectionStatus.Connected)
                    return "已连接。";
                await Task.Delay(500);
            }
            return "已请求连接，设备还未响应。";
        }
        return "设备已配对。请在设备端唤醒并发起连接。";
    }

    private async Task<string> ConnectLowEnergyAsync(BluetoothEntry entry)
    {
        using var device = await BluetoothLEDevice.FromIdAsync(entry.Device.Id);
        if (device is null)
            return "无法访问此设备。";
        if (device.ConnectionStatus == BluetoothConnectionStatus.Connected)
            return "已连接。";
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        GattSession? session = null;
        try
        {
            session = await GattSession.FromDeviceIdAsync(device.BluetoothDeviceId).AsTask(timeout.Token);
            if (session is null || !session.CanMaintainConnection)
                return "已配对，此设备需在设备端发起连接。";
            session.MaintainConnection = true;
            while (session.SessionStatus != GattSessionStatus.Active)
                await Task.Delay(250, timeout.Token);
            if (_disposed)
                return "已关闭连接面板。";
            if (_sessions.Remove(entry.Device.Id, out var previous))
                previous.Dispose();
            _sessions.Add(entry.Device.Id, session);
            session = null;
            return "已连接。";
        }
        catch (OperationCanceledException) when (timeout.IsCancellationRequested)
        {
            return "设备未响应连接请求。";
        }
        finally { session?.Dispose(); }
    }

    public void Dispose()
    {
        _disposed = true;
        foreach (var session in _sessions.Values)
            session.Dispose();
        _sessions.Clear();
    }
}
