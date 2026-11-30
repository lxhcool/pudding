using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using Accessibility;

namespace Pudding;

internal enum MusicCommand { Previous, Toggle, Next }

internal sealed record MusicTrack(uint ProcessId, string? Title, string Artist, bool? Playing, Uri? Cover,
    bool CanPrevious, bool CanToggle, bool CanNext, LyricTimeline? SystemLyrics, bool? SystemPlaying, long SongId);

internal readonly record struct LyricTimeline(long SongId, MusicTimeline Timeline);

internal sealed class NetEasePlayback
{
    private const int Grouping = 20;
    private const int StaticText = 41;
    private const int PushButton = 43;
    private const int MenuButton = 57;
    private static readonly string QueueFile = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "NetEase", "CloudMusic", "webdata", "file", "playingList");
    private readonly NetEaseSystemMedia _systemMedia = new();
    private DateTime _queueStamp;
    private (long Id, string? Title, string Artist) _queueQuery;
    private QueueTrack? _queueMatch;
    private uint _playerId;
    private MusicTrack? _lastTrack;
    private (string Title, string Artist)? _staleLabels;

    internal async Task<MusicTrack?> ReadAsync(uint knownPlayer = 0, long knownSong = 0)
    {
        var player = NativeWindows.FindNetEasePlayer();
        uint playerId = player?.ProcessId ?? (NativeWindows.IsNetEaseProcessRunning(_playerId)
            ? _playerId : NativeWindows.FindRunningNetEaseProcessId());
        if (playerId != _playerId)
        {
            _playerId = playerId;
            _lastTrack = null;
            _staleLabels = null;
            _queueStamp = default;
            _queueMatch = null;
        }
        if (NativeWindows.NetEaseExecutable(playerId) is not { } executable)
            return null;

        var media = await _systemMedia.ReadAsync(executable).ConfigureAwait(false);
        var controls = player is not null && (media?.Playing is null || media?.Title is null)
            ? ReadControls(player.Renderers) : null;
        // In the full player view the first footer label can be the lyric, while the window title stays on the track.
        var labels = media?.Title is { } systemTitle ? (systemTitle, media.Artist) :
            ReadCaption(player?.Caption) ?? ReadLabels(controls);
        long songId = knownPlayer == playerId ? knownSong : 0;
        var last = _lastTrack;
        if (songId != 0 && last is { Title: { } priorTitle } && last.SongId != songId)
            _staleLabels = (priorTitle, last.Artist);
        bool sameSong = last is not null && (songId == 0 || songId == last.SongId);
        string? title = labels?.Item1 ?? (sameSong ? last!.Title : null);
        string artist = labels?.Item2 ?? (sameSong ? last!.Artist : "");
        var queued = FindQueueTrack(songId, title, artist);
        if (songId != 0 && queued is not null)
            (title, artist) = (queued.Title ?? title, queued.Artist);
        else if (songId != 0 && _staleLabels is { } stale && string.Equals(title, stale.Title, StringComparison.OrdinalIgnoreCase) &&
                 string.Equals(artist.Replace(" ", ""), stale.Artist.Replace(" ", ""), StringComparison.OrdinalIgnoreCase))
            (title, artist) = (null, "");
        Uri? cover = queued?.Cover ?? (sameSong && title == last!.Title && artist == last.Artist ? last.Cover : null);

        LyricTimeline? systemLyrics = songId == 0 && media is { Title: not null, Timeline: { } timeline } && queued?.Id is > 0
            ? new LyricTimeline(queued.Id, timeline) : null;
        bool native = player is not null;
        return _lastTrack = new MusicTrack(playerId, title, artist, controls?.Playing, cover,
            native || media?.CanPrevious == true, native || media?.CanToggle == true, native || media?.CanNext == true,
            systemLyrics, media?.Playing, songId != 0 ? songId : queued?.Id ?? 0);
    }

    internal async Task<bool> ExecuteAsync(MusicCommand command, bool? playing, uint playerId, NetEaseLyricClock? clock)
    {
        try
        {
            if (NativeWindows.NetEaseExecutable(playerId) is not { } exe)
                return false;
            if (await _systemMedia.TryExecuteAsync(exe, command, playing).ConfigureAwait(false))
                return true;

            var player = NativeWindows.FindNetEasePlayer();
            if (player?.ProcessId != playerId)
                return false;

            if (InvokeControl(player.Renderers, command))
                return true;

            if (command == MusicCommand.Toggle && playing is null)
                playing = ReadControls(player.Renderers)?.Playing;

            return await DispatchWebCommandAsync(exe, player, command, playing, clock).ConfigureAwait(false);
        }
        catch (Exception error) when (error is Win32Exception or InvalidOperationException or ArgumentException or COMException) { return false; }
    }

    private static async Task<bool> DispatchWebCommandAsync(string exe, NetEasePlayer player,
        MusicCommand command, bool? playing, NetEaseLyricClock? clock)
    {
        string operation = command switch
        {
            MusicCommand.Previous => "previous",
            MusicCommand.Next => "next",
            _ => playing == true ? "pause" : "resume"
        };
        string payload = Convert.ToBase64String(Encoding.UTF8.GetBytes(JsonSerializer.Serialize(new { cmd = operation })));

        long? before = command != MusicCommand.Toggle ? clock?.Read(player.ProcessId)?.SongId : null;
        var presentation = new NetEaseCommandWindow(player.Window, player.ProcessId);
        if (!presentation.Begin())
            return false;

        try
        {
            if (!DesktopShell.Launch(exe, $"--webcmd=orpheus://{payload}", workingDirectory: Path.GetDirectoryName(exe), show: 0))
                return false;
            long deadline = Environment.TickCount64 + 1350;
            while (Environment.TickCount64 < deadline)
            {
                presentation.PreservePresentation();
                if (before.HasValue && clock?.Read(player.ProcessId) is { } position && position.SongId != before)
                {
                    deadline = Math.Min(deadline, Environment.TickCount64 + 240);
                    before = null;
                }
                await Task.Delay(15).ConfigureAwait(false);
            }
            return true;
        }
        finally { await presentation.RestoreAsync().ConfigureAwait(false); }
    }

    private static bool InvokeControl(IReadOnlyList<nint> renderers, MusicCommand command)
    {
        if (ReadControls(renderers) is not { } controls)
            return false;
        var target = command switch
        {
            MusicCommand.Previous => controls.Previous,
            MusicCommand.Next => controls.Next,
            _ => controls.Toggle
        };
        try
        {
            target.accDoDefaultAction(0);
            return true;
        }
        catch (Exception error) when (error is COMException or InvalidCastException or ArgumentException) { return false; }
    }

    private static (string Title, string Artist)? ReadLabels(Controls? controls)
    {
        if (controls?.Metadata is not { } metadata)
            return null;
        try
        {
            var labels = Children(metadata).Where(item => item.get_accRole(0) is Grouping)
                .SelectMany(Children).Where(item => item.get_accRole(0) is StaticText)
                .Select(item => item.get_accName(0)?.Trim()).OfType<string>().Where(text => text.Length > 0).Take(2).ToArray();
            return labels.Length == 0 ? null : (labels[0], labels.Length == 2 ? labels[1] : "");
        }
        catch (Exception error) when (error is COMException or InvalidCastException or ArgumentException) { return null; }
    }

    private static (string Title, string Artist)? ReadCaption(string? caption)
    {
        const string separator = " - ";
        int split = caption?.LastIndexOf(separator, StringComparison.Ordinal) ?? -1;
        if (caption is null || split <= 0 || split + separator.Length >= caption.Length)
            return null;
        string title = caption[..split].Trim();
        string artist = caption[(split + separator.Length)..].Trim();
        return title.Length > 0 && artist.Length > 0 ? (title, artist) : null;
    }

    private static Controls? ReadControls(IReadOnlyList<nint> renderers)
    {
        const uint objectIdClient = unchecked((uint)-4);
        Guid iid = typeof(IAccessible).GUID;
        foreach (nint view in renderers)
        {
            try
            {
                if (AccessibleObjectFromWindow(view, objectIdClient, in iid, out var tree) < 0 || tree is null)
                    continue;
                int budget = 1200;
                if (FindBar(tree, 0, ref budget) is { } controls)
                    return controls;
            }
            catch (Exception error) when (error is COMException or InvalidCastException or ArgumentException) { }
        }
        return null;
    }

    private static Controls? FindBar(IAccessible node, int depth, ref int budget)
    {
        if (depth >= 24 || budget-- <= 0)
            return null;

        var children = Children(node);
        // The mini player exposes Previous, Play/Pause and Next as adjacent controls in its footer.
        for (int i = children.Length - 2; i >= 1; i--)
        {
            var toggle = children[i];
            if ((toggle.get_accRole(0) is not (MenuButton or PushButton)) || toggle.get_accName(0) is not ("play" or "pause") ||
                children[i - 1].get_accRole(0) is not PushButton || children[i - 1].get_accName(0) != "pre" ||
                children[i + 1].get_accRole(0) is not PushButton || children[i + 1].get_accName(0) != "next")
                continue;
            var metadata = children[0].get_accRole(0) is Grouping ? children[0] : null;
            return new Controls(metadata, children[i - 1], toggle, children[i + 1], toggle.get_accName(0) == "pause");
        }
        for (int i = children.Length - 1; i >= 0 && budget > 0; i--)
            if (FindBar(children[i], depth + 1, ref budget) is { } found)
                return found;
        return null;
    }

    private static IAccessible[] Children(IAccessible node)
    {
        int count = node.accChildCount;
        if (count is <= 0 or > 2000)
            return [];
        var children = new object[count];
        if (AccessibleChildren(node, 0, count, children, out int fetched) < 0)
            return [];
        return children.Take(fetched).OfType<IAccessible>().ToArray();
    }

    private QueueTrack? FindQueueTrack(long id, string? title, string artist)
    {
        if (id == 0 && title is null)
            return null;
        var query = id == 0 ? (id, title, artist) : (id, null, "");
        try
        {
            var stamp = File.GetLastWriteTimeUtc(QueueFile);
            if (stamp == _queueStamp && query == _queueQuery)
                return _queueMatch;
            using var file = new FileStream(QueueFile, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            using var json = JsonDocument.Parse(file);
            QueueTrack? match = null;
            string? artistKey = id == 0 ? artist.Replace(" ", "") : null;
            if (json.RootElement.TryGetProperty("list", out var list) && list.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in list.EnumerateArray())
                {
                    if (item.ValueKind != JsonValueKind.Object || !item.TryGetProperty("track", out var track) ||
                        track.ValueKind != JsonValueKind.Object)
                        continue;
                    long trackId = track.TryGetProperty("id", out var value) ? ReadTrackId(value) : 0;
                    if (id != 0 && trackId != id)
                        continue;
                    string? name = GetText(track, "name");
                    if (id == 0 && !string.Equals(name?.Trim(), title, StringComparison.OrdinalIgnoreCase))
                        continue;
                    string names = track.TryGetProperty("artists", out var artists) && artists.ValueKind == JsonValueKind.Array
                        ? string.Join("/", artists.EnumerateArray().Select(entry => GetText(entry, "name")).OfType<string>()) : "";
                    if (artistKey is not null && !string.Equals(names.Replace(" ", ""), artistKey, StringComparison.OrdinalIgnoreCase))
                        continue;
                    Uri? cover = track.TryGetProperty("album", out var album) ? ReadCover(album) : null;
                    match = match is null ? new QueueTrack(trackId, name, names, cover) :
                        match with { Id = match.Id == trackId ? trackId : 0, Cover = match.Cover ?? cover };
                    if (id != 0)
                        break;
                }
            }
            _queueStamp = stamp;
            _queueQuery = query;
            return _queueMatch = match;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or JsonException) { }
        return query == _queueQuery ? _queueMatch : null;
    }

    private static Uri? ReadCover(JsonElement album) =>
        Uri.TryCreate(GetText(album, "picUrl"), UriKind.Absolute, out var uri) &&
        uri.Scheme is "http" or "https" && uri.Host.EndsWith(".music.126.net", StringComparison.OrdinalIgnoreCase)
            ? new UriBuilder(uri) { Scheme = "https", Port = -1, Query = "param=96y96", Fragment = "" }.Uri : null;

    private static string? GetText(JsonElement entry, string key) =>
        entry.ValueKind == JsonValueKind.Object && entry.TryGetProperty(key, out var value) && value.ValueKind == JsonValueKind.String
            ? value.GetString() : null;

    private static long ReadTrackId(JsonElement value) => value.ValueKind switch
    {
        JsonValueKind.Number when value.TryGetInt64(out long number) => number,
        JsonValueKind.String when long.TryParse(value.GetString(), NumberStyles.None, CultureInfo.InvariantCulture, out long number) => number,
        _ => 0
    };

    private sealed record QueueTrack(long Id, string? Title, string Artist, Uri? Cover);
    private sealed record Controls(IAccessible? Metadata, IAccessible Previous, IAccessible Toggle, IAccessible Next, bool Playing);

    [DllImport("oleacc.dll")]
    private static extern int AccessibleObjectFromWindow(nint window, uint objectId, in Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out IAccessible? accessible);

    [DllImport("oleacc.dll")]
    private static extern int AccessibleChildren(IAccessible parent, int start, int count,
        [Out, MarshalAs(UnmanagedType.LPArray, ArraySubType = UnmanagedType.Struct, SizeParamIndex = 2)] object[] children, out int fetched);
}
