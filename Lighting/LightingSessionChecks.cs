using System.IO;
using System.Text.Json;

namespace Pudding.Lighting;

internal static class LightingSessionChecks
{
    internal static async Task<IReadOnlyList<string>> RunAsync(string cachePath)
    {
        var checks = new List<string>();
        void Check(bool condition, string text)
        { if (!condition) throw new InvalidOperationException(text); checks.Add(text); }
        try
        {
            var fake = new DelayedLamp();
            using (var session = new LightingSession(fake, cachePath))
            {
                await session.EnsureConnectedAsync();
                await session.EnsureConnectedAsync();
                await session.EnsureConnectedAsync();
                Check(fake.ListCalls == 1 && fake.ReadCalls == 1, "Connected lighting surfaces reuse the same device list and snapshot");

                var first = session.SetAsync("brightness", 40);
                await fake.FirstWriteStarted.Task.WaitAsync(TimeSpan.FromSeconds(3));
                var second = session.SetAsync("brightness", 60);
                var third = session.SetAsync("brightness", 80);
                Check(!first.IsCompleted && session.Snapshot?.Number("brightness") == 80,
                    "New lighting input stays editable while an earlier cloud request is pending");
                var observed = new List<int?>();
                session.Changed += () => observed.Add(session.Snapshot?.Number("brightness"));
                fake.ReleaseFirstWrite.SetResult();
                await Task.WhenAll(first, second, third).WaitAsync(TimeSpan.FromSeconds(3));
                Check(fake.Writes.SequenceEqual([40, 80]) && observed.All(v => v == 80),
                    "Intermediate queued values are coalesced and an older reply cannot reset the latest selection");
                await session.SetAsync("brightness", 80);
                Check(fake.Writes.Count == 2, "Releasing a slider at its unchanged value does not send another command");

                fake.HoldNextRead = true;
                var refresh = session.EnsureConnectedAsync(true);
                await fake.RefreshStarted.Task.WaitAsync(TimeSpan.FromSeconds(3));
                await session.SetAsync("brightness", 90);
                fake.ReleaseRefresh.SetResult();
                await refresh.WaitAsync(TimeSpan.FromSeconds(3));
                Check(session.Snapshot?.Number("brightness") == 90, "A stale background refresh cannot overwrite newer lighting input");
            }
            var restoredClient = new DelayedLamp();
            using var restored = new LightingSession(restoredClient, cachePath);
            await restored.EnsureConnectedAsync();
            Check(restored.Snapshot?.Number("brightness") == 90 && restoredClient.ListCalls == 0 && restoredClient.ReadCalls == 0,
                "Reopening lighting restores confirmed cached state without blocking on another cloud read");
            var streamingClient = new DelayedLamp();
            streamingClient.ReleaseFirstWrite.SetResult();
            using var streaming = new LightingSession(streamingClient);
            await streaming.EnsureConnectedAsync();
            var gesture = new object();
            streaming.BeginInteraction(gesture);
            await streaming.SetAsync("brightness", 45).WaitAsync(TimeSpan.FromSeconds(3));
            await streaming.SetAsync("brightness", 55).WaitAsync(TimeSpan.FromSeconds(3));
            Check(streamingClient.Writes.SequenceEqual([45, 55]) && streamingClient.ReadCalls == 1,
                "Live changes reach the lamp during an active gesture without waiting for per-value state reads");
            await streaming.EndInteractionAsync(gesture).WaitAsync(TimeSpan.FromSeconds(3));
            Check(streamingClient.ReadCalls == 2 && streaming.Snapshot?.Number("brightness") == 55,
                "Stopping a live gesture confirms the final state with one background read");
            var programClient = new ProgramLamp();
            using var programs = new LightingSession(programClient);
            await programs.EnsureConnectedAsync();
            await programs.ApplyRecipeAsync(new LightRecipe { Name = "Static", Colors = ["#AABBCC"], Brightness = 50 }).WaitAsync(TimeSpan.FromSeconds(3));
            Check(programClient.BatchCount == 1 && programClient.LastBatch.Keys.Order().SequenceEqual(new[] { "brightness", "color" }) &&
                  programs.Snapshot?.Number("color") == 0xAABBCC && programs.Snapshot?.Number("brightness") == 50,
                "Static recipes send color and brightness in one batch and confirm the result");
            var breathing = new LightRecipe { Name = "Breathe", Effect = LightEffect.Breathe, Colors = ["#EEAA77"], MinimumBrightness = 10, Brightness = 90, PeriodSeconds = 6 };
            await programs.ApplyRecipeAsync(breathing);
            await programClient.WaitForBatchesAsync(4);
            Check(programs.ActiveRecipeName == "Breathe" && programClient.ReadCalls == 2,
                "Dynamic recipes stream frames without reading state between frames");
            await programs.SetAsync("brightness", 73).WaitAsync(TimeSpan.FromSeconds(3));
            int stoppedCount = programClient.BatchCount;
            int? lastColor = programs.Snapshot?.Number("color");
            await Task.Delay(220);
            Check(programs.ActiveRecipeName is null && programClient.BatchCount == stoppedCount && programs.Snapshot?.Number("brightness") == 73 && programs.Snapshot?.Number("color") == lastColor,
                "Manual adjustments stop a dynamic recipe and retain its last color");
            await programs.ApplyRecipeAsync(breathing);
            await programClient.WaitForBatchesAsync(stoppedCount + 1);
            await programs.SelectAsync("test-program").WaitAsync(TimeSpan.FromSeconds(3));
            Check(programs.ActiveRecipeName is null && programs.Snapshot?.Device.Id == "test-program",
                "Selecting a device stops the previous dynamic recipe before reconnecting");
            return checks;
        }
        finally { if (File.Exists(cachePath)) File.Delete(cachePath); }
    }

