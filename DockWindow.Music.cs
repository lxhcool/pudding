using System.Globalization;
using System.IO;
using System.Net.Http;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace Pudding;

public partial class DockWindow
{
    private readonly NetEasePlayback _music = new();
    private readonly DispatcherTimer _musicTimer = new(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(750) };
    private MusicTrack? _musicTrack;
    private long _nextMusicProbe;
    private bool _musicRefreshing;
    private long _observedMusicSong;
    private bool _musicCommandPending;
    private bool _pauseRequested;
    private MusicPlaybackProgress _playbackProgress;
    private CancellationTokenSource? _musicCoverLoad;

    private void InitializeMusicPolling() => _musicTimer.Tick += (_, _) => _ = RefreshMusicAsync();

    private async Task RefreshMusicAsync()
    {
        if (_closing || _musicRefreshing || _musicCommandPending)
            return;
        long now = Environment.TickCount64;
        if (_musicTrack is null && now < _nextMusicProbe)
            return;
        _nextMusicProbe = now + 2500;

        _musicRefreshing = true;
        try
        {
            long song;
            do
            {
                song = _observedMusicSong;
                uint player = _musicTrack?.ProcessId ?? 0;
                var track = await Task.Run(() => _music.ReadAsync(player, song));
                if (!_closing && !_musicCommandPending && song == _observedMusicSong)
                {
                    DisplayMusic(track);
                    break;
                }
            } while (!_closing && !_musicCommandPending);
        }
        finally { _musicRefreshing = false; }
    }

    private void DisplayMusic(MusicTrack? track)
    {
        if (track == _musicTrack)
            return;

        var previous = _musicTrack;
        _musicTrack = track;
        bool sourceChanged = previous?.ProcessId != track?.ProcessId;
        bool songChanged = previous?.SongId != track?.SongId;
        bool metadataChanged = previous?.Title != track?.Title || previous?.Artist != track?.Artist;
        bool layoutChanged = (track is null) != (previous is null);
        if (sourceChanged)
        {
            _observedMusicSong = 0;
            _musicTimer.IsEnabled = track is not null;
            _playbackProgress = default;
            _pauseRequested = false;
            SyncMusicSpectrum();
            UpdateMusicLyrics(track is not null);
        }
        if (sourceChanged || songChanged || metadataChanged)
            _displayedLyric = null;
        if (track is not null)
        {
            if (metadataChanged || sourceChanged)
            {
                double width = MeasureMusicLabel(track);
                if (MusicTrackLabel.Width != width)
                {
                    MusicTrackLabel.Width = width;
                    layoutChanged = true;
                }
            }
            if (metadataChanged || sourceChanged || songChanged)
                RefreshMusicText();
            UpdateMusicButton(MusicPrevious, track.CanPrevious);
            UpdateMusicButton(MusicToggle, track.CanToggle);
            UpdateMusicButton(MusicNext, track.CanNext);
            RefreshMusicPlaybackGlyph(force: previous?.CanToggle != track.CanToggle);
        }
        if (previous?.Cover != track?.Cover)
            _ = UpdateMusicCoverAsync(track?.Cover);

        if (layoutChanged)
        {
            MusicStrip.Visibility = track is null ? Visibility.Collapsed : Visibility.Visible;
            _preparedLayout = null;
            UpdateSize();
        }
    }

    private static void UpdateMusicButton(Button button, bool available)
    {
        button.IsEnabled = available;
        button.Opacity = available ? 1 : 0.45;
    }

    private void RefreshMusicPlaybackGlyph(bool force = false)
    {
        if (_musicTrack is not { } track)
            return;

        bool? playing = ResolveMusicPlaying(track);
        Geometry glyph = playing switch
        {
            true => DockMenuIcons.MusicPause,
            false => DockMenuIcons.MusicPlay,
            null => DockMenuIcons.MusicPending
        };
        if (!force && ReferenceEquals(MusicToggleGlyph.Data, glyph))
            return;

        string action = playing switch { true => "暂停", false => "播放", null => "继续播放" };
        string status = playing switch { true => "正在播放", false => "已暂停", null => "正在检测播放状态" };
        MusicToggleGlyph.Data = glyph;
        MusicToggle.ToolTip = track.CanToggle ? action : $"{status} · 播放控件连接中";
        AutomationProperties.SetName(MusicToggle, $"网易云音乐{(track.CanToggle ? action : status)}");
    }

