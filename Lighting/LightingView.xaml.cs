using System.IO;
using System.Net.Http;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace Pudding.Lighting;

internal partial class LightingView : UserControl, IDisposable
{
    private readonly LightingSession _session;
    private IMijiaClient _client => _session.Client;
    private IReadOnlyList<LightDevice> _devices => _session.Devices;
    private LightSnapshot? _snapshot;
    private CancellationTokenSource? _loggingIn;
    private bool _rendering = true, _dragging, _disposed, _keyboardEditing, _hexDirty;
    private Slider? _sliderDragging;
    private string _tab = "color";
    private double _saturation = 0.65, _value = 1;
    private readonly DispatcherTimer _liveTimer, _hexTimer;
    private readonly Dictionary<string, object> _liveValues = new();
    internal event Action<LightSnapshot?>? StateChanged;
    internal event Action<LightSnapshot?>? PreviewChanged;
    internal bool HasActiveDraft => IsEditing;
    internal LightSnapshot? Snapshot => _snapshot;
    internal bool IsBusy => _loggingIn is not null || (_session.IsReading && _session.Snapshot is null);
    private bool IsEditing => _dragging || _sliderDragging is not null || _keyboardEditing || (_hexDirty && HexInput.IsKeyboardFocusWithin);

    public LightingView() : this(LightingSession.Shared) { }
    internal LightingView(LightingSession session)
    {
        _session = session;
        InitializeComponent();
        _liveTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(120) };
        _liveTimer.Tick += (_, _) => FlushLive();
        _hexTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(250) };
        _hexTimer.Tick += async (_, _) => { _hexTimer.Stop(); await CommitHexAsync(); };
        foreach (var (name, hex) in new[] { ("珊瑚", "#FF726F"), ("暖橙", "#FFB566"), ("奶黄", "#FFE8A3"), ("薄荷", "#A0E9BA"), ("晴蓝", "#7CB9FF"), ("薰衣草", "#BAA1FF"), ("樱粉", "#F2A3D6") })
        {
            LightingColor.TryHex(hex, out var color);
            var button = new Button { Width = 27, Height = 27, Padding = new Thickness(3), Background = Brushes.Transparent, Style = (Style)Resources["LightButton"], ToolTip = name, Tag = color };
            button.Content = new System.Windows.Shapes.Ellipse { Width = 17, Height = 17, Fill = new SolidColorBrush(color) };
            System.Windows.Automation.AutomationProperties.SetName(button, "灯光颜色：" + name);
            button.Click += async (_, _) => { PreviewColor(color); await WriteAsync("color", Math.Max(1, LightingColor.ToRgb(color))); };
            ColorPresets.Children.Add(button);
        }
        _rendering = false;
        InitializeRecipes();
        UpdateTabs();
        _session.Changed += SessionChanged;
        if (_session.Snapshot is { } snapshot) Render(snapshot);
    }

    internal async Task RefreshAsync(bool force = false)
    {
        if (_disposed || _loggingIn is not null || IsEditing) return;
        await _session.EnsureConnectedAsync(force);
        SessionChanged();
    }

    internal async Task PollStateAsync()
    {
        if (_disposed || _loggingIn is not null || IsEditing) return;
        await _session.PollStateAsync();
    }

    internal string ConnectionLabel(string deviceId) => _client.ConnectionDescription(deviceId);

    private void SessionChanged()
    {
        if (_disposed) return;
        if (!Dispatcher.CheckAccess()) { Dispatcher.BeginInvoke(SessionChanged); return; }
        if (_session.Snapshot is { } snapshot)
        {
            if (!IsEditing) Render(snapshot);
            else { _snapshot = snapshot; StateChanged?.Invoke(snapshot); }
        }
        if (_session.Error is { } error) ShowError(error);
        else if (_session.ActiveRecipeName is { } name) SetMessage($"正在播放 · {name}");
        else if (_session.IsWriting) SetMessage("正在后台同步…");
        else if (_session.IsReading) SetMessage(_snapshot is null ? "正在连接灯具…" : "正在后台刷新…");
        else if (_snapshot is not null) SetMessage("已连接 · 实时同步");
    }

    private void Render(LightSnapshot snapshot)
    {
        if (_disposed) return;
        if (_snapshot is null)
            _tab = snapshot.Number("mode") is > 0 ? "scene" : snapshot.Number("current-color-mode") == 2 ? "white" : "color";
        _snapshot = snapshot;
        _rendering = true;
        try
        {
            ConnectPanel.Visibility = Visibility.Collapsed;
            QrSurface.Visibility = Visibility.Collapsed;
            DevicePanel.Visibility = Visibility.Visible;
            DeviceName.Text = snapshot.Device.Model == "xiaomi.light.bed3" ? "米家床头灯 3" : snapshot.Device.Name;
            DevicePicker.ToolTip = snapshot.Device.Name;
            DeviceChevron.Visibility = _devices.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
            bool readable = snapshot.Power.HasValue;
            string path = _client.ConnectionDescription(snapshot.Device.Id);
            DeviceState.Text = !readable ? "暂时无法读取 · 点击刷新" : (snapshot.Power == true ? "已开启 · " : "已关闭 · ") + path;
            OnlineDot.Fill = new SolidColorBrush(!readable ? Color.FromRgb(245, 158, 11) : snapshot.Power == true ? Color.FromRgb(52, 211, 153) : Color.FromRgb(109, 109, 121));
            PowerSwitch.IsChecked = snapshot.Power == true;
            PowerSwitch.IsEnabled = snapshot.CanWrite("on") && readable;
            SetSlider(BrightnessSlider, snapshot, "brightness");
            SetSlider(TemperatureSlider, snapshot, "color-temperature");
            BrightnessValue.Text = snapshot.Number("brightness") is int brightness ? $"{brightness}%" : "—";
            TemperatureValue.Text = snapshot.Number("color-temperature") is int temperature ? $"{temperature} K" : "—";
            if (snapshot.Number("color") is int rgb) PreviewColor(LightingColor.FromRgb(rgb));
            ColorTab.IsEnabled = snapshot.CanWrite("color");
            WhiteTab.IsEnabled = snapshot.CanWrite("color-temperature");
            SceneTab.IsEnabled = snapshot.CanWrite("mode") && snapshot.Properties["mode"].Choices.Count > 0;
            if ((_tab == "color" && !ColorTab.IsEnabled) || (_tab == "white" && !WhiteTab.IsEnabled) || (_tab == "scene" && !SceneTab.IsEnabled))
                _tab = ColorTab.IsEnabled ? "color" : WhiteTab.IsEnabled ? "white" : "scene";
            RefreshFactoryScenes(snapshot);
            ColorPanel.IsEnabled = snapshot.CanWrite("color") && readable;
            WhitePanel.IsEnabled = snapshot.CanWrite("color-temperature") && readable;
            ScenePanel.IsEnabled = SceneTab.IsEnabled && readable;
            UpdateTabs();
            UpdateRecipeState();
            SetMessage(readable ? "已连接 · 实时同步" : "灯具暂时无响应，请确认已通电联网。", !readable);
            StateChanged?.Invoke(snapshot);
        }
        finally { _rendering = false; }
    }
    private static void SetSlider(Slider slider, LightSnapshot snapshot, string name)
    {
        slider.IsEnabled = snapshot.CanWrite(name) && snapshot.Number(name).HasValue;
        if (snapshot.Properties.TryGetValue(name, out var prop)) { slider.Minimum = prop.Minimum; slider.Maximum = prop.Maximum; slider.TickFrequency = Math.Max(1, prop.Step); }
        if (snapshot.Number(name) is int value) slider.Value = value;
    }

    internal async Task ToggleAsync(bool on) => await WriteAsync("on", on);
    private async Task WriteAsync(string property, object value)
    {
        if (_rendering || _snapshot is null || _disposed) return;
        if (property == "color") { _hexTimer.Stop(); _hexDirty = false; }
        await _session.SetAsync(property, value);
    }
    private void QueueLive(string property, object value)
    {
        if (_rendering || _disposed || _snapshot is null) return;
        _liveValues[property] = value;
        var values = new Dictionary<string, JsonElement>((_session.Snapshot ?? _snapshot).Values)
        { [property] = JsonSerializer.SerializeToElement(value) };
        if (property is "color" or "color-temperature")
        {
            values["current-color-mode"] = JsonSerializer.SerializeToElement(property == "color" ? 1 : 2);
            if (values.ContainsKey("mode")) values["mode"] = JsonSerializer.SerializeToElement(0);
        }
        PreviewChanged?.Invoke(_snapshot with { Values = values });
        _liveTimer.Start();
    }
    private void FlushLive()
    {
        _liveTimer.Stop();
        var latest = _liveValues.ToArray();
        _liveValues.Clear();
        foreach (var (property, value) in latest) _ = WriteAsync(property, value);
    }
    private void BeginLiveInteraction()
    {
        _session.BeginInteraction(this);
        if (_hexTimer.IsEnabled) { _hexTimer.Stop(); _ = CommitHexAsync(); }
    }
    private void ShowLogin()
    {
        _snapshot = null;
        ConnectPanel.Visibility = Visibility.Visible;
        DevicePanel.Visibility = Visibility.Collapsed;
        LoginButton.Content = "连接米家";
        LoginButton.IsEnabled = true;
        SetMessage("用米家 App 扫码即可连接。无需输入密码。");
        StateChanged?.Invoke(null);
    }
    private async void LoginClicked(object sender, RoutedEventArgs e)
    {
        if (_disposed || IsBusy) return;
        _loggingIn = new CancellationTokenSource(TimeSpan.FromSeconds(150));
        var login = _loggingIn;
        LoginButton.IsEnabled = false;
        RetryButton.Visibility = Visibility.Collapsed;
        SetMessage("正在获取二维码…");
        try
        {
            var qr = await _client.BeginLoginAsync(login.Token);
            var image = new BitmapImage(); image.BeginInit(); image.CacheOption = BitmapCacheOption.OnLoad;
            using (var stream = new MemoryStream(qr.Image)) { image.StreamSource = stream; image.EndInit(); image.Freeze(); }
            QrImage.Source = image;
            QrSurface.Visibility = Visibility.Visible;
            LoginButton.Content = "等待扫码确认";
            SetMessage("米家 App → 右上角 + → 扫一扫，在手机上确认登录。");
            await _client.CompleteLoginAsync(qr, login.Token);
            await _session.EnsureConnectedAsync(true);
            SessionChanged();
        }
        catch (OperationCanceledException) { SetMessage("二维码已过期，请重新获取。", true); }
        catch (Exception error) when (Handled(error)) { ShowError(error); }
        finally { _loggingIn = null; login.Dispose(); if (!_disposed) { LoginButton.IsEnabled = true; LoginButton.Content = "重新获取二维码"; } }
    }
    private void ShowError(Exception error)
    {
        if (_disposed) return;
        if (error is MijiaLoginRequiredException) ShowLogin();
        SetMessage(error switch
        {
            MijiaLoginRequiredException => error.Message,
            OperationCanceledException => "连接超时，请稍后刷新重试。",
            HttpRequestException => "暂时无法连接米家，请检查网络后重试。",
            InvalidOperationException or ArgumentException => error.Message,
            _ => "暂时无法读取灯具，请刷新重试。"
        }, true);
    }
    private static bool Handled(Exception e) => e is HttpRequestException or IOException or JsonException or InvalidOperationException or ArgumentException or MijiaLoginRequiredException or System.ComponentModel.Win32Exception;
    private void SetMessage(string text, bool retry = false) { Message.Text = text; RetryButton.Visibility = retry ? Visibility.Visible : Visibility.Collapsed; }
    private async void RetryClicked(object sender, RoutedEventArgs e) => await RefreshAsync(true);
    private async void TogglePower(object sender, RoutedEventArgs e) { bool on = PowerSwitch.IsChecked == true; PowerSwitch.IsChecked = _snapshot?.Power == true; await WriteAsync("on", on); }
    private void ChooseDevice(object sender, RoutedEventArgs e)
    {
        if (_devices.Count < 2 || IsBusy || _session.IsWriting) return;
        var menu = new DockMenu { Style = (Style)FindResource("DockMenuStyle") };
        foreach (var device in _devices)
        {
            var item = new MenuItem { Header = device.Name, IsCheckable = true, IsChecked = device.Id == _snapshot?.Device.Id };
            item.Click += async (_, _) =>
            {
                await _session.SelectAsync(device.Id);
                SessionChanged();
            };
            menu.Items.Add(item);
        }
        menu.PlacementTarget = DevicePicker; menu.IsOpen = true;
    }
    private void ChangeTab(object sender, RoutedEventArgs e)
    {
        if (_hexTimer.IsEnabled) { _hexTimer.Stop(); _ = CommitHexAsync(); }
        if (sender is Button { Tag: string tab }) { _tab = tab; UpdateTabs(); }
    }
    private void UpdateTabs()
    {
        ColorPanel.Visibility = _tab == "color" ? Visibility.Visible : Visibility.Collapsed;
        WhitePanel.Visibility = _tab == "white" ? Visibility.Visible : Visibility.Collapsed;
        ScenePanel.Visibility = _tab == "scene" ? Visibility.Visible : Visibility.Collapsed;
        CustomPanel.Visibility = _tab == "custom" ? Visibility.Visible : Visibility.Collapsed;
        foreach (var (tab, button) in new[] { ("color", ColorTab), ("white", WhiteTab), ("scene", SceneTab), ("custom", RecipesTab) })
        { button.Background = tab == _tab ? new SolidColorBrush(Color.FromArgb(28, 255, 255, 255)) : Brushes.Transparent; button.Foreground = (Brush)FindResource(tab == _tab ? "TextBrush" : "LightingMuted"); }
    }
    private void PreviewColor(Color color)
    {
        bool rendering = _rendering; _rendering = true;
        try { var hsv = LightingColor.ToHsv(color); HueSlider.Value = hsv.Hue; _saturation = hsv.Saturation; _value = hsv.Value; UpdateColorPreview(); }
        finally { _rendering = rendering; }
    }
    private Color DraftColor => LightingColor.FromHsv(HueSlider.Value, _saturation, _value);
    private void UpdateColorPreview()
    {
        if (HueSurface is null) return;
        HueSurface.Background = new SolidColorBrush(LightingColor.FromHsv(HueSlider.Value, 1, 1));
        ColorSample.Fill = new SolidColorBrush(DraftColor);
        bool rendering = _rendering; _rendering = true;
        try { HexInput.Text = $"#{LightingColor.ToRgb(DraftColor):X6}"; }
        finally { _rendering = rendering; }
        Canvas.SetLeft(ColorCursor, _saturation * Math.Max(1, ColorPlane.ActualWidth - 12));
        Canvas.SetTop(ColorCursor, (1 - _value) * Math.Max(1, ColorPlane.ActualHeight - 12));
    }
    private void ColorPlaneSizeChanged(object sender, SizeChangedEventArgs e) => UpdateColorPreview();
    private void HueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    { if (!_rendering) { UpdateColorPreview(); QueueLive("color", Math.Max(1, LightingColor.ToRgb(DraftColor))); } }
    private void SetColorPoint(MouseEventArgs e)
    {
        var point = e.GetPosition(ColorPlane);
        _saturation = Math.Clamp(point.X / Math.Max(1, ColorPlane.ActualWidth), 0, 1);
        _value = 1 - Math.Clamp(point.Y / Math.Max(1, ColorPlane.ActualHeight), 0, 1);
        UpdateColorPreview();
        QueueLive("color", Math.Max(1, LightingColor.ToRgb(DraftColor)));
    }
    private void StartColor(object sender, MouseButtonEventArgs e) { _dragging = true; BeginLiveInteraction(); ColorPlane.CaptureMouse(); SetColorPoint(e); e.Handled = true; }
    private void MoveColor(object sender, MouseEventArgs e) { if (_dragging && e.LeftButton == MouseButtonState.Pressed) SetColorPoint(e); }
    private void ColorCaptureLost(object sender, MouseEventArgs e)
    { if (_dragging) { _dragging = false; FlushLive(); _ = _session.EndInteractionAsync(this); } }
    private async void FinishColor(object sender, MouseButtonEventArgs e)
    { if (!_dragging) return; SetColorPoint(e); _dragging = false; ColorPlane.ReleaseMouseCapture(); e.Handled = true; FlushLive(); await _session.EndInteractionAsync(this); }
    private async void ColorKeyUp(object sender, KeyEventArgs e)
    { if (AdjustmentKey(e.Key)) { _keyboardEditing = false; FlushLive(); await _session.EndInteractionAsync(this); } }
    private async void HexKeyDown(object sender, KeyEventArgs e) { if (e.Key == Key.Enter) { e.Handled = true; await CommitHexAsync(); } }
    private async Task CommitHexAsync()
    {
        _hexTimer.Stop();
        if (!LightingColor.TryHex(HexInput.Text, out var color)) { SetMessage("请输入 6 位 HEX 颜色，例如 #A8BFFF。", true); return; }
        _hexDirty = false;
        PreviewColor(color); await WriteAsync("color", Math.Max(1, LightingColor.ToRgb(color)));
    }
    private void HexTextChanged(object sender, TextChangedEventArgs e)
    {
        if (_rendering) return;
        _hexDirty = true; _hexTimer.Stop();
        if (LightingColor.TryHex(HexInput.Text, out var color))
        {
            ColorSample.Fill = new SolidColorBrush(color);
            _hexTimer.Start();
        }
    }
    private void BrightnessChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    { if (!_rendering && BrightnessValue is not null) { BrightnessValue.Text = $"{e.NewValue:0}%"; QueueLive("brightness", (int)Math.Round(e.NewValue)); } }
    private void TemperatureChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    { if (!_rendering && TemperatureValue is not null) { TemperatureValue.Text = $"{e.NewValue:0} K"; QueueLive("color-temperature", (int)Math.Round(e.NewValue)); } }
    private void BeginSliderDrag(object sender, MouseButtonEventArgs e)
    {
        if (sender is not Slider slider) return;
        _sliderDragging = slider;
        BeginLiveInteraction();
        slider.Focus(); slider.CaptureMouse();
        SetSliderPoint(slider, e);
        e.Handled = true;
    }
    private void MoveSliderDrag(object sender, MouseEventArgs e)
    {
        if (sender is Slider slider && ReferenceEquals(slider, _sliderDragging) && e.LeftButton == MouseButtonState.Pressed)
        { SetSliderPoint(slider, e); e.Handled = true; }
    }
    private static void SetSliderPoint(Slider slider, MouseEventArgs e)
    {
        // The template has 7px track margins and a 14px thumb. Use the
        // thumb's centre travel so grabbing it does not jump to another value.
        const double inset = 14;
        double fraction = Math.Clamp((e.GetPosition(slider).X - inset) / Math.Max(1, slider.ActualWidth - inset * 2), 0, 1);
        double value = slider.Minimum + fraction * (slider.Maximum - slider.Minimum);
        if (slider.IsSnapToTickEnabled) value = slider.Minimum + Math.Round((value - slider.Minimum) / slider.TickFrequency) * slider.TickFrequency;
        slider.Value = Math.Clamp(value, slider.Minimum, slider.Maximum);
    }
    private async void FinishSliderDrag(object sender, MouseButtonEventArgs e)
    {
        if (sender is not Slider slider || !ReferenceEquals(slider, _sliderDragging)) return;
        SetSliderPoint(slider, e);
        _sliderDragging = null;
        slider.ReleaseMouseCapture();
        e.Handled = true;
        FlushLive();
        await _session.EndInteractionAsync(this);
    }
    private void SliderCaptureLost(object sender, MouseEventArgs e)
    { if (ReferenceEquals(sender, _sliderDragging)) { _sliderDragging = null; FlushLive(); _ = _session.EndInteractionAsync(this); } }
    private void SliderKeyDown(object sender, KeyEventArgs e) { if (AdjustmentKey(e.Key)) { _keyboardEditing = true; BeginLiveInteraction(); } }
    private async void BrightnessKeyUp(object sender, KeyEventArgs e) { if (AdjustmentKey(e.Key)) { _keyboardEditing = false; FlushLive(); await _session.EndInteractionAsync(this); } }
    private async void TemperatureKeyUp(object sender, KeyEventArgs e) { if (AdjustmentKey(e.Key)) { _keyboardEditing = false; FlushLive(); await _session.EndInteractionAsync(this); } }
    private async void TemperaturePreset(object sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: string text } && int.TryParse(text, out int value) && _snapshot?.Properties.TryGetValue("color-temperature", out var prop) == true)
            await WriteAsync("color-temperature", Math.Clamp(value, prop.Minimum, prop.Maximum));
    }
    private static bool AdjustmentKey(Key key) => key is Key.Left or Key.Right or Key.Up or Key.Down or Key.Home or Key.End or Key.PageUp or Key.PageDown;
    internal void Deactivate()
    {
        _loggingIn?.Cancel();
        if (_hexTimer.IsEnabled) { _hexTimer.Stop(); _ = CommitHexAsync(); }
        FlushLive();
        if (_dragging) { _dragging = false; ColorPlane.ReleaseMouseCapture(); }
        var slider = _sliderDragging; _sliderDragging = null; slider?.ReleaseMouseCapture();
        _keyboardEditing = false;
        _ = _session.EndInteractionAsync(this);
    }
    public void Dispose()
    {
        Deactivate(); _disposed = true; _session.Changed -= SessionChanged; _recipes.Changed -= RecipesChanged;
    }
}
