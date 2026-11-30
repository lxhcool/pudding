using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;

namespace Pudding;

internal partial class DockWindowPreview : Window
{
    private const double Gap = 6;
    private const double SurfacePadding = 18;
    private static Brush ThumbnailBackground => PuddingTheme.IsLight
        ? new SolidColorBrush(Color.FromRgb(236, 239, 245))
        : new SolidColorBrush(Color.FromRgb(17, 19, 22));
    private readonly FrameworkElement _anchor, _backdrop;
    private readonly ImageSource? _icon;
    private readonly Action<OpenWindow> _select;
    private readonly double _cardWidth;
    private readonly int _pageSize;
    private readonly List<PreviewCard> _cards = [];
    private IReadOnlyList<OpenWindow> _windows = [];
    private nint _handle;
    private int _pageIndex;
    private ScaleTransform? _motionScale;
    private TranslateTransform? _motionTranslate;
    private TimeSpan? _motionStarted;
    private bool _animating;
    private bool _closing;
    private bool _closed;
    private double _fromScale = 1;
    private double _fromOffset;
    private double _fromOpacity = 1;
    private byte _thumbnailOpacity = 255;
    private int PageCount => Math.Max(1, (_windows.Count + _pageSize - 1) / _pageSize);

    internal DockWindowPreview(Window owner, FrameworkElement anchor, FrameworkElement backdrop, ImageSource? icon, Action<OpenWindow> select)
    {
        InitializeComponent();
        Owner = owner;
        (_anchor, _backdrop, _icon, _select) = (anchor, backdrop, icon, select);
        var dpi = VisualTreeHelper.GetDpi(anchor);
        double width = NativeWindows.WorkArea().Width / dpi.DpiScaleX - SurfacePadding - 16;
        _cardWidth = Math.Clamp(width, 92, 170);
        _pageSize = Math.Clamp((int)((width + Gap) / (_cardWidth + Gap)), 1, 5);
        PreviewSurface.LayoutUpdated += (_, _) => PlaceThumbnails();
        SizeChanged += (_, _) => MoveToAnchor();
        ContentRendered += (_, _) =>
        {
            MoveToAnchor();
            StartOpenMotion();
            PlaceThumbnails();
        };
    }

    internal void CloseAnimated(bool immediate = false)
    {
        if (_closed)
            return;
        if (immediate || !IsVisible || !SystemParameters.ClientAreaAnimation)
        {
            StopMotion();
            Close();
            return;
        }
        if (_closing)
            return;

        _fromScale = _motionScale?.ScaleX ?? 1;
        _fromOffset = _motionTranslate?.Y ?? 0;
        _fromOpacity = PreviewSurface.Opacity;
        StopMotion();
        _closing = true;
        IsHitTestVisible = false;
        EnsureMotionTransform(_fromScale, _fromOffset);
        _motionStarted = null;
        _animating = true;
        CompositionTarget.Rendering += OnMotionFrame;
    }

    private void StartOpenMotion()
    {
        if (_closed || _closing || !SystemParameters.ClientAreaAnimation)
            return;

        StopMotion();
        EnsureMotionTransform(MenuBackdrop.OpenStartScale, MenuBackdrop.OpenOffsetUp);
        PreviewSurface.Opacity = 0;
        _thumbnailOpacity = 0;
        _motionStarted = null;
        _animating = true;
        CompositionTarget.Rendering += OnMotionFrame;
    }

    private void EnsureMotionTransform(double scale, double offsetY)
    {
        PreviewSurface.RenderTransformOrigin = new Point(0.5, 1);
        _motionScale = new ScaleTransform(scale, scale);
        _motionTranslate = new TranslateTransform(0, offsetY);
        var group = new TransformGroup();
        group.Children.Add(_motionScale);
        group.Children.Add(_motionTranslate);
        PreviewSurface.RenderTransform = group;
    }

