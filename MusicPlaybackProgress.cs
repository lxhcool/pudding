namespace Pudding;

internal struct MusicPlaybackProgress
{
    private LyricPosition? _lastPosition;
    private long _lastRead;
    private long _movingUntil;
    private int _consecutiveAdvances;

    internal bool? Resolve(bool? reportedPlayback, bool recentAudio, long now) =>
        recentAudio || now < _movingUntil ? true : reportedPlayback;

    internal void Observe(LyricPosition? position, long now)
    {
        var previous = _lastPosition;
        long elapsed = now - _lastRead;
        _lastPosition = position;
        _lastRead = now;

        if (position is not { } current || previous is not { } last || current.SongId != last.SongId)
        {
            _consecutiveAdvances = 0;
            if (position is not null && previous is not null)
                _movingUntil = 0;
            return;
        }

        long advance = current.Milliseconds - last.Milliseconds;
        // Require two clock steps at a playback rate. A single seek is not evidence of playback.
        if (elapsed is > 0 and <= 750 && advance >= 30 && advance <= elapsed * 3 + 60)
        {
            _consecutiveAdvances = Math.Min(_consecutiveAdvances + 1, 2);
            if (_consecutiveAdvances == 2)
                _movingUntil = now + 650;
        }
        else
        {
            _consecutiveAdvances = 0;
            if (advance != 0)
                _movingUntil = 0;
        }
    }
}
