using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;

namespace Pudding;

public partial class DockWindow
{
    private const string TileDragFormat = "Pudding.Dock.Tile";
    private Tile? _dragCandidate;
    private Tile? _draggedTile;
    private Point _dragOrigin;
    private Dictionary<string, int>? _runningTileOrder;

    private enum DropSection { Pinned, Running, Background }
    private readonly record struct DropSlot(DropSection Section, int Index, double MarkerX);

    private void TrackTileDrag(object sender, MouseEventArgs e)
    {
        if (e.LeftButton != MouseButtonState.Pressed)
        {
            _dragCandidate = null;
            return;
        }

        if (_closing || _draggedTile is not null || _dragCandidate is not { } tile || !tile.Button.IsMouseCaptured ||
            tile.Group is { Pinned: false, App.Background: true })
            return;

        Point pointer = e.GetPosition(Surface);
        if (Math.Abs(pointer.X - _dragOrigin.X) < SystemParameters.MinimumHorizontalDragDistance &&
            Math.Abs(pointer.Y - _dragOrigin.Y) < SystemParameters.MinimumVerticalDragDistance)
            return;

        e.Handled = true;
        _dragCandidate = null;
        _pressedButton = null;
        _draggedTile = tile;
        Mouse.Capture(null);
        try
        {
            DragDrop.DoDragDrop(tile.Button, new DataObject(TileDragFormat, tile.Group.App.Id), DragDropEffects.Move);
        }
        finally
        {
            _draggedTile = null;
            DropMarker.Visibility = Visibility.Collapsed;
            if (!_closing)
                RefreshWindows();
        }
    }

    private void PreviewDockDrop(object sender, DragEventArgs e)
    {
        e.Handled = true;
        var tile = InternalDropTile(e);
        e.Effects = GetDropEffect(e, tile);
        var slot = e.Effects == DragDropEffects.None ? null : FindDropSlot(e.GetPosition(Surface), SectionFor(tile));
        if (slot is not { } target)
        {
            e.Effects = DragDropEffects.None;
            DropMarker.Visibility = Visibility.Collapsed;
            return;
        }

        if (!DropMarker.IsVisible)
        {
            CloseWindowPreview();
            _pointer = double.PositiveInfinity;
            StopAnimation();
            _startScale = 1;
            _startVelocity = 0;
            foreach (var entry in _tiles)
            {
                entry.Scale = 1;
                entry.Velocity = 0;
            }
            if (_preparedLayout is { } layout)
                RenderIcons(layout);
        }

        Canvas.SetLeft(DropMarker, target.MarkerX - DropMarker.Width / 2);
        Canvas.SetTop(DropMarker, Canvas.GetTop(Backdrop) + 8);
        DropMarker.Height = Math.Max(1, Backdrop.Height - 16);
        DropMarker.Visibility = Visibility.Visible;
    }

    private void LeaveDockDrop(object sender, DragEventArgs e) => DropMarker.Visibility = Visibility.Collapsed;

    private void DropOnDock(object sender, DragEventArgs e)
    {
        e.Handled = true;
        DropMarker.Visibility = Visibility.Collapsed;
        var tile = InternalDropTile(e);
        e.Effects = GetDropEffect(e, tile);
        if (e.Effects == DragDropEffects.None || FindDropSlot(e.GetPosition(Surface), SectionFor(tile)) is not { } slot)
        {
            e.Effects = DragDropEffects.None;
            return;
        }

        try
        {
            if (tile is not null)
                MoveDockTile(tile, slot);
            else if (!PinDroppedFiles(DroppedFiles(e), slot.Index))
                e.Effects = DragDropEffects.None;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            e.Effects = DragDropEffects.None;
            Dispatcher.InvokeAsync(() => ShowError("无法保存 Dock 排列", "请检查配置目录是否可写后重试。"));
        }
    }

    private Tile? InternalDropTile(DragEventArgs e) =>
        e.Data.GetDataPresent(TileDragFormat, autoConvert: false) ? _draggedTile : null;

    private static string[] DroppedFiles(DragEventArgs e) =>
        e.Data.GetDataPresent(DataFormats.FileDrop, autoConvert: false) &&
        e.Data.GetData(DataFormats.FileDrop, autoConvert: false) is string[] files ? files : [];

    private static DragDropEffects GetDropEffect(DragEventArgs e, Tile? source)
    {
        if (source is not null)
            return e.AllowedEffects & DragDropEffects.Move;
        if (!DroppedFiles(e).Any(ShellApps.CanPinFile))
            return DragDropEffects.None;

        return (e.AllowedEffects & DragDropEffects.Link) != 0 ? DragDropEffects.Link :
            e.AllowedEffects & DragDropEffects.Copy;
    }

