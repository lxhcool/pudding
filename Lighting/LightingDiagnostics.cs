using System.IO;
using System.Text.Json;

namespace Pudding.Lighting;

internal static class LightingDiagnostics
{
    // Read-only integration check. Deliberately excludes credentials and device IDs.
    internal static async Task<int> RunAsync(string output, bool verifyColor = false)
    {
        try
        {
            using var client = new MijiaClient();
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(55));
            var devices = await client.DevicesAsync(timeout.Token);
            var lamps = new List<object>();
            var writes = new List<object>();
            foreach (var device in devices)
            {
                var snapshot = await client.ReadAsync(device, timeout.Token);
                lamps.Add(new { device.Name, device.Model, Properties = snapshot.Properties.Keys, snapshot.Values });
                if (verifyColor && devices.Count == 1 && snapshot.Power == true && snapshot.CanWrite("color"))
                {
                    int original = snapshot.Number("color")!.Value;
                    int target = original == 0xA8BFFF ? 0xBAA8FF : 0xA8BFFF;
                    bool restored = false, verified = false;
                    try
                    {
                        var changed = await client.SetAsync(snapshot, "color", target, timeout.Token);
                        verified = changed.Number("color") == target && changed.Number("current-color-mode") == 1;
                    }
                    finally
                    {
                        using var restoreTimeout = new CancellationTokenSource(TimeSpan.FromSeconds(40));
                        var latest = await client.ReadAsync(device, restoreTimeout.Token);
                        if (latest.Number("color") == target || latest.Number("color") == original)
                        {
                            latest = await client.SetAsync(latest, "color", original, restoreTimeout.Token);
                            if (snapshot.Number("current-color-mode") == 2 && snapshot.Number("color-temperature") is int temperature)
                                latest = await client.SetAsync(latest, "color-temperature", temperature, restoreTimeout.Token);
                            if (snapshot.Number("mode") is int mode && mode > 0)
                                latest = await client.SetAsync(latest, "mode", mode, restoreTimeout.Token);
                            restored = latest.Number("color") == original && latest.Number("current-color-mode") == snapshot.Number("current-color-mode") && latest.Number("mode") == snapshot.Number("mode");
                        }
                        writes.Add(new { ColorReadbackVerified = verified, OriginalColorAndModeRestored = restored });
                    }
                    if (!verified || !restored) throw new InvalidOperationException("Color verification or restoration failed.");
                }
            }
            File.WriteAllText(output, JsonSerializer.Serialize(new { Passed = lamps.Count > 0, Lamps = lamps, Writes = writes }, new JsonSerializerOptions { WriteIndented = true }));
            return lamps.Count > 0 ? 0 : 1;
        }
        catch (Exception error)
        {
            File.WriteAllText(output, JsonSerializer.Serialize(new { Passed = false, Error = error.GetType().Name, Message = error is InvalidOperationException ? error.Message : "请求失败", Stack = error.StackTrace }, new JsonSerializerOptions { WriteIndented = true }));
            return 1;
        }
    }
}