    private void OnMotionFrame(object? sender, EventArgs e)
    {
        if (!_animating || _closed || e is not RenderingEventArgs frame)
            return;

        _motionStarted ??= frame.RenderingTime;
        double duration = _closing ? MenuBackdrop.CloseDurationMs : MenuBackdrop.OpenDurationMs;
        double progress = Math.Clamp((frame.RenderingTime - _motionStarted.Value).TotalMilliseconds / duration, 0, 1);
        if (progress >= 1)
        {
            if (_closing)
            {
                StopMotion();
                Close();
            }
            else
            {
                StopMotion();
                PreviewSurface.ClearValue(UIElement.RenderTransformProperty);
                PreviewSurface.ClearValue(UIElement.RenderTransformOriginProperty);
                PreviewSurface.ClearValue(UIElement.OpacityProperty);
                _thumbnailOpacity = 255;
                PlaceThumbnails();
            }
            return;
        }

        double scale, offset, opacity;
        if (_closing)
        {
            double eased = MenuBackdrop.EaseOutQuad(progress);
            scale = _fromScale + (MenuBackdrop.CloseEndScale - _fromScale) * eased;
            offset = _fromOffset + (MenuBackdrop.CloseOffsetUp - _fromOffset) * eased;
            opacity = _fromOpacity * (1 - eased);
        }
        else
        {
            double eased = MenuBackdrop.EaseOutCubic(progress);
            scale = MenuBackdrop.OpenStartScale + (1 - MenuBackdrop.OpenStartScale) * eased;
            offset = MenuBackdrop.OpenOffsetUp * (1 - eased);
            opacity = MenuBackdrop.EaseOutCubic(Math.Min(1, progress / 0.72));
        }

        if (_motionScale is not null)
        {
            _motionScale.ScaleX = scale;
            _motionScale.ScaleY = scale;
        }
        if (_motionTranslate is not null)
            _motionTranslate.Y = offset;
        PreviewSurface.Opacity = opacity;
        _thumbnailOpacity = (byte)Math.Clamp(Math.Round(opacity * 255), 0, 255);
        PlaceThumbnails();
    }

    private void StopMotion()
    {
        if (_animating)
        {
            CompositionTarget.Rendering -= OnMotionFrame;
            _animating = false;
        }
        _motionStarted = null;
        _motionScale = null;
        _motionTranslate = null;
    }

    internal void SetWindows(IReadOnlyList<OpenWindow> windows)
    {
        // Keep the cards in place when a foreground change only changes Z order.
        var byHandle = windows.ToDictionary(window => window.Handle);
        var next = new List<OpenWindow>(windows.Count);
        foreach (var window in _windows)
            if (byHandle.Remove(window.Handle, out var current))
                next.Add(current);
        next.AddRange(byHandle.Values);
        if (_windows.SequenceEqual(next))
            return;

        _windows = next;
        _pageIndex = Math.Min(_pageIndex, PageCount - 1);
        BuildPage();
        if (_handle == 0)
        {
            PreviewSurface.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            var dpi = VisualTreeHelper.GetDpi(_anchor);
            var size = PreviewSurface.DesiredSize;
            var (left, top) = PreviewPosition((int)Math.Ceiling(size.Width * dpi.DpiScaleX),
                (int)Math.Ceiling(size.Height * dpi.DpiScaleY));
            Left = left / dpi.DpiScaleX;
            Top = top / dpi.DpiScaleY;
        }
    }

    private void BuildPage()
    {
        ReleaseThumbnails();
        Cards.Children.Clear();
        int columns = Math.Min(_windows.Count, _pageSize);
        Cards.Width = columns * _cardWidth + Math.Max(0, columns - 1) * Gap;
        foreach (var window in _windows.Skip(_pageIndex * _pageSize).Take(_pageSize))
        {
            FrameworkElement fallback = _icon is not null
                ? new Image { Source = _icon, Width = 28, Height = 28 }
                : new TextBlock { Text = "暂无预览", Foreground = (Brush)FindResource("MutedBrush"), VerticalAlignment = VerticalAlignment.Center };
            fallback.HorizontalAlignment = HorizontalAlignment.Center;
            var slot = new Border { Height = 94, Background = ThumbnailBackground, Child = fallback };
            var title = new TextBlock
            {
                Text = window.Title, Foreground = (Brush)FindResource("TextBrush"), FontSize = 12,
                TextTrimming = TextTrimming.CharacterEllipsis, Margin = new Thickness(3, 5, 3, 2)
            };
            var content = new StackPanel();
            content.Children.Add(slot);
            content.Children.Add(title);
            var card = new Button { Width = _cardWidth, Content = content, ToolTip = window.Title };
            if (_cards.Count > 0)
                card.Margin = new Thickness(Gap, 0, 0, 0);
            card.SetResourceReference(StyleProperty, "PreviewCardStyle");
            AutomationProperties.SetName(card, window.Title);
            card.Click += (_, _) => _select(window);
            _cards.Add(new PreviewCard(window, slot, fallback));
            Cards.Children.Add(card);
        }

        PageControls.Visibility = PageCount > 1 ? Visibility.Visible : Visibility.Collapsed;
        PreviousPage.IsEnabled = _pageIndex > 0;
        NextPage.IsEnabled = _pageIndex + 1 < PageCount;
        PageLabel.Text = $"{_pageIndex + 1} / {PageCount}";
        if (IsVisible)
            Dispatcher.InvokeAsync(PlaceThumbnails, DispatcherPriority.Loaded);
    }

    private void OnPreviousPage(object sender, RoutedEventArgs e) => TurnPage(-1);
    private void OnNextPage(object sender, RoutedEventArgs e) => TurnPage(1);

