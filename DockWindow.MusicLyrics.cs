using System.Windows.Threading;

namespace Pudding;

public partial class DockWindow
{
    private NetEaseLyricClock? _lyricClock;
    private readonly DispatcherTimer _lyricTimer = new(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(200) };
    private readonly Dictionary<long, NetEaseLyrics> _lyricCache = new();
    private CancellationTokenSource? _lyricCancellation;
    private Task<NetEaseLyrics?>? _lyricDownload;
    private string? _displayedLyric;
    private long _lyricSong;
    private long _nextLyricFetch;
    private bool _readingLyrics;

    private void InitializeMusicLyrics() => _lyricTimer.Tick += (_, _) => _ = RefreshLyricsAsync();

    private void UpdateMusicLyrics(bool playingAvailable)
    {
        StopMusicLyrics();
        SetLyricSong(0);
        if (!playingAvailable)
        {
            _lyricCache.Clear();
            return;
        }

        _lyricClock = new NetEaseLyricClock();
        _lyricTimer.Start();
    }

    private void StopMusicLyrics()
    {
        _lyricTimer.Stop();
        CancelLyricDownload();
        _lyricClock?.Dispose();
        _lyricClock = null;
    }

    private async Task RefreshLyricsAsync()
    {
        if (_closing || _readingLyrics || _lyricClock is not { } clock)
            return;
        uint pid = _musicTrack?.ProcessId ?? 0;
        if (pid == 0)
            return;

        _readingLyrics = true;
        try
        {
            var systemClock = _musicTrack?.SystemLyrics;
            var reading = systemClock is { } system
                ? new LyricPosition(system.SongId, system.Timeline.PositionAt(DateTimeOffset.UtcNow))
                : await Task.Run(() => clock.Read(pid));
            if (_closing || !ReferenceEquals(clock, _lyricClock))
                return;
            _playbackProgress.Observe(reading, Environment.TickCount64);
            RefreshMusicPlaybackGlyph();
            if (reading is not { } position)
            {
                SetMusicLyric(null);
                return;
            }

            if (position.SongId != _lyricSong)
                SetLyricSong(position.SongId);
            if (systemClock is null && position.SongId != _observedMusicSong)
            {
                _observedMusicSong = position.SongId;
                _ = RefreshMusicAsync();
            }
            if (_lyricDownload is { IsCompleted: true } download)
            {
                var lyrics = await download;
                CancelLyricDownload();
                if (lyrics is not null)
                {
                    if (_lyricCache.Count >= 8)
                        _lyricCache.Remove(_lyricCache.Keys.First());
                    _lyricCache[_lyricSong] = lyrics;
                }
            }

            if (_lyricCache.TryGetValue(_lyricSong, out var cached) &&
                (_musicTrack?.SongId is null or 0 || _musicTrack.SongId == position.SongId))
                SetMusicLyric(cached.At(position.Milliseconds));
            else if (_lyricDownload is null && Environment.TickCount64 >= _nextLyricFetch)
            {
                _lyricCancellation = new CancellationTokenSource();
                _lyricDownload = NetEaseLyrics.FetchAsync(_lyricSong, _lyricCancellation.Token);
                _nextLyricFetch = Environment.TickCount64 + 15000;
            }
        }
        finally { _readingLyrics = false; }
    }

    private void SetLyricSong(long song)
    {
        CancelLyricDownload();
        _lyricSong = song;
        _nextLyricFetch = 0;
        SetMusicLyric(null);
    }

    private void CancelLyricDownload()
    {
        _lyricCancellation?.Cancel();
        _lyricCancellation?.Dispose();
        _lyricCancellation = null;
        _lyricDownload = null;
    }

    private void SetMusicLyric(string? lyric)
    {
        if (_displayedLyric == lyric)
            return;
        _displayedLyric = lyric;
        RefreshMusicText();
    }
}
