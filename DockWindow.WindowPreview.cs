using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;

namespace Pudding;

public partial class DockWindow
{
    private const int PreviewOpenDelayMs = 320;
    private const int PreviewSwitchDelayMs = 170;
    private const int PreviewLeaveDelayMs = 300;
    private DispatcherTimer? _windowPreviewTimer;
    private Action? _windowPreviewAction;
    private Tile? _windowPreviewWaitingForGroup;
    private Tile? _windowPreviewCandidate;
    private Tile? _windowPreviewTile;
    private DockWindowPreview? _windowPreview;

    private bool CanTrackWindowPreview(Tile tile) => !_closing && IsVisible && _openMenu is null && !IsDockPopupOpen &&
        _draggedTile is null && !DropMarker.IsVisible && _tiles.Contains(tile);

    private bool CanPreviewWindows(Tile tile) => tile.Group.Windows.Count >= 2 && CanTrackWindowPreview(tile);

    private void BeginWindowPreviewHover(Tile tile)
    {
        if (!CanTrackWindowPreview(tile) || Mouse.LeftButton != MouseButtonState.Released)
            return;

        if (tile.Group.Windows.Count < 2)
        {
            _windowPreviewWaitingForGroup = tile;
            return;
        }

        _windowPreviewWaitingForGroup = null;
        if (ReferenceEquals(_windowPreviewTile, tile))
        {
            StopWindowPreviewTimer();
            return;
        }

        _windowPreviewCandidate = tile;
        QueueWindowPreview(_windowPreview is null ? PreviewOpenDelayMs : PreviewSwitchDelayMs, () =>
        {
            if (tile.Button.IsMouseOver && Mouse.LeftButton == MouseButtonState.Released && CanPreviewWindows(tile))
                ShowWindowPreview(tile);
            else
            {
                if (tile.Button.IsMouseOver && CanTrackWindowPreview(tile) && tile.Group.Windows.Count < 2)
                    _windowPreviewWaitingForGroup = tile;
                QueueWindowPreviewClose();
            }
        });
    }

    private void EndWindowPreviewHover(Tile tile)
    {
        if (ReferenceEquals(_windowPreviewWaitingForGroup, tile))
            _windowPreviewWaitingForGroup = null;
        if (ReferenceEquals(_windowPreviewCandidate, tile))
            StopWindowPreviewTimer();
        QueueWindowPreviewClose();
    }

    private void QueueWindowPreviewClose()
    {
        if (_windowPreviewCandidate is not null || _windowPreview is not { } preview || _windowPreviewTile is not { } tile)
            return;

        QueueWindowPreview(PreviewLeaveDelayMs, () =>
        {
            if (!preview.IsMouseOver && !tile.Button.IsMouseOver)
                CloseWindowPreview();
        });
    }

    private void QueueWindowPreview(int delay, Action action)
    {
        if (_windowPreviewTimer is null)
        {
            _windowPreviewTimer = new DispatcherTimer(DispatcherPriority.Input);
            _windowPreviewTimer.Tick += (_, _) =>
            {
                var pending = _windowPreviewAction;
                StopWindowPreviewTimer();
                pending?.Invoke();
            };
        }

        _windowPreviewTimer.Stop();
        _windowPreviewAction = action;
        _windowPreviewTimer.Interval = TimeSpan.FromMilliseconds(delay);
        _windowPreviewTimer.Start();
    }

    private void StopWindowPreviewTimer()
    {
        _windowPreviewTimer?.Stop();
        _windowPreviewAction = null;
        _windowPreviewCandidate = null;
    }

    private void ShowWindowPreview(Tile tile)
    {
        CloseWindowPreview(immediate: true);
        StopAnimation();
        HideCaption(immediate: true);
        var preview = new DockWindowPreview(this, tile.Button, Backdrop, _apps.Icon(tile.Group.App), window =>
        {
            CloseWindowPreview();
            if (NativeWindows.IsSameWindow(window))
                SwitchWindow(tile, window, minimize: false);
            else
                RefreshWindows();
        });
        _windowPreviewTile = tile;
        _windowPreview = preview;
        preview.MouseEnter += (_, _) => StopWindowPreviewTimer();
        preview.MouseLeave += (_, _) => QueueWindowPreviewClose();
        preview.SetWindows(tile.Group.Windows);
        preview.Show();
    }

    private void SyncWindowPreview()
    {
        if (_windowPreview is { } preview && _windowPreviewTile is { } tile)
        {
            if (CanPreviewWindows(tile))
                preview.SetWindows(tile.Group.Windows);
            else
            {
                CloseWindowPreview();
                if (tile.Button.IsMouseOver && tile.Group.Windows.Count < 2)
                    BeginWindowPreviewHover(tile);
            }
        }

        if (_windowPreviewWaitingForGroup is not { } waiting)
            return;
        if (!waiting.Button.IsMouseOver || !CanTrackWindowPreview(waiting))
            _windowPreviewWaitingForGroup = null;
        else if (waiting.Group.Windows.Count >= 2)
            BeginWindowPreviewHover(waiting);
    }

    private void DismissWindowPreviewOutside(int x, int y)
    {
        if (_windowPreview is not { } preview || ContainsScreenPoint(preview, x, y))
            return;

        Dispatcher.InvokeAsync(() =>
        {
            if (ReferenceEquals(_windowPreview, preview))
                CloseWindowPreview();
        }, DispatcherPriority.Input);
    }

    private void CloseWindowPreview(bool immediate = false)
    {
        _windowPreviewWaitingForGroup = null;
        StopWindowPreviewTimer();
        if (_windowPreview is not { } preview)
            return;

        _windowPreview = null;
        _windowPreviewTile = null;
        preview.CloseAnimated(immediate || _closing);
        _pointer = double.PositiveInfinity;
        StartAnimation();
    }
}
