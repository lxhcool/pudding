using System.Globalization;
using System.IO;
using System.Net.Http;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace Pudding;

internal sealed class NetEaseLyrics
{
    private static readonly Regex TimeTag = new(@"\G\[(\d{1,4}):([0-5]?\d)(?:\.(\d{1,3}))?\]", RegexOptions.CultureInvariant);
    private static readonly Regex OffsetTag = new(@"^\[offset:\s*([+-]?\d{1,6})\s*\]$", RegexOptions.CultureInvariant | RegexOptions.IgnoreCase);
    private readonly Line[] _lines;

    private NetEaseLyrics(Line[] lines) => _lines = lines;

    internal static async Task<NetEaseLyrics?> FetchAsync(long songId, CancellationToken cancellationToken)
    {
        try
        {
            string id = songId.ToString(CultureInfo.InvariantCulture);
            using var response = await NetEaseMediaHttp.Client.GetAsync($"https://music.163.com/api/song/lyric?id={id}&lv=1", cancellationToken).ConfigureAwait(false);
            if (!response.IsSuccessStatusCode)
                return null;
            await using var stream = await response.Content.ReadAsStreamAsync(cancellationToken).ConfigureAwait(false);
            using var document = await JsonDocument.ParseAsync(stream, cancellationToken: cancellationToken).ConfigureAwait(false);
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object || !root.TryGetProperty("code", out var code) ||
                code.ValueKind != JsonValueKind.Number || !code.TryGetInt32(out int status) || status != 200)
                return null;
            return root.TryGetProperty("lrc", out var lrc) && lrc.ValueKind == JsonValueKind.Object &&
                lrc.TryGetProperty("lyric", out var text) && text.ValueKind == JsonValueKind.String
                ? Parse(text.GetString() ?? "") : new NetEaseLyrics([]);
        }
        catch (Exception error) when (error is HttpRequestException or IOException or JsonException or OperationCanceledException) { return null; }
    }

    internal static NetEaseLyrics Parse(string text)
    {
        var lines = new List<Line>();
        long offset = 0;
        foreach (string row in text.Split('\n'))
        {
            string raw = row.Trim().TrimStart('\uFEFF');
            var metadata = OffsetTag.Match(raw);
            if (metadata.Success)
            {
                offset = int.Parse(metadata.Groups[1].Value, CultureInfo.InvariantCulture);
                continue;
            }

            var stamps = TimeTag.Matches(raw);
            if (stamps.Count == 0)
                continue;
            var last = stamps[^1];
            string content = raw[(last.Index + last.Length)..].Trim();
            foreach (Match stamp in stamps)
            {
                long minutes = int.Parse(stamp.Groups[1].Value, CultureInfo.InvariantCulture);
                long seconds = int.Parse(stamp.Groups[2].Value, CultureInfo.InvariantCulture);
                string fraction = stamp.Groups[3].Value;
                long milliseconds = fraction.Length == 0 ? 0 : int.Parse(fraction.PadRight(3, '0'), CultureInfo.InvariantCulture);
                lines.Add(new Line(minutes * 60000 + seconds * 1000 + milliseconds, content));
            }
        }
        return new NetEaseLyrics(lines.OrderBy(line => line.Time).Select(line => line with { Time = line.Time - offset }).ToArray());
    }

    internal string? At(long milliseconds)
    {
        int low = 0;
        int high = _lines.Length;
        while (low < high)
        {
            int mid = (low + high) / 2;
            if (_lines[mid].Time <= milliseconds)
                low = mid + 1;
            else
                high = mid;
        }
        return low == 0 || _lines[low - 1].Text.Length == 0 ? null : _lines[low - 1].Text;
    }

    private readonly record struct Line(long Time, string Text);
}
