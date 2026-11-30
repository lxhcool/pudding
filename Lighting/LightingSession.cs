using System.IO;
using System.Text.Json;

namespace Pudding.Lighting;

internal interface IMijiaClient : IDisposable
{
    bool HasAccount { get; }
    Task<IReadOnlyList<LightDevice>> DevicesAsync(CancellationToken token);
    Task<LightSnapshot> ReadAsync(LightDevice device, CancellationToken token);
    Task WriteAsync(LightSnapshot snapshot, string property, object value, CancellationToken token);
    async Task WriteBatchAsync(LightSnapshot snapshot, IReadOnlyDictionary<string, object> values, CancellationToken token)
    { foreach (var (property, value) in values) await WriteAsync(snapshot, property, value, token); }
    Task PrepareAsync(CancellationToken token) => Task.CompletedTask;
    void Prime(LightSnapshot snapshot) { }
    string ConnectionDescription(string deviceId) => "米家云端";
    double MinimumSendInterval => 180;
    Task<LightSnapshot> SetAsync(LightSnapshot snapshot, string property, object value, CancellationToken token);
    Task<MijiaQr> BeginLoginAsync(CancellationToken token);
    Task CompleteLoginAsync(MijiaQr qr, CancellationToken token);
}

// One connection and confirmed snapshot for all Pudding lighting surfaces.
// Writes are serialized, but newer drafts remain editable while cloud replies arrive.
internal sealed partial class LightingSession : IDisposable
{
    private static readonly Lazy<LightingSession> Instance = new(() => new(new MijiaClient(), Path.Combine(LightingAccountStore.DirectoryPath, "state.json")));
    internal static LightingSession Shared => Instance.Value;
    internal static void DisposeShared() { if (Instance.IsValueCreated) Instance.Value.Dispose(); }
    private sealed record SavedState(IReadOnlyList<LightDevice> Devices, LightSnapshot Snapshot);
    private sealed record Pending(string Property, object Value, long Revision);
    private readonly object _sync = new();
    private readonly string? _cachePath;
    private readonly CancellationTokenSource _lifetime = new();
    private readonly Dictionary<string, Pending> _pending = new();
    private readonly Dictionary<string, Pending> _desired = new();
    private LightSnapshot? _confirmed, _accepted, _snapshot;
    private readonly HashSet<object> _interactions = [];
    private readonly Dictionary<string, object> _expected = new();
    private long _lastSent;
    private IReadOnlyList<LightDevice> _devices = [];
    private Task? _loading;
    private TaskCompletionSource? _completion;
    private string? _preferredDevice;
    private long _revision;
    private bool _reading, _writing, _polling, _disposed;
    internal IMijiaClient Client { get; }
    internal event Action? Changed;
    internal LightSnapshot? Snapshot { get { lock (_sync) return _snapshot; } }
    internal IReadOnlyList<LightDevice> Devices { get { lock (_sync) return _devices; } }
    internal bool IsReading { get { lock (_sync) return _reading; } }
    internal bool IsWriting { get { lock (_sync) return _writing; } }
    internal Exception? Error { get; private set; }

