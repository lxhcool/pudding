using System.IO;
using System.Runtime.InteropServices;
using Windows.Media.Control;
using MediaSession = Windows.Media.Control.GlobalSystemMediaTransportControlsSession;
using MediaSessionManager = Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager;

namespace Pudding;

internal readonly record struct MusicTimeline(TimeSpan Start, TimeSpan End, TimeSpan Position,
    DateTimeOffset UpdatedAt, double Rate)
{
    internal long PositionAt(DateTimeOffset now)
    {
        double elapsed = UpdatedAt == default ? 0 : Math.Max(0, (now - UpdatedAt).TotalMilliseconds);
        return (long)Math.Clamp((Position - Start).TotalMilliseconds + elapsed * Rate, 0, (End - Start).TotalMilliseconds);
    }
}

internal sealed record NetEaseSystemTrack(string? Title, string Artist, bool? Playing, MusicTimeline? Timeline,
    bool CanPrevious, bool CanToggle, bool CanNext);

internal sealed class NetEaseSystemMedia
{
    private Task<MediaSessionManager>? _manager;
    private string? _lastReadExecutable;
    private long _nextSessionProbe;

    internal async Task<NetEaseSystemTrack?> ReadAsync(string executable)
    {
        long now = Environment.TickCount64;
        if (string.Equals(_lastReadExecutable, executable, StringComparison.OrdinalIgnoreCase) && now < _nextSessionProbe)
            return null;
        _lastReadExecutable = executable;
        try
        {
            var session = await FindAsync(executable).ConfigureAwait(false);
            _nextSessionProbe = session is null ? Environment.TickCount64 + 5000 : 0;
            if (session is null)
                return null;

            var playback = session.GetPlaybackInfo();
            bool? playing = GetPlaying(playback.PlaybackStatus);
            var timeline = session.GetTimelineProperties();
            double rate = playback.PlaybackRate ?? 1;
            MusicTimeline? position = timeline.EndTime > timeline.StartTime &&
                timeline.Position >= timeline.StartTime && timeline.Position <= timeline.EndTime
                ? new MusicTimeline(timeline.StartTime, timeline.EndTime, timeline.Position, timeline.LastUpdatedTime,
                    playing == true && double.IsFinite(rate) && rate > 0 ? rate : 0)
                : null;
            var metadata = await session.TryGetMediaPropertiesAsync();
            var controls = playback.Controls;
            return new NetEaseSystemTrack(string.IsNullOrWhiteSpace(metadata?.Title) ? null : metadata.Title.Trim(),
                metadata?.Artist?.Trim() ?? "", playing, position, controls.IsPreviousEnabled,
                controls.IsPlayPauseToggleEnabled || (playing == true ? controls.IsPauseEnabled : controls.IsPlayEnabled),
                controls.IsNextEnabled);
        }
        catch (Exception error) when (IsUnavailable(error))
        {
            _nextSessionProbe = Environment.TickCount64 + 5000;
            return null;
        }
    }

    internal async Task<bool> TryExecuteAsync(string executable, MusicCommand command, bool? playing)
    {
        try
        {
            var session = await FindAsync(executable).ConfigureAwait(false);
            if (session is null)
                return false;

            var playback = session.GetPlaybackInfo();
            var controls = playback.Controls;
            bool pause = (GetPlaying(playback.PlaybackStatus) ?? playing) == true;
            return command switch
            {
                MusicCommand.Next when controls.IsNextEnabled => await session.TrySkipNextAsync(),
                MusicCommand.Previous when controls.IsPreviousEnabled => await session.TrySkipPreviousAsync(),
                MusicCommand.Toggle when controls.IsPlayPauseToggleEnabled => await session.TryTogglePlayPauseAsync(),
                MusicCommand.Toggle when pause && controls.IsPauseEnabled => await session.TryPauseAsync(),
                MusicCommand.Toggle when !pause && controls.IsPlayEnabled => await session.TryPlayAsync(),
                _ => false
            };
        }
        catch (Exception error) when (IsUnavailable(error)) { return false; }
    }

    private async Task<MediaSession?> FindAsync(string executable)
    {
        if (_manager is null || _manager.IsFaulted || _manager.IsCanceled)
            _manager = MediaSessionManager.RequestAsync().AsTask();
        var manager = await _manager.ConfigureAwait(false);
        var sessions = manager.GetSessions();
        var exact = sessions.Where(session => string.Equals(session.SourceAppUserModelId, executable,
            StringComparison.OrdinalIgnoreCase)).Take(2).ToArray();
        if (exact.Length > 0)
            return exact.Length == 1 ? exact[0] : null;

        string fileName = Path.GetFileName(executable);
        string appName = Path.GetFileNameWithoutExtension(fileName);
        var desktop = sessions.Where(session =>
            string.Equals(session.SourceAppUserModelId, fileName, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(session.SourceAppUserModelId, appName, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(session.SourceAppUserModelId, "NetEase.CloudMusic", StringComparison.OrdinalIgnoreCase) ||
            session.SourceAppUserModelId.Contains("cloudmusic", StringComparison.OrdinalIgnoreCase))
            .Take(2).ToArray();
        return desktop.Length == 1 ? desktop[0] : null;
    }

    private static bool? GetPlaying(GlobalSystemMediaTransportControlsSessionPlaybackStatus status) => status switch
    {
        GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing => true,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus.Paused or
            GlobalSystemMediaTransportControlsSessionPlaybackStatus.Stopped => false,
        _ => null
    };

    private static bool IsUnavailable(Exception error) => error is COMException or UnauthorizedAccessException or InvalidOperationException;
}