    protected override void OnPreviewMouseWheel(MouseWheelEventArgs e)
    {
        base.OnPreviewMouseWheel(e);
        if (PageCount > 1)
        {
            TurnPage(e.Delta < 0 ? 1 : -1);
            e.Handled = true;
        }
    }

    private void TurnPage(int step)
    {
        int next = Math.Clamp(_pageIndex + step, 0, PageCount - 1);
        if (_pageIndex == next)
            return;
        _pageIndex = next;
        BuildPage();
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        _handle = new WindowInteropHelper(this).Handle;
        const int extendedStyle = -20;
        const int noActivateToolWindow = 0x08000080;
        SetWindowLongW(_handle, extendedStyle, GetWindowLongW(_handle, extendedStyle) | noActivateToolWindow);
        int corner = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(_handle, 33, in corner, sizeof(int));
    }

    private (int Left, int Top) PreviewPosition(int width, int height)
    {
        var dpi = VisualTreeHelper.GetDpi(_anchor);
        var anchor = _anchor.PointToScreen(new Point(_anchor.ActualWidth / 2, 0));
        double backdropTop = _backdrop.PointToScreen(new Point()).Y;
        var work = NativeWindows.WorkArea();
        int edge = (int)Math.Ceiling(8 * dpi.DpiScaleX);
        int left = Math.Clamp((int)Math.Round(anchor.X - width / 2.0), work.Left + edge,
            Math.Max(work.Left + edge, work.Right - width - edge));
        int top = Math.Max(work.Top + edge, (int)Math.Floor(backdropTop - height - DockWindow.DockPopupGap * dpi.DpiScaleY));
        return (left, top);
    }

    private void MoveToAnchor()
    {
        if (_handle == 0 || !IsVisible || PresentationSource.FromVisual(_anchor) is null ||
            !NativeWindows.GetWindowRect(_handle, out var rect))
            return;

        var (left, top) = PreviewPosition(rect.Width, rect.Height);
        if (left != rect.Left || top != rect.Top)
            NativeWindows.TryMoveWindow(_handle, left, top);
    }

    private void PlaceThumbnails()
    {
        ScreenPoint origin = default;
        if (_handle == 0 || !IsVisible || !ClientToScreen(_handle, ref origin))
            return;

        foreach (var card in _cards)
        {
            var slot = card.Slot;
            if (slot.ActualWidth <= 0 || slot.ActualHeight <= 0 || PresentationSource.FromVisual(slot) is null)
                continue;

            if (!card.TriedRegistration)
            {
                card.TriedRegistration = true;
                card.Thumbnail = WindowThumbnail.Register(_handle, card.Window);
            }
            if (card.Thumbnail is not { } thumbnail)
                continue;

            Point start = slot.PointToScreen(new Point());
            Point end = slot.PointToScreen(new Point(slot.ActualWidth, slot.ActualHeight));
            var bounds = new NativeWindows.ScreenRect
            {
                Left = (int)Math.Round(start.X) - origin.X, Top = (int)Math.Round(start.Y) - origin.Y,
                Right = (int)Math.Round(end.X) - origin.X, Bottom = (int)Math.Round(end.Y) - origin.Y
            };
            if (thumbnail.Place(bounds, _thumbnailOpacity))
                card.Fallback.Visibility = Visibility.Hidden;
            else
            {
                thumbnail.Dispose();
                card.Thumbnail = null;
                card.Fallback.Visibility = Visibility.Visible;
            }
        }
    }

    private void ReleaseThumbnails()
    {
        foreach (var card in _cards)
            card.Thumbnail?.Dispose();
        _cards.Clear();
    }

    protected override void OnClosed(EventArgs e)
    {
        _closed = true;
        StopMotion();
        ReleaseThumbnails();
        _handle = 0;
        base.OnClosed(e);
    }

    private sealed class PreviewCard(OpenWindow window, FrameworkElement slot, FrameworkElement fallback)
    {
        internal OpenWindow Window { get; } = window;
        internal FrameworkElement Slot { get; } = slot;
        internal FrameworkElement Fallback { get; } = fallback;
        internal bool TriedRegistration;
        internal WindowThumbnail? Thumbnail;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ScreenPoint { internal int X, Y; }

    [DllImport("user32.dll")] private static extern bool ClientToScreen(nint window, ref ScreenPoint point);
    [DllImport("user32.dll")] private static extern int GetWindowLongW(nint window, int index);
    [DllImport("user32.dll")] private static extern int SetWindowLongW(nint window, int index, int data);
    [DllImport("dwmapi.dll")] private static extern int DwmSetWindowAttribute(nint window, int attribute, in int value, int size);
}