    internal LightingSession(IMijiaClient client, string? cachePath = null)
    {
        Client = client; _cachePath = cachePath;
        if (cachePath is null) return;
        try
        {
            if (File.Exists(cachePath) && JsonSerializer.Deserialize<SavedState>(File.ReadAllText(cachePath)) is { } saved)
            { _devices = saved.Devices; _snapshot = _accepted = _confirmed = saved.Snapshot; Client.Prime(saved.Snapshot); }
            string selection = Path.Combine(Path.GetDirectoryName(cachePath)!, "selected-device.txt");
            if (File.Exists(selection)) _preferredDevice = File.ReadAllText(selection).Trim();
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { }
    }

    internal Task EnsureConnectedAsync(bool force = false)
    {
        lock (_sync)
        {
            if (_disposed) return Task.CompletedTask;
            if (!force && (_snapshot is not null || Error is not null))
            {
                if (_snapshot is not null) _ = Client.PrepareAsync(_lifetime.Token);
                return Task.CompletedTask;
            }
            if (_writing) return _completion?.Task ?? Task.CompletedTask;
            if (_interactions.Count > 0) return Task.CompletedTask;
            if (_loading is { IsCompleted: false }) return _loading;
            return _loading = LoadAsync(force);
        }
    }
    private async Task LoadAsync(bool force)
    {
        long revision;
        lock (_sync) { _reading = true; revision = _revision; Error = null; }
        Changed?.Invoke();
        try
        {
            if (!Client.HasAccount) throw new MijiaLoginRequiredException();
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(_lifetime.Token);
            timeout.CancelAfter(TimeSpan.FromSeconds(45));
            var devices = _devices.Count == 0 || force ? await Client.DevicesAsync(timeout.Token) : _devices;
            var selected = devices.FirstOrDefault(d => d.Id == (_preferredDevice ?? _snapshot?.Device.Id)) ?? devices.FirstOrDefault();
            if (selected is null) throw new InvalidOperationException("此账号下未找到可控制的灯具。");
            var snapshot = await Client.ReadAsync(selected, timeout.Token);
            lock (_sync)
            {
                _devices = devices;
                if (_revision == revision) { _accepted = _confirmed = snapshot; _snapshot = VisibleSnapshot(); }
                Error = null;
            }
            SaveState();
        }
        catch (Exception error)
        {
            lock (_sync) { Error = error; if (error is MijiaLoginRequiredException) _snapshot = _accepted = _confirmed = null; }
        }
        finally { lock (_sync) _reading = false; Changed?.Invoke(); }
    }

    internal async Task PollStateAsync()
    {
        LightDevice device;
        long revision;
        lock (_sync)
        {
            if (_disposed || _reading || _writing || _polling || _interactions.Count > 0 ||
                ActiveRecipeName is not null || _snapshot is null || !Client.HasAccount)
                return;
            _polling = true;
            device = _snapshot.Device;
            revision = _revision;
        }
        try
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(_lifetime.Token);
            timeout.CancelAfter(TimeSpan.FromSeconds(8));
            var result = await Client.ReadAsync(device, timeout.Token);
            bool changed = false;
            lock (_sync)
            {
                if (_disposed || _revision != revision || _writing || _interactions.Count > 0 || ActiveRecipeName is not null)
                    return;
                if (!SameState(_confirmed, result))
                {
                    _confirmed = _accepted = result;
                    _snapshot = VisibleSnapshot();
                    Error = null;
                    changed = true;
                }
            }
            if (changed)
            {
                SaveState();
                Changed?.Invoke();
            }
        }
        catch (Exception)
        {
            // Silent background poll: keep last confirmed state on transient errors.
        }
        finally
        {
            lock (_sync) _polling = false;
        }
    }

    private static bool SameState(LightSnapshot? a, LightSnapshot b)
    {
        if (a is null || a.Device.Id != b.Device.Id) return false;
        return a.Power == b.Power &&
               a.Number("brightness") == b.Number("brightness") &&
               a.Number("color") == b.Number("color") &&
               a.Number("color-temperature") == b.Number("color-temperature") &&
               a.Number("mode") == b.Number("mode") &&
               a.Number("current-color-mode") == b.Number("current-color-mode");
    }