    private bool? ResolveMusicPlaying(MusicTrack track) => track.SystemPlaying ?? _playbackProgress.Resolve(
        _pauseRequested ? false : track.Playing, _audioSpectrum?.HasRecentAudio == true, Environment.TickCount64);

    private double MeasureMusicLabel(MusicTrack track)
    {
        double pixelsPerDip = VisualTreeHelper.GetDpi(this).PixelsPerDip;
        double Width(string text, TextBlock style)
        {
            var typeface = new Typeface(style.FontFamily, style.FontStyle, style.FontWeight, style.FontStretch);
            return new FormattedText(text, CultureInfo.CurrentUICulture, style.FlowDirection,
                typeface, style.FontSize, Brushes.White, pixelsPerDip).Width;
        }

        double title = Width(track.Title ?? "网易云音乐", MusicTitle);
        double artist = Width(track.Artist, MusicArtist);
        return Math.Clamp(Math.Ceiling(Math.Max(title, artist)) + 6, 72, 118);
    }

    private void RefreshMusicText()
    {
        if (_musicTrack is not { } track)
            return;
        string title = track.Title ?? "网易云音乐";
        string details = string.IsNullOrEmpty(track.Artist) ? title : $"{title} · {track.Artist}";
        MusicTitle.Text = _displayedLyric ?? title;
        MusicArtist.Text = _displayedLyric is not null ? details : track.Title is null ? "暂无曲目" : track.Artist;
        MusicArtist.Visibility = string.IsNullOrEmpty(MusicArtist.Text) ? Visibility.Collapsed : Visibility.Visible;
        MusicTrackLabel.ToolTip = _displayedLyric is null ? details : $"{_displayedLyric}\n{details}";
        AutomationProperties.SetName(MusicTrackLabel, details);
    }

    private async Task UpdateMusicCoverAsync(Uri? uri)
    {
        _musicCoverLoad?.Cancel();
        _musicCoverLoad = null;
        MusicArtwork.Background = null;
        if (uri is null)
            return;

        using var load = new CancellationTokenSource();
        _musicCoverLoad = load;
        try
        {
            var image = await Task.Run(async () =>
            {
                using var response = await NetEaseMediaHttp.Client.GetAsync(uri, load.Token).ConfigureAwait(false);
                if (!response.IsSuccessStatusCode)
                    return null;
                using var stream = await response.Content.ReadAsStreamAsync(load.Token).ConfigureAwait(false);
                load.Token.ThrowIfCancellationRequested();
                var bitmap = new BitmapImage();
                bitmap.BeginInit();
                bitmap.DecodePixelWidth = 80;
                bitmap.CacheOption = BitmapCacheOption.OnLoad;
                bitmap.StreamSource = stream;
                bitmap.EndInit();
                bitmap.Freeze();
                return bitmap;
            }, load.Token);
            if (!_closing && !load.IsCancellationRequested && image is not null)
                MusicArtwork.Background = new ImageBrush(image) { Stretch = Stretch.UniformToFill };
        }
        catch (Exception error) when (error is HttpRequestException or IOException or NotSupportedException or FormatException or
            InvalidOperationException or ArgumentException or System.Runtime.InteropServices.COMException or OperationCanceledException) { }
        finally
        {
            if (ReferenceEquals(_musicCoverLoad, load))
                _musicCoverLoad = null;
        }
    }

    private async void ControlMusic(object sender, RoutedEventArgs e)
    {
        if (_closing || _musicCommandPending || sender is not Button { Tag: MusicCommand command } button ||
            _musicTrack is not { } track)
            return;

        _musicCommandPending = true;
        bool? playing = ResolveMusicPlaying(track);
        bool sent;
        try
        {
            var clock = _lyricClock;
            sent = await Task.Run(() => _music.ExecuteAsync(command, playing, track.ProcessId, clock));
            if (sent)
            {
                _pauseRequested = command == MusicCommand.Toggle && playing == true;
                await Task.Delay(100);
            }
        }
        finally { _musicCommandPending = false; }

        await RefreshMusicAsync();
        if (!sent && !_closing)
            await ShowDockTipAsync(button, "网易云音乐暂未响应。");
    }
}