    private static DropSection SectionFor(Tile? tile) => tile?.Group switch
    {
        { App.Background: true } => DropSection.Background,
        { Pinned: false } => DropSection.Running,
        _ => DropSection.Pinned
    };

    private (int First, int End) DropTileRange(DropSection section)
    {
        // The first tile opens Pudding settings. Start is outside the tile list.
        int pinnedEnd = 1;
        while (pinnedEnd < _tiles.Count && SectionFor(_tiles[pinnedEnd]) == DropSection.Pinned)
            pinnedEnd++;
        if (section == DropSection.Pinned)
            return (1, pinnedEnd);

        int runningEnd = pinnedEnd;
        while (runningEnd < _tiles.Count && SectionFor(_tiles[runningEnd]) == DropSection.Running &&
               !ReferenceEquals(_tiles[runningEnd].Group.App, RecycleBinEntry))
            runningEnd++;
        if (section == DropSection.Running)
            return (pinnedEnd, runningEnd);

        int backgroundEnd = runningEnd;
        while (backgroundEnd < _tiles.Count && _tiles[backgroundEnd].Group.Pinned &&
               !ReferenceEquals(_tiles[backgroundEnd].Group.App, RecycleBinEntry))
            backgroundEnd++;
        return (runningEnd, backgroundEnd);
    }

    private DropSlot? FindDropSlot(Point point, DropSection section)
    {
        double left = Canvas.GetLeft(Backdrop);
        double top = Canvas.GetTop(Backdrop);
        if (_closing || _tiles.Count == 0 || _restingIcons.Length != _tiles.Count + 1 ||
            point.Y < top || point.Y >= top + Backdrop.Height || point.X < left || point.X >= Canvas.GetLeft(SystemStrip))
            return null;

        var (first, end) = DropTileRange(section);
        int index = first;
        while (index < end)
        {
            var icon = _restingIcons[index + 1];
            if (point.X - left < icon.Left + icon.Size / 2)
                break;
            index++;
        }

        var previous = _restingIcons[index];
        double previousRight = previous.Left + previous.Size;
        double nextLeft = index + 1 < _restingIcons.Length ? _restingIcons[index + 1].Left :
            previousRight + DockIconLayout.Gap;
        return new DropSlot(section, index - first, left + (previousRight + nextLeft) / 2);
    }

    private void MoveDockTile(Tile tile, DropSlot slot)
    {
        var (first, end) = DropTileRange(slot.Section);
        var section = _tiles.GetRange(first, end - first).Select(item => item.Group.App).ToList();
        int from = section.FindIndex(app => ShellApps.SameId(app.Id, tile.Group.App.Id));
        if (from < 0)
            return;

        int destination = slot.Index - (from < slot.Index ? 1 : 0);
        if (destination == from)
            return;

        var moved = section[from];
        section.RemoveAt(from);
        section.Insert(destination, moved);
        if (slot.Section == DropSection.Running)
        {
            _runningTileOrder = section.Select((app, index) => (app.Id, index))
                .ToDictionary(entry => entry.Id, entry => entry.index, StringComparer.OrdinalIgnoreCase);
        }
        else
            SaveDropPins(section, background: slot.Section == DropSection.Background);
    }

    private bool PinDroppedFiles(string[] paths, int index)
    {
        var section = _pinned.Where(app => !app.Background).ToList();
        var visible = _tiles.Select(tile => tile.Group.App).ToArray();
        var inserted = new List<DockApp>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var copies = new List<string>();
        try
        {
            foreach (string path in paths)
            {
                var app = _apps.FromDroppedFile(path, visible);
                if (app is null || !seen.Add(app.Id) || _pinned.Any(pin => pin.Background && ShellApps.SameId(pin.Id, app.Id)))
                    continue;

                int previous = section.FindIndex(pin => ShellApps.SameId(pin.Id, app.Id));
                if (previous >= 0)
                {
                    app = section[previous];
                    section.RemoveAt(previous);
                    if (previous < index)
                        index--;
                }
                else if (ShellApps.IsShortcut(path))
                {
                    string copy = DockPins.CopyShortcut(path);
                    copies.Add(copy);
                    app = app with { LaunchItem = copy };
                }
                inserted.Add(app);
            }

            if (inserted.Count == 0)
                return false;

            section.InsertRange(index, inserted);
            if (!section.SequenceEqual(_pinned.Where(app => !app.Background)))
                SaveDropPins(section, background: false);
            return true;
        }
        finally
        {
            foreach (string copy in copies)
                if (!_pinned.Any(app => ShellApps.SameId(app.LaunchItem, copy)))
                    DockPins.DeleteShortcut(copy);
        }
    }

    private void SaveDropPins(List<DockApp> section, bool background)
    {
        var other = _pinned.Where(app => app.Background != background);
        SavePinned((background ? other.Concat(section) : section.Concat(other)).ToArray());
    }
}