    internal Task SetAsync(string property, object value)
        => QueueAsync(new Dictionary<string, object> { [property] = value }, true);
    private Task QueueAsync(IReadOnlyDictionary<string, object> values, bool manual)
    {
        if (manual) StopProgram();
        TaskCompletionSource completion;
        bool start;
        lock (_sync)
        {
            if (_disposed || _snapshot is null) return Task.CompletedTask;
            bool changed = false;
            foreach (var (property, value) in values)
            {
                if (Matches(_snapshot, property, value)) continue;
                if (property is "color" or "color-temperature" or "mode")
                {
                    foreach (string other in new[] { "color", "color-temperature", "mode" }.Where(p => p != property))
                    { _pending.Remove(other); _desired.Remove(other); }
                }
                var request = new Pending(property, value, ++_revision);
                _pending[property] = _desired[property] = request; changed = true;
            }
            if (!changed) return _completion?.Task ?? Task.CompletedTask;
            _snapshot = VisibleSnapshot();
            Error = null;
            start = !_writing;
            if (start) { _writing = true; _completion = new(TaskCreationOptions.RunContinuationsAsynchronously); }
            completion = _completion!;
        }
        Changed?.Invoke();
        if (start) _ = PumpAsync(completion);
        return completion.Task;
    }
    private async Task PumpAsync(TaskCompletionSource completion)
    {
        Exception? failure = null;
        while (true)
        {
            Pending? request;
            Pending[] inFlight = [];
            LightSnapshot? baseline;
            long revision;
            lock (_sync)
            {
                if (_disposed || (_pending.Count == 0 && (_interactions.Count > 0 || _expected.Count == 0)))
                {
                    _writing = false;
                    completion.TrySetResult();
                    break;
                }
                request = _pending.Values.MinBy(p => p.Revision);
                baseline = _accepted ?? _confirmed;
                revision = _revision;
            }
            try
            {
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(_lifetime.Token);
                timeout.CancelAfter(TimeSpan.FromSeconds(35));
                if (request is not null)
                {
                    double elapsed = System.Diagnostics.Stopwatch.GetElapsedTime(_lastSent).TotalMilliseconds;
                    double interval = Client.MinimumSendInterval;
                    if (_lastSent != 0 && elapsed < interval) await Task.Delay(TimeSpan.FromMilliseconds(interval - elapsed), timeout.Token);
                    // Pick the latest queued value after waiting for the send slot.
                    Pending[] batch;
                    lock (_sync)
                    {
                        batch = _pending.Values.OrderBy(p => p.Revision).ToArray();
                        if (batch.Length == 0) continue;
                        inFlight = batch;
                        foreach (var item in batch) _pending.Remove(item.Property);
                        request = batch[0];
                        baseline = _accepted ?? _confirmed;
                    }
                    _lastSent = System.Diagnostics.Stopwatch.GetTimestamp();
                    await Client.WriteBatchAsync(baseline!, batch.ToDictionary(p => p.Property, p => p.Value), timeout.Token);
                    lock (_sync)
                    {
                        foreach (var item in batch)
                        {
                            _accepted = Apply(_accepted ?? _confirmed!, item.Property, item.Value);
                            Expect(item.Property, item.Value);
                            if (_desired.TryGetValue(item.Property, out var newest) && newest.Revision == item.Revision)
                                _desired.Remove(item.Property);
                        }
                        _snapshot = VisibleSnapshot(); Error = null;
                    }
                    Changed?.Invoke();
                    continue;
                }

                // Confirm after a quiet interval, never between drag samples.
                await Task.Delay(400, timeout.Token);
                lock (_sync)
                    if (_pending.Count > 0 || _interactions.Count > 0 || revision != _revision) continue;
                LightSnapshot? result = null;
                bool interrupted = false, matches = false;
                for (int attempt = 0; attempt < 6; attempt++)
                {
                    result = await Client.ReadAsync(baseline!.Device, timeout.Token);
                    lock (_sync)
                    {
                        interrupted = _pending.Count > 0 || _interactions.Count > 0 || revision != _revision;
                        matches = _expected.All(p => Matches(result, p.Key, p.Value));
                    }
                    if (interrupted || matches) break;
                    await Task.Delay(450, timeout.Token);
                }
                if (interrupted) continue;
                lock (_sync)
                {
                    _confirmed = _accepted = result!;
                    _expected.Clear();
                    _snapshot = VisibleSnapshot();
                    Error = matches ? null : new InvalidOperationException("设备状态尚未同步，可手动刷新确认。");
                }
                SaveState();
                Changed?.Invoke();
                continue;
            }
            catch (Exception error) { failure = error; }
            lock (_sync)
            {
                foreach (var item in inFlight)
                    if (_desired.TryGetValue(item.Property, out var newest) && newest.Revision == item.Revision) _desired.Remove(item.Property);
                if (request is null) _expected.Clear();
                _snapshot = VisibleSnapshot();
                Error = failure;
                if (failure is MijiaLoginRequiredException)
                { _pending.Clear(); _desired.Clear(); _expected.Clear(); _snapshot = _accepted = _confirmed = null; }
            }
            Changed?.Invoke();
        }
        Changed?.Invoke();
    }
    private void Expect(string property, object value)
    {
        if (property is "color" or "color-temperature")
        { _expected.Remove(property == "color" ? "color-temperature" : "color"); _expected.Remove("mode"); }
        if (property == "mode")
        { _expected.Remove("color"); _expected.Remove("color-temperature"); _expected.Remove("brightness"); }
        _expected[property] = value;
    }
    internal void BeginInteraction(object owner) { lock (_sync) _interactions.Add(owner); }
    internal Task EndInteractionAsync(object owner)
    {
        TaskCompletionSource? completion = null;
        lock (_sync)
        {
            _interactions.Remove(owner);
            if (!_disposed && !_writing && _interactions.Count == 0 && (_pending.Count > 0 || _expected.Count > 0))
            { _writing = true; completion = _completion = new(TaskCreationOptions.RunContinuationsAsynchronously); }
            else if (_writing) return _completion!.Task;
        }
        if (completion is not null) { _ = PumpAsync(completion); return completion.Task; }
        return Task.CompletedTask;
    }
    private static LightSnapshot Apply(LightSnapshot source, string property, object value)
    {
        var values = new Dictionary<string, JsonElement>(source.Values) { [property] = JsonSerializer.SerializeToElement(value) };
        if (property is "color" or "color-temperature")
        {
            values["current-color-mode"] = JsonSerializer.SerializeToElement(property == "color" ? 1 : 2);
            if (values.ContainsKey("mode")) values["mode"] = JsonSerializer.SerializeToElement(0);
        }
        return source with { Values = values };
    }
    private LightSnapshot? VisibleSnapshot()
    {
        var visible = _accepted ?? _confirmed;
        if (visible is null) return null;
        foreach (var draft in _desired.Values.OrderBy(p => p.Revision))
            visible = Apply(visible, draft.Property, draft.Value);
        return visible;
    }
    private static bool Matches(LightSnapshot snapshot, string property, object value)
    {
        bool matches = property == "on" ? snapshot.Power == (bool)value : snapshot.Number(property) == Convert.ToInt32(value);
        if (property is "color" or "color-temperature" && snapshot.Number("current-color-mode") is int mode)
            matches &= mode == (property == "color" ? 1 : 2) && (snapshot.Number("mode") ?? 0) == 0;
        return matches;
    }
    internal async Task SelectAsync(string id)
    {
        StopProgram();
        Task? pending;
        lock (_sync) pending = _completion?.Task;
        if (pending is not null) await pending;
        lock (_sync) { _preferredDevice = id; _snapshot = _accepted = _confirmed = null; ++_revision; }
        if (_cachePath is not null)
        {
            try { File.WriteAllText(Path.Combine(Path.GetDirectoryName(_cachePath)!, "selected-device.txt"), id); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
        }
        await EnsureConnectedAsync(true);
    }
    private void SaveState()
    {
        if (_cachePath is null) return;
        try
        {
            lock (_sync)
            {
                if (_confirmed is null) return;
                Directory.CreateDirectory(Path.GetDirectoryName(_cachePath)!);
                File.WriteAllText(_cachePath, JsonSerializer.Serialize(new SavedState(_devices, _confirmed)));
            }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
    }
    public void Dispose()
    {
        StopProgram();
        lock (_sync) { _disposed = true; _pending.Clear(); _desired.Clear(); _expected.Clear(); _interactions.Clear(); }
        _lifetime.Cancel(); Client.Dispose();
    }
}
