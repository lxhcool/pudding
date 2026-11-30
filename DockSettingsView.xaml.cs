using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Pudding;

internal enum DockSettingsSection { Appearance, Pins }

internal partial class DockSettingsView : UserControl
{
    private const double PreviewScale = 0.76;
    private readonly ShellApps _apps;
    private readonly DockAppearanceFile _appearance;
    private readonly Action _applyAppearance;
    private readonly Action<IReadOnlyList<DockApp>> _savePins;
    private readonly DispatcherTimer _saveTimer;
    private IReadOnlyList<AppRow> _pinned = [];
    private IReadOnlyList<DockApp> _backgroundApps = [];
    private DockControls? _pending;
    private bool _syncing = true;
    private double _previewPointer = double.PositiveInfinity;

    internal DockSettingsView(ShellApps apps, IReadOnlyList<DockApp> pins, DockAppearanceFile appearance,
        Action applyAppearance, Action<IReadOnlyList<DockApp>> savePins)
    {
        _apps = apps;
        _appearance = appearance;
        _applyAppearance = applyAppearance;
        _savePins = savePins;
        _saveTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(350) };
        _saveTimer.Tick += (_, _) => SaveAppearance();

        InitializeComponent();
        SetSliders(_appearance.Current.Controls);
        RefreshPinned(pins);
        AppearancePage.IsVisibleChanged += (_, args) =>
        {
            if (args.NewValue is true)
                return;

            if (_pending is not null)
                SaveAppearance();
            else
                _applyAppearance();
        };
        Unloaded += (_, _) => SaveAppearance();
    }

    internal bool IsAppearanceVisible => AppearancePage.IsVisible;

    internal void SetSection(DockSettingsSection section)
    {
        bool showPins = section == DockSettingsSection.Pins;
        AppearancePage.Visibility = showPins ? Visibility.Collapsed : Visibility.Visible;
        PinsPage.Visibility = showPins ? Visibility.Visible : Visibility.Collapsed;
        if (showPins)
        {
            _backgroundApps = _apps.BackgroundApps();
            RefreshAvailable();
        }
    }

    internal void RefreshAppearance()
    {
        if (_pending is null)
            SetSliders(_appearance.Current.Controls);
    }

    private void SetSliders(DockControls controls)
    {
        _syncing = true;
        IconSizeSlider.Value = controls.IconSize;
        HoverSlider.Value = Math.Round((controls.HoverScale - 1) * 100);
        GapSlider.Value = controls.BottomGap;
        _syncing = false;
        UpdatePreview(controls);
    }

    private void AppearanceChanged(object sender, RoutedPropertyChangedEventArgs<double> args)
    {
        if (!_syncing)
            QueueAppearanceSave(new DockControls(IconSizeSlider.Value, 1 + HoverSlider.Value / 100, GapSlider.Value));
    }

    private void ResetAppearance(object sender, RoutedEventArgs args)
    {
        var defaults = _appearance.DefaultControls;
        SetSliders(defaults);
        QueueAppearanceSave(defaults);
    }

    private void QueueAppearanceSave(DockControls controls)
    {
        _pending = controls;
        _appearance.Preview(controls);
        _applyAppearance();
        UpdatePreview(controls);
        SetStatus("正在保存…");
        _saveTimer.Stop();
        _saveTimer.Start();
    }

    private void SaveAppearance()
    {
        _saveTimer.Stop();
        if (_pending is not { } controls)
            return;

        _pending = null;
        try
        {
            _appearance.Save(controls);
            if (!IsAppearanceVisible)
                _applyAppearance();
            SetStatus("已保存");
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            _appearance.Preview(null);
            RefreshAppearance();
            _applyAppearance();
            SetStatus("无法保存外观设置，已恢复上次保存的值。", error: true);
        }
    }

    private void UpdatePreview(DockControls controls)
    {
        IconReadout.Text = $"{controls.IconSize:0} px";
        HoverReadout.Text = $"+{(controls.HoverScale - 1) * 100:0}%";
        GapReadout.Text = $"{controls.BottomGap:0} px";
        var layout = PreviewLayout;
        PreviewStage.Width = layout.Width * PreviewScale;
        PreviewStage.Height = layout.Height * PreviewScale;
        PreviewStage.Margin = new Thickness(0, 0, 0, Math.Max(8, controls.BottomGap * PreviewScale));
        PreviewDock.CornerRadius = new CornerRadius(layout.Appearance.CornerRadius * PreviewScale);
        LayoutPreviewIcons();
    }

    private DockIconLayout PreviewLayout => new(_appearance.Current, Math.Max(1, PreviewIcons.Children.Count), 1);

    private void SetPreviewIcons()
    {
        PreviewIcons.Children.Clear();
        var start = new System.Windows.Shapes.Path
        {
            Data = DockMenuIcons.Start,
            Fill = new SolidColorBrush(Color.FromRgb(96, 165, 250)),
            Stretch = Stretch.Uniform
        };
        PreviewIcons.Children.Add(start);
        PreviewIcons.Children.Add(new Image { Source = PuddingIconArtwork.Source, Stretch = Stretch.Uniform });
        foreach (var icon in _pinned.Take(5).Select(row => row.Icon).OfType<ImageSource>())
        {
            PreviewIcons.Children.Add(new Image { Source = icon, Stretch = Stretch.Uniform });
        }
    }

    private void LayoutPreviewIcons()
    {
        if (PreviewIcons.Children.Count == 0)
            return;

        var layout = PreviewLayout;
        var scales = new double[layout.Count];
        for (int i = 0; i < scales.Length; i++)
            scales[i] = layout.TargetScale(i, _previewPointer / PreviewScale);

        var positions = new DockIconPlacement[layout.Count];
        layout.Arrange(scales, positions);
        for (int i = 0; i < positions.Length; i++)
        {
            var icon = (FrameworkElement)PreviewIcons.Children[i];
            var position = positions[i];
            icon.Width = icon.Height = position.Size * PreviewScale;
            Canvas.SetLeft(icon, position.Left * PreviewScale);
            Canvas.SetTop(icon, position.Top * PreviewScale);
        }
    }

    private void MovePreviewPointer(object sender, MouseEventArgs args)
    {
        _previewPointer = args.GetPosition(PreviewStage).X;
        LayoutPreviewIcons();
    }

    private void LeavePreview(object sender, MouseEventArgs args)
    {
        _previewPointer = double.PositiveInfinity;
        LayoutPreviewIcons();
    }

    internal void Flush() => SaveAppearance();

    internal void RefreshPinned(IReadOnlyList<DockApp> pins)
    {
        string? selected = (PinnedApps.SelectedItem as AppRow)?.App.Id;
        _pinned = pins.Select(app => new AppRow(app, _apps)).ToArray();
        PinnedApps.ItemsSource = _pinned;
        PinnedApps.SelectedItem = _pinned.FirstOrDefault(row => ShellApps.SameId(row.App.Id, selected));
        PinnedCount.Text = $"{_pinned.Count} 个";
        EmptyPins.Visibility = _pinned.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        RefreshAvailable();
        SetPreviewIcons();
        UpdatePreview(_appearance.Current.Controls);
    }

    private void FilterApps(object sender, TextChangedEventArgs args)
    {
        ClearSearchButton.Visibility = string.IsNullOrEmpty(AppSearch.Text) ? Visibility.Collapsed : Visibility.Visible;
        RefreshAvailable();
    }

    private void ClearSearch(object sender, RoutedEventArgs args)
    {
        AppSearch.Text = string.Empty;
        AppSearch.Focus();
    }

    private void RefreshAvailable()
    {
        if (AvailableApps is null)
            return;
        string query = AppSearch.Text.Trim();
        string? selected = (AvailableApps.SelectedItem as AppRow)?.App.Id;
        var pinnedIds = _pinned.Select(row => row.App.Id).ToHashSet(StringComparer.OrdinalIgnoreCase);
        var rows = _apps.Catalog.Concat(_backgroundApps)
            .DistinctBy(app => app.Id, StringComparer.OrdinalIgnoreCase)
            .Where(app => !pinnedIds.Contains(app.Id) && app.Name.Contains(query, StringComparison.CurrentCultureIgnoreCase))
            .Select(app => new AppRow(app, _apps))
            .ToArray();
        AvailableApps.ItemsSource = rows;
        AvailableApps.SelectedItem = rows.FirstOrDefault(row => ShellApps.SameId(row.App.Id, selected));
        EmptyApps.Text = query.Length > 0 ? "没有匹配的应用" : "没有可添加的应用";
        EmptyApps.Visibility = rows.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
        UpdateButtons();
    }

    private void SelectionChanged(object sender, SelectionChangedEventArgs args) => UpdateButtons();

    private void UpdateButtons()
    {
        if (PinButton is null)
            return;
        int index = PinnedApps.SelectedIndex;
        UpButton.IsEnabled = index > 0;
        DownButton.IsEnabled = index >= 0 && index < _pinned.Count - 1;
        RemoveButton.IsEnabled = index >= 0;
        PinButton.IsEnabled = AvailableApps.SelectedItem is AppRow;
    }

    private void AddPin(object sender, RoutedEventArgs args)
    {
        if (AvailableApps.SelectedItem is AppRow row)
            ChangePins([.. _pinned.Select(item => item.App), row.App], row.App.Id);
    }

    private void AddOnDoubleClick(object sender, MouseButtonEventArgs args)
    {
        if (args.OriginalSource is DependencyObject source &&
            ItemsControl.ContainerFromElement(AvailableApps, source) is ListBoxItem)
            AddPin(sender, args);
    }

    private void RemovePin(object sender, RoutedEventArgs args)
    {
        if (PinnedApps.SelectedItem is AppRow row)
            ChangePins(_pinned.Where(item => item != row).Select(item => item.App).ToArray());
    }

    private void MovePinUp(object sender, RoutedEventArgs args) => MovePin(-1);
    private void MovePinDown(object sender, RoutedEventArgs args) => MovePin(1);

    private void MovePin(int direction)
    {
        int index = PinnedApps.SelectedIndex;
        int destination = index + direction;
        if (index < 0 || destination < 0 || destination >= _pinned.Count)
            return;
        var updated = _pinned.Select(row => row.App).ToArray();
        (updated[index], updated[destination]) = (updated[destination], updated[index]);
        ChangePins(updated, updated[destination].Id);
    }

    private void ChangePins(IReadOnlyList<DockApp> pins, string? selectId = null)
    {
        try
        {
            _savePins(pins);
            if (_pinned.FirstOrDefault(row => ShellApps.SameId(row.App.Id, selectId)) is { } selected)
            {
                PinnedApps.SelectedItem = selected;
                PinnedApps.ScrollIntoView(selected);
            }
            SetStatus("已保存");
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            SetStatus("无法保存固定应用，请重试。", error: true);
        }
    }

    private void SetStatus(string text, bool error = false)
    {
        var brush = error ? (Brush)FindResource("ShellDanger") : (Brush)FindResource("ShellQuiet");
        SaveStatus.Text = text;
        SaveStatus.Visibility = Visibility.Visible;
        SaveStatus.Foreground = brush;
        PinsSaveStatus.Text = text;
        PinsSaveStatus.Visibility = Visibility.Visible;
        PinsSaveStatus.Foreground = brush;
    }

    private sealed record AppRow(DockApp App, ShellApps Apps)
    {
        public string Name => App.Name;
        public ImageSource? Icon => Apps.Icon(App);
    }
}