    private sealed class ProgramLamp : IMijiaClient
    {
        private readonly LightDevice _device = new("test-program", "Test", "test.light", "test-spec", true);
        private readonly SemaphoreSlim _changed = new(0);
        private readonly List<Dictionary<string, object>> _batches = [];
        private LightSnapshot _state;
        internal int ReadCalls;
        internal int BatchCount { get { lock (_batches) return _batches.Count; } }
        internal Dictionary<string, object> LastBatch { get { lock (_batches) return new(_batches[^1]); } }
        public bool HasAccount => true;
        public double MinimumSendInterval => 80;
        internal ProgramLamp()
        {
            _state = new(_device, new Dictionary<string, LightProperty>
            {
                ["on"] = new("on", 2, 1, true, true, 0, 1, 1, []),
                ["brightness"] = new("brightness", 2, 2, true, true, 1, 100, 1, []),
                ["color"] = new("color", 2, 4, true, true, 1, 16777215, 1, [])
            }, new Dictionary<string, JsonElement> { ["on"] = JsonSerializer.SerializeToElement(true), ["brightness"] = JsonSerializer.SerializeToElement(38), ["color"] = JsonSerializer.SerializeToElement(0xFFFFFF), ["current-color-mode"] = JsonSerializer.SerializeToElement(1) });
        }
        internal async Task WaitForBatchesAsync(int count)
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(4));
            while (BatchCount < count) await _changed.WaitAsync(timeout.Token);
        }
        public Task<IReadOnlyList<LightDevice>> DevicesAsync(CancellationToken token) => Task.FromResult<IReadOnlyList<LightDevice>>([_device]);
        public Task<LightSnapshot> ReadAsync(LightDevice device, CancellationToken token) { ReadCalls++; return Task.FromResult(_state); }
        public Task WriteAsync(LightSnapshot snapshot, string property, object value, CancellationToken token) => WriteBatchAsync(snapshot, new Dictionary<string, object> { [property] = value }, token);
        public async Task WriteBatchAsync(LightSnapshot snapshot, IReadOnlyDictionary<string, object> values, CancellationToken token)
        {
            await Task.Delay(35, token);
            var next = new Dictionary<string, JsonElement>(_state.Values);
            foreach (var (name, value) in values) next[name] = JsonSerializer.SerializeToElement(value);
            _state = _state with { Values = next };
            lock (_batches) _batches.Add(new(values));
            _changed.Release();
        }
        public async Task<LightSnapshot> SetAsync(LightSnapshot snapshot, string property, object value, CancellationToken token) { await WriteAsync(snapshot, property, value, token); return _state; }
        public Task<MijiaQr> BeginLoginAsync(CancellationToken token) => throw new NotSupportedException();
        public Task CompleteLoginAsync(MijiaQr qr, CancellationToken token) => throw new NotSupportedException();
        public void Dispose() { }
    }

    private sealed class DelayedLamp : IMijiaClient
    {
        private readonly LightDevice _device = new("test-lamp", "Test lamp", "test.light.v1", "test-spec", true);
        private LightSnapshot _state;
        internal int ListCalls, ReadCalls;
        internal readonly List<int> Writes = [];
        internal bool HoldNextRead;
        internal readonly TaskCompletionSource FirstWriteStarted = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal readonly TaskCompletionSource ReleaseFirstWrite = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal readonly TaskCompletionSource RefreshStarted = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal readonly TaskCompletionSource ReleaseRefresh = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public bool HasAccount => true;
        internal DelayedLamp()
        {
            _state = new(_device, new Dictionary<string, LightProperty>
            {
                ["brightness"] = new("brightness", 2, 2, true, true, 1, 100, 1, []),
                ["on"] = new("on", 2, 1, true, true, 0, 1, 1, [])
            }, new Dictionary<string, JsonElement> { ["brightness"] = JsonSerializer.SerializeToElement(38), ["on"] = JsonSerializer.SerializeToElement(true) });
        }
        public Task<IReadOnlyList<LightDevice>> DevicesAsync(CancellationToken token)
        { ListCalls++; return Task.FromResult<IReadOnlyList<LightDevice>>([_device]); }
        public async Task<LightSnapshot> ReadAsync(LightDevice device, CancellationToken token)
        {
            ReadCalls++;
            var captured = _state;
            if (HoldNextRead)
            {
                HoldNextRead = false;
                RefreshStarted.SetResult();
                await ReleaseRefresh.Task.WaitAsync(token);
            }
            return captured;
        }
        public async Task WriteAsync(LightSnapshot snapshot, string property, object value, CancellationToken token)
        {
            Writes.Add(Convert.ToInt32(value));
            if (Writes.Count == 1) { FirstWriteStarted.SetResult(); await ReleaseFirstWrite.Task.WaitAsync(token); }
            _state = _state with { Values = new Dictionary<string, JsonElement>(_state.Values) { [property] = JsonSerializer.SerializeToElement(value) } };
        }
        public async Task<LightSnapshot> SetAsync(LightSnapshot snapshot, string property, object value, CancellationToken token)
        { await WriteAsync(snapshot, property, value, token); return _state; }
        public Task<MijiaQr> BeginLoginAsync(CancellationToken token) => throw new NotSupportedException();
        public Task CompleteLoginAsync(MijiaQr qr, CancellationToken token) => throw new NotSupportedException();
        public void Dispose() { }
    }
}
