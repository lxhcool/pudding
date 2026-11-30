using System.Globalization;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Pudding.Lighting;

internal partial class LightingView
{
    private readonly LightRecipeStore _recipes = LightRecipeStore.Shared;
    private IReadOnlyList<LightScene>? _sceneChoices;
    private LightRecipe? _editingRecipe;
    private LightEffect _editingEffect;
    private void InitializeRecipes()
    {
        _recipes.Changed += RecipesChanged; RecipesChanged();
        foreach (string hex in new[] { "#FF726F", "#FFB566", "#FFE8A3", "#A0E9BA", "#7CB9FF", "#BAA1FF", "#F2A3D6" })
        {
            LightingColor.TryHex(hex, out var color);
            var button = new Button { Width = 26, Height = 26, Padding = new Thickness(3), Style = (Style)Resources["LightButton"], Background = Brushes.Transparent, ToolTip = hex,
                Content = new System.Windows.Shapes.Ellipse { Width = 16, Height = 16, Fill = new SolidColorBrush(color) } };
            System.Windows.Automation.AutomationProperties.SetName(button, "预设颜色 " + hex);
            button.Click += (_, _) =>
            {
                if (_editingEffect is LightEffect.Static or LightEffect.Breathe) RecipeColorsInput.Text = hex;
                else
                {
                    var palette = RecipeColorsInput.Text.Replace('，', ',').Split(',', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries);
                    if (palette.Length < 8) RecipeColorsInput.Text = string.Join(",", palette.Append(hex));
                    else SetMessage("最多支持 8 个颜色，可以直接编辑颜色列表。", true);
                }
            };
            RecipePalette.Children.Add(button);
        }
    }
    private void RecipesChanged()
    {
        if (_disposed) return;
        if (!Dispatcher.CheckAccess()) { Dispatcher.BeginInvoke(RecipesChanged); return; }
        RecipeCards.Children.Clear();
        foreach (var recipe in _recipes.All)
        {
            var text = new StackPanel { HorizontalAlignment = HorizontalAlignment.Left };
            var heading = new DockPanel();
            Color color = recipe.White ? Color.FromRgb(255, 224, 174) : LightingColor.TryHex(recipe.Colors[0], out var rgb) ? rgb : Colors.White;
            heading.Children.Add(new System.Windows.Shapes.Ellipse { Width = 7, Height = 7, Fill = new SolidColorBrush(color), Margin = new Thickness(0, 0, 6, 0) });
            heading.Children.Add(new TextBlock { Text = recipe.Name, FontSize = 11, TextTrimming = TextTrimming.CharacterEllipsis, MaxWidth = 110 });
            text.Children.Add(heading);
            text.Children.Add(new TextBlock { Text = recipe.Summary, FontSize = 9, Foreground = (Brush)Resources["LightingMuted"], Margin = new Thickness(0, 5, 0, 0), TextTrimming = TextTrimming.CharacterEllipsis, MaxWidth = 96 });
            var button = new Button { Content = text, Tag = recipe, Style = (Style)Resources["LightButton"], Margin = new Thickness(2), Padding = new Thickness(7, 8, 7, 8), HorizontalContentAlignment = HorizontalAlignment.Stretch, ToolTip = recipe.Name + "：" + recipe.Summary };
            System.Windows.Automation.AutomationProperties.SetName(button, recipe.Name + "，" + recipe.Summary);
            button.Click += async (_, _) => await UseRecipeAsync(recipe);
            var menu = new DockMenu { Style = (Style)FindResource("DockMenuStyle") };
            var edit = new MenuItem { Header = _recipes.IsCustom(recipe.Id) ? "编辑" : "复制编辑" };
            edit.Click += (_, _) => ShowRecipeEditor(recipe); menu.Items.Add(edit);
            if (_recipes.IsCustom(recipe.Id))
            {
                var remove = new MenuItem { Header = "移除" };
                remove.Click += (_, _) => { try { _recipes.Remove(recipe.Id); UndoRecipeButton.Visibility = Visibility.Visible; } catch (Exception error) when (error is IOException or UnauthorizedAccessException) { SetMessage("无法保存预设，请重试。", true); } };
                menu.Items.Add(remove);
            }
            button.ContextMenu = menu;
            var card = new Grid(); card.Children.Add(button);
            var more = new Button { Content = "···", Width = 24, Height = 22, Padding = new Thickness(0), HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(0, 0, 3, 3), Style = (Style)Resources["LightButton"], Background = Brushes.Transparent, ToolTip = "编辑灯光" };
            System.Windows.Automation.AutomationProperties.SetName(more, "编辑 " + recipe.Name);
            more.Click += (_, _) => { menu.PlacementTarget = more; menu.IsOpen = true; };
            card.Children.Add(more); RecipeCards.Children.Add(card);
        }
        UpdateRecipeState();
    }
    private void UpdateRecipeState()
    {
        foreach (Button button in RecipeCards.Children.OfType<Grid>().Select(g => g.Children[0]).OfType<Button>())
            if (button.Tag is LightRecipe recipe) button.IsEnabled = _snapshot is { } snapshot && recipe.Supports(snapshot);
        StopRecipeButton.Visibility = _session.ActiveRecipeName is null ? Visibility.Collapsed : Visibility.Visible;
    }
    private void RefreshFactoryScenes(LightSnapshot snapshot)
    {
        if (!snapshot.Properties.TryGetValue("mode", out var modes)) return;
        if (!ReferenceEquals(_sceneChoices, modes.Choices))
        {
            _sceneChoices = modes.Choices; ScenePresets.Children.Clear();
            foreach (var scene in modes.Choices.Where(c => c.Value != 0))
            {
                var button = new Button { Content = scene.Name, Style = (Style)Resources["LightButton"], Margin = new Thickness(2), Tag = scene.Value };
                button.Click += async (_, _) => await WriteAsync("mode", scene.Value);
                ScenePresets.Children.Add(button);
            }
        }
        foreach (Button button in ScenePresets.Children)
            button.Background = snapshot.Number("mode") == (int)button.Tag ? new SolidColorBrush(Color.FromArgb(40, 219, 162, 230)) : new SolidColorBrush(Color.FromArgb(13, 255, 255, 255));
    }
    private async Task UseRecipeAsync(LightRecipe recipe)
    {
        FlushLive();
        try { await _session.ApplyRecipeAsync(recipe); }
        catch (Exception error) when (error is ArgumentException or InvalidOperationException) { ShowError(error); }
    }
    private void NewRecipe(object sender, RoutedEventArgs e) => ShowRecipeEditor(null);
    internal void ShowCustomPresets() { _tab = "custom"; UpdateTabs(); }
    internal void ShowRecipeEditor(LightRecipe? recipe)
    {
        ShowCustomPresets();
        recipe ??= new LightRecipe
        {
            Name = "我的灯光", White = _snapshot?.Number("current-color-mode") == 2,
            Temperature = _snapshot?.Number("color-temperature") ?? 2700,
            Brightness = _snapshot?.Number("brightness") ?? 40,
            MinimumBrightness = Math.Min(10, _snapshot?.Number("brightness") ?? 40),
            Colors = [$"#{(_snapshot?.Number("color") ?? 0xFFB566):X6}"]
        };
        _editingRecipe = recipe; _editingEffect = recipe.Effect;
        RecipeNameInput.Text = recipe.Name;
        RecipeColorsInput.Text = string.Join(",", recipe.Colors);
        RecipeWhiteInput.IsChecked = recipe.White;
        RecipeTemperatureInput.Text = recipe.Temperature.ToString(CultureInfo.InvariantCulture);
        RecipeBrightnessInput.Text = recipe.Brightness.ToString(CultureInfo.InvariantCulture);
        RecipeMinimumInput.Text = recipe.MinimumBrightness.ToString(CultureInfo.InvariantCulture);
        RecipePeriodInput.Text = recipe.PeriodSeconds.ToString("0", CultureInfo.InvariantCulture);
        RecipeEditor.Visibility = Visibility.Visible;
        RecipeBrowse.Visibility = Visibility.Collapsed;
        UpdateRecipeEditor(); RecipeNameInput.Focus();
    }
    private void ChangeRecipeKind(object sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: string kind } && Enum.TryParse<LightEffect>(kind, out var effect))
        {
            _editingEffect = effect;
            if (effect is LightEffect.Gradient or LightEffect.Cycle)
            {
                RecipeWhiteInput.IsChecked = false;
                if (RecipeColorsInput.Text.Split(',').Length < 2) RecipeColorsInput.Text += ",#B196EE";
            }
            UpdateRecipeEditor();
        }
    }
    private void RecipeWhiteChanged(object sender, RoutedEventArgs e) { if (RecipeColorsRow is not null) UpdateRecipeEditor(); }
    private void UpdateRecipeEditor()
    {
        RecipeWhiteInput.IsEnabled = _editingEffect is LightEffect.Static or LightEffect.Breathe;
        bool white = RecipeWhiteInput.IsChecked == true && RecipeWhiteInput.IsEnabled;
        RecipeColorsRow.Visibility = white ? Visibility.Collapsed : Visibility.Visible;
        RecipeTemperatureRow.Visibility = white ? Visibility.Visible : Visibility.Collapsed;
        RecipeMinimumRow.Visibility = _editingEffect == LightEffect.Breathe ? Visibility.Visible : Visibility.Collapsed;
        RecipePeriodRow.Visibility = _editingEffect == LightEffect.Static ? Visibility.Collapsed : Visibility.Visible;
        foreach (var button in new[] { StaticRecipeKind, BreatheRecipeKind, GradientRecipeKind, CycleRecipeKind })
            button.Background = button.Tag?.ToString() == _editingEffect.ToString() ? new SolidColorBrush(Color.FromArgb(28, 255, 255, 255)) : Brushes.Transparent;
    }
    private LightRecipe ReadRecipe()
    {
        bool white = RecipeWhiteInput.IsChecked == true && RecipeWhiteInput.IsEnabled;
        int minimum = 1, temperature = 2700;
        double period = 16;
        if (!int.TryParse(RecipeBrightnessInput.Text, out int brightness) ||
            _editingEffect == LightEffect.Breathe && !int.TryParse(RecipeMinimumInput.Text, out minimum) ||
            white && !int.TryParse(RecipeTemperatureInput.Text, out temperature) ||
            _editingEffect != LightEffect.Static && !double.TryParse(RecipePeriodInput.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out period))
            throw new ArgumentException("亮度、色温和周期请填写数字。");
        return new LightRecipe
        {
            Id = _editingRecipe?.Id ?? "", Name = RecipeNameInput.Text, Effect = _editingEffect,
            White = white,
            Brightness = brightness, MinimumBrightness = _editingEffect == LightEffect.Breathe ? minimum : Math.Min(minimum, brightness), Temperature = temperature,
            PeriodSeconds = period, Colors = RecipeColorsInput.Text.Replace('，', ',').Split(',', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries)
        }.Normalize();
    }
    private void SaveRecipe(object sender, RoutedEventArgs e)
    {
        try { _editingRecipe = _recipes.Save(ReadRecipe()); CloseRecipeEditor(sender, e); SetMessage("灯光已保存，点击卡片即可使用。"); }
        catch (ArgumentException error) { SetMessage(error.Message, true); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { SetMessage("无法保存预设，请重试。", true); }
    }
    private async void PreviewRecipe(object sender, RoutedEventArgs e)
    {
        try { await UseRecipeAsync(ReadRecipe()); }
        catch (ArgumentException error) { SetMessage(error.Message, true); }
    }
    private void CloseRecipeEditor(object sender, RoutedEventArgs e) { RecipeEditor.Visibility = Visibility.Collapsed; RecipeBrowse.Visibility = Visibility.Visible; }
    private void StopRecipe(object sender, RoutedEventArgs e) { _session.StopProgram(); UpdateRecipeState(); SetMessage("灯效已停止，保留当前灯光。"); }
    private void UndoRecipe(object sender, RoutedEventArgs e)
    {
        try { _recipes.UndoRemove(); UndoRecipeButton.Visibility = Visibility.Collapsed; }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { SetMessage("无法保存预设，请重试。", true); }
    }
}
