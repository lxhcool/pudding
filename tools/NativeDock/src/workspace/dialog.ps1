param([switch]$Check)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework,PresentationCore,System.Security
$root = $env:PUDDING_ROOT
$mode = $env:PUDDING_TOOL
$editing = $mode -eq 'output'
$shelf = $mode -eq 'shelf'
$utf = [Text.UTF8Encoding]::new($false)
$bg, $card, $inputBg, $ink, $muted, $stroke, $hover, $selected, $selectedBorder, $accent, $accentHover, $thumb =
    '#F514161E','#1B1E28','#212533','#F3F4F8','#9AA2B8','#2B3040','#262B3A','#332218','#F97316','#F97316','#FB923C','#464D62'
$winBg = if ($editing) { '#14161E' } else { $bg }

[xml]$markup = @"
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
 xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
 Title="Pudding" Width="460" Height="490" MinHeight="240" MinWidth="410"
 WindowStartupLocation="CenterScreen" WindowStyle="None" AllowsTransparency="True"
 ResizeMode="NoResize" ShowInTaskbar="False" Background="Transparent" Foreground="$ink"
 FontFamily="Segoe UI, Microsoft YaHei UI" FontSize="13" UseLayoutRounding="True" SnapsToDevicePixels="True">
 <Window.Resources>
  <Style TargetType="Button">
   <Setter Property="Foreground" Value="$ink"/>
   <Setter Property="Background" Value="$card"/>
   <Setter Property="BorderBrush" Value="$stroke"/>
   <Setter Property="Margin" Value="6,0,0,0"/>
   <Setter Property="Padding" Value="12,6"/>
   <Setter Property="FontSize" Value="12"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="Button">
     <Border Name="b" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" Background="{TemplateBinding Background}" CornerRadius="8" Padding="{TemplateBinding Padding}">
      <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsMouseOver" Value="True">
       <Setter TargetName="b" Property="Background" Value="$hover"/>
       <Setter TargetName="b" Property="BorderBrush" Value="$selectedBorder"/>
      </Trigger>
      <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value=".78"/></Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style x:Key="PrimaryButton" TargetType="Button">
   <Setter Property="Foreground" Value="White"/>
   <Setter Property="Background" Value="$accent"/>
   <Setter Property="BorderBrush" Value="Transparent"/>
   <Setter Property="Margin" Value="6,0,0,0"/>
   <Setter Property="Padding" Value="14,6"/>
   <Setter Property="FontSize" Value="12"/>
   <Setter Property="FontWeight" Value="SemiBold"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="Button">
     <Border Name="b" BorderThickness="0" Background="{TemplateBinding Background}" CornerRadius="8" Padding="{TemplateBinding Padding}">
      <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="$accentHover"/></Trigger>
      <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value=".82"/></Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style x:Key="PillButton" TargetType="Button">
   <Setter Property="Foreground" Value="$muted"/>
   <Setter Property="Background" Value="$card"/>
   <Setter Property="BorderBrush" Value="$stroke"/>
   <Setter Property="Padding" Value="9,4"/>
   <Setter Property="Margin" Value="0,0,6,0"/>
   <Setter Property="FontSize" Value="11.5"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="Button">
     <Border Name="b" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" Background="{TemplateBinding Background}" CornerRadius="11" Padding="{TemplateBinding Padding}">
      <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsMouseOver" Value="True">
       <Setter TargetName="b" Property="Background" Value="$hover"/>
       <Setter Property="Foreground" Value="$ink"/>
      </Trigger>
      <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value=".75"/></Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style x:Key="RowIconButton" TargetType="Button">
   <Setter Property="Foreground" Value="$muted"/>
   <Setter Property="Background" Value="Transparent"/>
   <Setter Property="Width" Value="24"/>
   <Setter Property="Height" Value="24"/>
   <Setter Property="Margin" Value="2,0,0,0"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Focusable" Value="False"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="Button">
     <Border Name="b" Background="{TemplateBinding Background}" CornerRadius="6">
      <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsMouseOver" Value="True">
       <Setter TargetName="b" Property="Background" Value="$hover"/>
       <Setter Property="Foreground" Value="$ink"/>
      </Trigger>
      <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value=".7"/></Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style x:Key="CloseButton" TargetType="Button">
   <Setter Property="Foreground" Value="$muted"/>
   <Setter Property="Background" Value="Transparent"/>
   <Setter Property="Width" Value="26"/>
   <Setter Property="Height" Value="26"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="Button">
     <Border Name="b" Background="{TemplateBinding Background}" CornerRadius="7">
      <Path Data="M 1,1 L 9,9 M 9,1 L 1,9" Stroke="{TemplateBinding Foreground}" StrokeThickness="1.5" StrokeStartLineCap="Round" StrokeEndLineCap="Round" HorizontalAlignment="Center" VerticalAlignment="Center"/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsMouseOver" Value="True">
       <Setter TargetName="b" Property="Background" Value="$hover"/>
       <Setter Property="Foreground" Value="$ink"/>
      </Trigger>
      <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value=".7"/></Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style TargetType="TextBox">
   <Setter Property="Foreground" Value="$ink"/>
   <Setter Property="Background" Value="Transparent"/>
   <Setter Property="BorderThickness" Value="0"/>
   <Setter Property="CaretBrush" Value="$ink"/>
   <Setter Property="VerticalContentAlignment" Value="Center"/>
   <Setter Property="Padding" Value="10,7"/>
   <Setter Property="FontSize" Value="13"/>
  </Style>
  <Style TargetType="ComboBoxItem">
   <Setter Property="Foreground" Value="$ink"/>
   <Setter Property="Background" Value="Transparent"/>
   <Setter Property="Padding" Value="10,7"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="ComboBoxItem">
     <Border Name="bd" Background="{TemplateBinding Background}" CornerRadius="6" Padding="{TemplateBinding Padding}" Margin="2,1">
      <ContentPresenter VerticalAlignment="Center"/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsHighlighted" Value="True">
       <Setter TargetName="bd" Property="Background" Value="$hover"/>
      </Trigger>
      <Trigger Property="IsSelected" Value="True">
       <Setter TargetName="bd" Property="Background" Value="$selected"/>
      </Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style TargetType="ComboBox">
   <Setter Property="Foreground" Value="$ink"/>
   <Setter Property="Background" Value="$inputBg"/>
   <Setter Property="BorderBrush" Value="$stroke"/>
   <Setter Property="BorderThickness" Value="1"/>
   <Setter Property="Padding" Value="10,0,28,0"/>
   <Setter Property="FontSize" Value="13"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="SnapsToDevicePixels" Value="True"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="ComboBox">
     <Grid>
      <ToggleButton Name="toggle" Focusable="False" ClickMode="Press"
       IsChecked="{Binding Path=IsDropDownOpen, Mode=TwoWay, RelativeSource={RelativeSource TemplatedParent}}">
       <ToggleButton.Template>
        <ControlTemplate TargetType="ToggleButton">
         <Border Name="bd" Background="$inputBg" BorderBrush="$stroke" BorderThickness="1" CornerRadius="8">
          <Path Data="M 0,0 L 4.5,4.5 L 9,0" Stroke="$muted" StrokeThickness="1.5" StrokeStartLineCap="Round" StrokeEndLineCap="Round" StrokeLineJoin="Round" HorizontalAlignment="Right" VerticalAlignment="Center" Margin="0,0,11,0"/>
         </Border>
         <ControlTemplate.Triggers>
          <Trigger Property="IsMouseOver" Value="True">
           <Setter TargetName="bd" Property="BorderBrush" Value="$selectedBorder"/>
           <Setter TargetName="bd" Property="Background" Value="$hover"/>
          </Trigger>
          <Trigger Property="IsChecked" Value="True">
           <Setter TargetName="bd" Property="BorderBrush" Value="$accent"/>
          </Trigger>
         </ControlTemplate.Triggers>
        </ControlTemplate>
       </ToggleButton.Template>
      </ToggleButton>
      <ContentPresenter Name="content" IsHitTestVisible="False" Margin="10,0,28,0" VerticalAlignment="Center" HorizontalAlignment="Left"
       Content="{TemplateBinding SelectionBoxItem}" ContentTemplate="{TemplateBinding SelectionBoxItemTemplate}"/>
      <Popup Name="PART_Popup" Placement="Bottom" HorizontalOffset="0" VerticalOffset="4" AllowsTransparency="True" Focusable="False" PopupAnimation="Fade"
       IsOpen="{TemplateBinding IsDropDownOpen}">
       <Border MinWidth="{TemplateBinding ActualWidth}" MaxHeight="260" Background="$card" BorderBrush="$stroke" BorderThickness="1" CornerRadius="9" Padding="3" Margin="0,0,4,8">
        <Border.Effect>
         <DropShadowEffect BlurRadius="14" ShadowDepth="3" Opacity="0.22" Color="#000000"/>
        </Border.Effect>
        <ScrollViewer VerticalScrollBarVisibility="Auto" HorizontalScrollBarVisibility="Disabled">
         <StackPanel IsItemsHost="True"/>
        </ScrollViewer>
       </Border>
      </Popup>
     </Grid>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style TargetType="ScrollBar">
   <Setter Property="Width" Value="6"/>
   <Setter Property="MinWidth" Value="6"/>
   <Setter Property="Background" Value="Transparent"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="ScrollBar">
     <Grid Background="Transparent" Margin="2,4,0,4">
      <Track Name="PART_Track" IsDirectionReversed="True">
       <Track.Thumb>
        <Thumb>
         <Thumb.Template>
          <ControlTemplate TargetType="Thumb">
           <Border Background="$thumb" CornerRadius="3" Opacity="0.55"/>
          </ControlTemplate>
         </Thumb.Template>
        </Thumb>
       </Track.Thumb>
      </Track>
     </Grid>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
  <Style TargetType="ListBoxItem">
   <Setter Property="HorizontalContentAlignment" Value="Stretch"/>
   <Setter Property="Margin" Value="0,1.5"/>
   <Setter Property="Cursor" Value="Hand"/>
   <Setter Property="Template"><Setter.Value>
    <ControlTemplate TargetType="ListBoxItem">
     <Border Name="line" Padding="10,7" CornerRadius="8" Background="Transparent" BorderBrush="Transparent" BorderThickness="1">
      <ContentPresenter/>
     </Border>
     <ControlTemplate.Triggers>
      <Trigger Property="IsMouseOver" Value="True">
       <Setter TargetName="line" Property="Background" Value="$hover"/>
      </Trigger>
      <Trigger Property="IsSelected" Value="True">
       <Setter TargetName="line" Property="Background" Value="$selected"/>
       <Setter TargetName="line" Property="BorderBrush" Value="$selectedBorder"/>
      </Trigger>
     </ControlTemplate.Triggers>
    </ControlTemplate>
   </Setter.Value></Setter>
  </Style>
 </Window.Resources>
 <Border Name="surfaceBox" Margin="12" Background="$winBg" CornerRadius="14" BorderThickness="1" BorderBrush="$stroke">
  <Border.Effect>
   <DropShadowEffect BlurRadius="20" ShadowDepth="4" Opacity="0.24" Color="#000000"/>
  </Border.Effect>
  <DockPanel Margin="18,15,18,16" LastChildFill="True">
   <Grid Name="dragBar" DockPanel.Dock="Top" Margin="0,0,0,4" Background="Transparent">
    <Grid.ColumnDefinitions>
     <ColumnDefinition Width="Auto"/>
     <ColumnDefinition Width="Auto"/>
     <ColumnDefinition Width="*"/>
     <ColumnDefinition Width="Auto"/>
     <ColumnDefinition Width="Auto"/>
    </Grid.ColumnDefinitions>
    <Path Name="headerIcon" Grid.Column="0" Stroke="$accent" StrokeThickness="1.55" StrokeStartLineCap="Round" StrokeEndLineCap="Round" StrokeLineJoin="Round" Width="15" Height="15" Stretch="Uniform" VerticalAlignment="Center" Margin="1,0,8,0"/>
    <TextBlock Name="heading" Grid.Column="1" FontSize="15" FontWeight="SemiBold" VerticalAlignment="Center"/>
    <Border Name="countPill" Grid.Column="2" HorizontalAlignment="Left" VerticalAlignment="Center" Margin="8,1,0,0" Padding="6,1" CornerRadius="7" Background="$card" BorderBrush="$stroke" BorderThickness="1" Visibility="Collapsed">
     <TextBlock Name="countText" FontSize="11" Foreground="$muted"/>
    </Border>
    <Button Name="headerAction" Grid.Column="3" Style="{StaticResource PillButton}" VerticalAlignment="Center" Visibility="Collapsed"/>
    <Button Name="cancel" Grid.Column="4" Style="{StaticResource CloseButton}" IsCancel="True" ToolTip="关闭 (Esc)"/>
   </Grid>
   <TextBlock Name="hint" DockPanel.Dock="Top" FontSize="11.5" TextWrapping="Wrap" Margin="0,2,0,10" Foreground="$muted" LineHeight="17"/>
   <Border Name="searchArea" DockPanel.Dock="Top" CornerRadius="9" BorderBrush="$stroke" BorderThickness="1" Background="$inputBg" Margin="0,0,0,10">
    <Grid>
     <Grid.ColumnDefinitions>
      <ColumnDefinition Width="32"/>
      <ColumnDefinition Width="*"/>
     </Grid.ColumnDefinitions>
     <Path Grid.Column="0" Data="M 10.5,10.5 L 14,14 M 6.5,11 A 4.5,4.5 0 1 1 6.5,2 A 4.5,4.5 0 1 1 6.5,11 Z" Stroke="$muted" StrokeThickness="1.4" StrokeStartLineCap="Round" StrokeEndLineCap="Round" Width="13" Height="13" Stretch="Uniform" HorizontalAlignment="Center" VerticalAlignment="Center"/>
     <TextBlock Name="queryPlaceholder" Grid.Column="1" Text="搜索…" Foreground="$muted" FontSize="12.5" VerticalAlignment="Center" Margin="4,0,8,0" IsHitTestVisible="False"/>
     <TextBox Name="query" Grid.Column="1" Padding="4,7,10,7" ToolTip="搜索本页内容"/>
    </Grid>
   </Border>
   <Grid DockPanel.Dock="Bottom" Margin="0,10,0,0">
    <Grid.ColumnDefinitions>
     <ColumnDefinition Width="*"/>
     <ColumnDefinition Width="Auto"/>
    </Grid.ColumnDefinitions>
    <TextBlock Name="footerHint" Grid.Column="0" FontSize="11" Foreground="$muted" VerticalAlignment="Center" TextTrimming="CharacterEllipsis"/>
    <StackPanel Grid.Column="1" Orientation="Horizontal" HorizontalAlignment="Right">
     <Button Name="aux"/>
     <Button Name="ok" Style="{StaticResource PrimaryButton}" IsDefault="True"/>
    </StackPanel>
   </Grid>
   <Grid Name="bodyArea">
    <Border Name="listArea" Background="$card" CornerRadius="11" BorderBrush="$stroke" BorderThickness="1" Padding="5">
     <Grid>
      <ListBox Name="items" Foreground="$ink" Background="Transparent" BorderThickness="0" ScrollViewer.HorizontalScrollBarVisibility="Disabled"/>
      <StackPanel Name="emptyState" VerticalAlignment="Center" HorizontalAlignment="Center" Margin="18,12" IsHitTestVisible="False" Visibility="Collapsed">
       <Path Name="emptyIcon" Stroke="$muted" StrokeThickness="1.5" StrokeStartLineCap="Round" StrokeEndLineCap="Round" StrokeLineJoin="Round" Width="26" Height="26" Stretch="Uniform" HorizontalAlignment="Center" Margin="0,0,0,10" Opacity="0.72"/>
       <TextBlock Name="emptyTitle" FontSize="13" FontWeight="SemiBold" Foreground="$ink" HorizontalAlignment="Center" Margin="0,0,0,4"/>
       <TextBlock Name="emptySub" FontSize="11.5" Foreground="$muted" TextWrapping="Wrap" TextAlignment="Center" MaxWidth="280" LineHeight="17"/>
      </StackPanel>
     </Grid>
    </Border>
    <ScrollViewer Name="form" Visibility="Collapsed" VerticalScrollBarVisibility="Auto" HorizontalScrollBarVisibility="Disabled">
    <StackPanel Margin="0,0,7,0">
     <StackPanel Name="panelOutput">
     <TextBlock Text="场景音频输出" FontSize="12" Foreground="$muted" Margin="0,12,0,5"/>
     <ComboBox Name="output" Height="34"/>
     </StackPanel>
    </StackPanel>
    </ScrollViewer>
   </Grid>
  </DockPanel>
 </Border>
</Window>
"@
$window = [Windows.Markup.XamlReader]::Load([Xml.XmlNodeReader]::new($markup))
$dragBar = $window.FindName('dragBar')
if ($dragBar) {
    $dragBar.Add_MouseLeftButtonDown({ param($s,$e) if ($e.ButtonState -eq 'Pressed') { try { $window.DragMove() } catch {} } })
}
foreach ($name in 'heading','hint','cancel','aux','ok','headerAction','searchArea','query','queryPlaceholder','listArea','items','emptyState','emptyIcon','emptyTitle','emptySub','countPill','countText','footerHint','headerIcon','form','output') {
    Set-Variable -Name $name -Value ($window.FindName($name))
}
$rowBtnStyle = $window.FindResource('RowIconButton')
$amberBrush = [Windows.Media.BrushConverter]::new().ConvertFromString('#F5B942')
$accentBrush = [Windows.Media.BrushConverter]::new().ConvertFromString($accent)
$mutedBrush = [Windows.Media.BrushConverter]::new().ConvertFromString($muted)
$selectedBrush = [Windows.Media.BrushConverter]::new().ConvertFromString($selected)
$cardBrush = [Windows.Media.BrushConverter]::new().ConvertFromString($card)
$selectedBorderBrush = [Windows.Media.BrushConverter]::new().ConvertFromString($selectedBorder)
$strokeBrush = [Windows.Media.BrushConverter]::new().ConvertFromString($stroke)
$script:state = @{ rows=@(); saved=@(); start=$null; initial=$null; favOnly=$false; dragging=$false; suppressClick=$false }
if (!$editing) {
    $window.WindowStyle = 'None'
    $window.ResizeMode = 'NoResize'
    $window.ShowInTaskbar = $false
    $window.AllowsTransparency = $true
    $window.Topmost = $true
    $window.Background = 'Transparent'
    $window.MinWidth = $window.MinHeight = 0
    $window.Width = 362
    $window.Height = 432
    $window.Add_Deactivated({ if (!$state.dragging -and $window.IsVisible) {$window.Close()} })
    $window.Add_SourceInitialized({
        if ($env:PUDDING_ANCHOR) {
            $a = ConvertFrom-Json -InputObject $env:PUDDING_ANCHOR
            $map = [Windows.PresentationSource]::FromVisual($window).CompositionTarget.TransformFromDevice
            $window.Width = [Math]::Min(362.0,[double](($a[4]-$a[2])*$map.M11))
            $window.Height = [Math]::Min(432.0,[double](($a[1]-$a[3])*$map.M22))
            $window.Left = [Math]::Max([double]($a[2]*$map.M11),$a[0]*$map.M11-$window.Width)
            $window.Top = [Math]::Max([double]($a[3]*$map.M22),$a[1]*$map.M22-$window.Height)
        }
        $window.BeginAnimation([Windows.UIElement]::OpacityProperty,[Windows.Media.Animation.DoubleAnimation]::new(0.0,1.0,[TimeSpan]::FromMilliseconds(130)))
    })
    if ($env:PUDDING_ANCHOR) {$window.WindowStartupLocation='Manual'}
}
function Set-Svg($pathEl, [string]$data) {
    $pathEl.Data = [Windows.Media.Geometry]::Parse($data)
}
function New-RowButton([string]$text, [string]$tip, $fg, [scriptblock]$onClick) {
    $b = [Windows.Controls.Button]::new()
    $b.Style = $rowBtnStyle
    $b.Content = $text
    $b.ToolTip = $tip
    if ($fg) { $b.Foreground = $fg }
    $b.Add_PreviewMouseLeftButtonDown({
        param($s,$ev)
        $script:state.suppressClick = $true
    })
    $b.Add_Click($onClick)
    return $b
}
function Read-Data([string]$name) {
    $path = Join-Path $root $name
    if ([IO.File]::Exists($path)) { [IO.File]::ReadAllText($path) | ConvertFrom-Json }
}
function Save-Data([string]$name, $value) {
    $path = Join-Path $root $name
    $temp = Join-Path $root ([guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::WriteAllText($temp, (ConvertTo-Json -InputObject $value -Depth 5 -Compress), $utf)
        if ([IO.File]::Exists($path)) { [IO.File]::Replace($temp,$path,[System.Management.Automation.Language.NullString]::Value) }
        else { [IO.File]::Move($temp,$path) }
    } finally { if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) } }
}
function Toggle-Favorite($entry) {
    if (!$entry) {return}
    try {
        if ($entry.star) {$saved=@($state.saved | Where-Object {$_ -ne $entry.blob})}
        else {
            $img = if ($entry.bitmap) {Image-Data $entry.row} else {''}
            $data = $utf.GetBytes((ConvertTo-Json -InputObject @{text=$entry.text;image=$img} -Compress))
            $bytes = [Security.Cryptography.ProtectedData]::Protect($data,$null,'CurrentUser')
            $saved=@($state.saved)+[Convert]::ToBase64String($bytes)
        }
        Save-Data 'clipboard-favorites.json' $saved
        Load-Clipboard
    } catch { $hint.Text='无法保存收藏，请检查内容是否仍然可用。' }
}
function Remove-ShelfPath([string]$path) {
    $remaining=@(Read-Data 'shelf.json' | Where-Object {$_ -ne $path})
    Save-Data 'shelf.json' $remaining
    Load-Shelf
}
function Copy-Entry($entry) {
    if (!$entry) {return}
    try {
        if ($shelf) {
            $list = [Collections.Specialized.StringCollection]::new()
            if (Test-Path -LiteralPath $entry.path) { [void]$list.Add($entry.path) }
            if (!$list.Count) {throw 'Missing'}
            [Windows.Clipboard]::SetFileDropList($list)
        } elseif ($entry.row) {
            $clip = [Windows.ApplicationModel.DataTransfer.Clipboard,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime]
            if ($clip::SetHistoryItemAsContent($entry.row).ToString() -ne 'Success') {throw 'History changed'}
        } elseif ($entry.image) {
            $image = [Windows.Media.Imaging.BitmapImage]::new()
            $image.BeginInit()
            $image.CacheOption = 'OnLoad'
            $image.StreamSource = [IO.MemoryStream]::new([Convert]::FromBase64String($entry.image))
            $image.EndInit()
            $image.Freeze()
            [Windows.Clipboard]::SetImage($image)
        } else { [Windows.Clipboard]::SetText($entry.text) }
        $window.Close()
    } catch { $hint.Text = '内容已失效或剪贴板正被占用，请稍后重试。' }
}
function Show-Rows {
    $items.Items.Clear()
    $filter = $query.Text
    $queryPlaceholder.Visibility = if ([string]::IsNullOrEmpty($filter)) { 'Visible' } else { 'Collapsed' }
    foreach ($entry in $state.rows) {
        if (!$shelf -and $state.favOnly -and !$entry.star) {continue}
        if ($entry.text.IndexOf($filter,[StringComparison]::OrdinalIgnoreCase) -lt 0) {continue}
        $item = [Windows.Controls.ListBoxItem]::new()
        $item.Tag = $entry
        $dock = [Windows.Controls.DockPanel]::new()
        $dock.LastChildFill = $true
        if ($shelf) {
            $actions = [Windows.Controls.StackPanel]::new()
            $actions.Orientation = 'Horizontal'
            $actions.VerticalAlignment = 'Center'
            $actions.Margin = [Windows.Thickness]::new(6,0,0,0)
            [Windows.Controls.DockPanel]::SetDock($actions, 'Right')
            $captured = $entry
            $openBtn = New-RowButton '↗' '在资源管理器中定位' $mutedBrush ({
                param($s,$ev)
                $ev.Handled = $true
                if (Test-Path -LiteralPath $captured.path) {
                    Start-Process explorer.exe -ArgumentList ('/select,"' + $captured.path + '"')
                }
            }.GetNewClosure())
            $copyBtn = New-RowButton '⎘' '复制此文件' $mutedBrush ({
                param($s,$ev)
                $ev.Handled = $true
                Copy-Entry $captured
            }.GetNewClosure())
            $delBtn = New-RowButton '×' '从暂存移除' $mutedBrush ({
                param($s,$ev)
                $ev.Handled = $true
                Remove-ShelfPath $captured.path
            }.GetNewClosure())
            [void]$actions.Children.Add($copyBtn)
            [void]$actions.Children.Add($openBtn)
            [void]$actions.Children.Add($delBtn)
            [void]$dock.Children.Add($actions)

            $stack = [Windows.Controls.StackPanel]::new()
            $nameBlock = [Windows.Controls.TextBlock]::new()
            $nameBlock.Text = [IO.Path]::GetFileName($entry.path)
            $nameBlock.FontSize = 12.5
            $nameBlock.FontWeight = 'SemiBold'
            $nameBlock.TextTrimming = 'CharacterEllipsis'
            $pathBlock = [Windows.Controls.TextBlock]::new()
            $pathBlock.Text = [IO.Path]::GetDirectoryName($entry.path)
            $pathBlock.FontSize = 11
            $pathBlock.Opacity = 0.62
            $pathBlock.Margin = [Windows.Thickness]::new(0,2,0,0)
            $pathBlock.TextTrimming = 'CharacterEllipsis'
            [void]$stack.Children.Add($nameBlock)
            [void]$stack.Children.Add($pathBlock)
            [void]$dock.Children.Add($stack)
        } else {
            $captured = $entry
            $starBtn = New-RowButton $(if ($entry.star) {'★'} else {'☆'}) $(if ($entry.star) {'取消收藏'} else {'收藏到本地'}) $(if ($entry.star) {$amberBrush} else {$mutedBrush}) ({
                param($s,$ev)
                $ev.Handled = $true
                Toggle-Favorite $captured
            }.GetNewClosure())
            $starBtn.FontSize = 13.5
            [Windows.Controls.DockPanel]::SetDock($starBtn, 'Right')
            [void]$dock.Children.Add($starBtn)

            $label = [Windows.Controls.TextBlock]::new()
            $label.TextTrimming = 'CharacterEllipsis'
            $label.FontSize = 12.5
            $label.VerticalAlignment = 'Center'
            $label.Margin = [Windows.Thickness]::new(0,0,6,0)
            $label.Text = ($entry.text -replace '[\r\n]+',' ')
            [void]$dock.Children.Add($label)
        }
        $item.Content = $dock
        [void]$items.Items.Add($item)
    }
    $count = $items.Items.Count
    if ($count -gt 0) {
        $items.SelectedIndex = 0
        $emptyState.Visibility = 'Collapsed'
        $countText.Text = "$count"
        $countPill.Visibility = 'Visible'
    } else {
        $emptyState.Visibility = 'Visible'
        $countPill.Visibility = 'Collapsed'
        if (![string]::IsNullOrEmpty($filter)) {
            $emptyTitle.Text = '没有匹配的内容'
            $emptySub.Text = '尝试更换搜索关键词'
        } elseif ($shelf) {
            $emptyTitle.Text = '拖放文件到这里暂存'
            $emptySub.Text = '也可点击右上角「+ 添加」或拖到 Dock 四格按钮'
        } elseif ($state.favOnly) {
            $emptyTitle.Text = '还没有收藏内容'
            $emptySub.Text = '点击任意剪贴板条目右侧 ☆ 即可收藏'
        } else {
            $emptyTitle.Text = '暂无剪贴板记录'
            $emptySub.Text = '按 Win + V 开启系统剪贴板历史，或收藏常用项'
        }
    }
}
function Load-Shelf {
    $state.rows = @(foreach ($p in @(Read-Data 'shelf.json')) {
        if ($p) { @{text=([IO.Path]::GetFileName($p) + '    ' + $p); path=$p} }
    })
    $state.stamp = [IO.File]::GetLastWriteTimeUtc((Join-Path $root 'shelf.json'))
    Show-Rows
}
function Wait-Async($operation,[type]$type) {
    $m = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
        $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and
        $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation' + [char]96 + '1'
    } | Select-Object -First 1
    $job = $m.MakeGenericMethod($type).Invoke($null,@($operation))
    if (!$job.Wait(2000)) {throw 'Timeout'}
    return $job.Result
}
function Load-Clipboard {
    $state.rows = @()
    $state.saved = @()
    foreach ($blob in @(Read-Data 'clipboard-favorites.json')) {
        try {
            $data = [Security.Cryptography.ProtectedData]::Unprotect([Convert]::FromBase64String($blob),$null,'CurrentUser')
            $fav = $utf.GetString($data) | ConvertFrom-Json
            $state.rows += @{text=$fav.text; image=$fav.image; star=$true; blob=$blob}
            $state.saved += $blob
        } catch {}
    }
    try {
        Add-Type -AssemblyName System.Runtime.WindowsRuntime
        $clip = [Windows.ApplicationModel.DataTransfer.Clipboard,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime]
        $result = Wait-Async ($clip::GetHistoryItemsAsync()) ([Windows.ApplicationModel.DataTransfer.ClipboardHistoryItemsResult,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime])
        if ($result.Status.ToString() -ne 'Success') {throw 'History off'}
        foreach ($row in $result.Items) {
            try {
                if ($row.Content.Contains('Text')) {
                    $s = Wait-Async ($row.Content.GetTextAsync()) ([string])
                    $state.rows += @{text=$s; row=$row}
                } elseif ($row.Content.Contains('Bitmap')) {
                    $state.rows += @{text=('图片  ' + $row.Timestamp.ToString('g')); row=$row; bitmap=$true}
                }
            } catch {}
        }
    } catch { $hint.Text = '请按 Win + V 开启系统剪贴板历史，或使用收藏。' }
    Show-Rows
}
function Image-Data($row) {
    $ref = Wait-Async ($row.Content.GetBitmapAsync()) ([Windows.Storage.Streams.RandomAccessStreamReference,Windows.Storage.Streams,ContentType=WindowsRuntime])
    $stream = Wait-Async ($ref.OpenReadAsync()) ([Windows.Storage.Streams.IRandomAccessStreamWithContentType,Windows.Storage.Streams,ContentType=WindowsRuntime])
    $source = [IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($stream)
    $dest = [IO.MemoryStream]::new()
    try { $source.CopyTo($dest); return [Convert]::ToBase64String($dest.ToArray()) }
    finally { $dest.Dispose(); $source.Dispose() }
}
function Use-Row {
    if ($shelf) {
        $targets = if ($items.SelectedItems.Count -gt 0) { @($items.SelectedItems) } else { @($items.Items) }
        if (!$targets.Count) {return}
        try {
            $list = [Collections.Specialized.StringCollection]::new()
            foreach ($box in $targets) {
                if (Test-Path -LiteralPath $box.Tag.path) { [void]$list.Add($box.Tag.path) }
            }
            if (!$list.Count) {throw 'Missing'}
            [Windows.Clipboard]::SetFileDropList($list)
            $window.Close()
        } catch { $hint.Text = '文件不存在或剪贴板正被占用，请稍后重试。' }
    } else {
        Copy-Entry $items.SelectedItem.Tag
    }
}
$window.Add_ContentRendered({if (!$editing) {[void]$query.Focus()}})
$query.Add_TextChanged({Show-Rows})
$query.Add_PreviewKeyDown({
    param($s,$ev)
    if ($items.Items.Count -eq 0) {return}
    if ($ev.Key -eq 'Down') {
        $items.SelectedIndex = [Math]::Min($items.Items.Count - 1, $items.SelectedIndex + 1)
        $items.ScrollIntoView($items.SelectedItem)
        $ev.Handled = $true
    } elseif ($ev.Key -eq 'Up') {
        $items.SelectedIndex = [Math]::Max(0, $items.SelectedIndex - 1)
        $items.ScrollIntoView($items.SelectedItem)
        $ev.Handled = $true
    }
})
if ($editing) {
    Set-Svg $headerIcon 'M 12,3 L 15,6 L 6,15 L 3,15 L 3,12 Z'
    $window.Height = 248
    $heading.Text = '场景音频输出'
    $hint.Text = '开启场景音频联动后，切换场景时会使用此设备。'
    $footerHint.Text = 'Esc 取消'
    $listArea.Visibility = $searchArea.Visibility = $aux.Visibility = 'Collapsed'
    $form.Visibility = 'Visible'
    $data = Read-Data 'desktop-info.json'
    [void]$output.Items.Add('保持当前输出')
    $output.SelectedIndex = 0
    $state.ids = @('')
    foreach ($entry in (ConvertFrom-Json -InputObject $env:PUDDING_OUTPUTS)) {
        if ($entry -is [array]) {
            $state.ids += $entry[0]
            $i = $output.Items.Add($entry[1])
            if ($entry[0] -eq $data.output) {$output.SelectedIndex=$i}
        }
    }
    $ok.Content = '保存'
    $ok.Add_Click({
        try {
            $current = Read-Data 'desktop-info.json'
            if (!$current) { $current = [pscustomobject]@{} }
            $current | Add-Member -NotePropertyName output -NotePropertyValue $state.ids[$output.SelectedIndex] -Force
            Save-Data 'desktop-info.json' $current
            $window.Close()
        } catch { $hint.Text = '无法保存输出设备，请稍后重试。' }
    })
} else {
    $form.Visibility='Collapsed'
    $items.Add_MouseDoubleClick({Use-Row})
    $ok.Add_Click({Use-Row})
    if ($shelf) {
        $folderSvg = 'M 2,6 Q 2,4 4,4 H 8 L 10,6 H 16 Q 18,6 18,8 V 14 Q 18,16 16,16 H 4 Q 2,16 2,14 Z'
        Set-Svg $headerIcon $folderSvg
        Set-Svg $emptyIcon $folderSvg
        $heading.Text='文件暂存'
        $hint.Text='拖入或添加常用文件，拖出即可复制，移除不影响原文件。'
        $queryPlaceholder.Text='搜索暂存文件…'
        $footerHint.Text='支持拖出与多选'
        $headerAction.Content='+ 添加'
        $headerAction.Visibility='Visible'
        $headerAction.Add_Click({
            $dlg = [Microsoft.Win32.OpenFileDialog]::new()
            $dlg.Multiselect = $true
            $dlg.Title = '添加到文件暂存'
            $script:state.dragging = $true
            try {
                if ($dlg.ShowDialog()) {
                    $files=@(Read-Data 'shelf.json')
                    foreach ($p in $dlg.FileNames) {
                        if ($files.Count -lt 512 -and $files -notcontains $p) {$files+=$p}
                    }
                    Save-Data 'shelf.json' $files
                    Load-Shelf
                }
            } finally { $script:state.dragging = $false }
        })
        $ok.Content='复制所选'
        $aux.Content='清空'
        $window.AllowDrop=$true
        $window.Add_PreviewDragOver({
            param($sender,$ev)
            $ev.Effects = if ($ev.Data.GetDataPresent([Windows.DataFormats]::FileDrop)) {'Copy'}else{'None'}
            $ev.Handled=$true
        })
        $window.Add_Drop({
            param($sender,$ev)
            if ($ev.Data.GetDataPresent([Windows.DataFormats]::FileDrop)) {
                $files=@(Read-Data 'shelf.json')
                foreach ($p in $ev.Data.GetData([Windows.DataFormats]::FileDrop)) {
                    if ($files.Count -lt 512 -and $files -notcontains $p) {$files+=$p}
                }
                Save-Data 'shelf.json' $files
                Load-Shelf
                $ev.Handled=$true
            }
        })
        $items.SelectionMode='Extended'
        $aux.Add_Click({
            Save-Data 'shelf.json' @()
            Load-Shelf
        })
        $items.Add_PreviewMouseLeftButtonDown({param($sender,$ev) $state.start=$ev.GetPosition($items)})
        $items.Add_PreviewMouseMove({
            param($sender,$ev)
            if ($ev.LeftButton -ne 'Pressed' -or !$state.start) {return}
            $pt = $ev.GetPosition($items)
            if ([Math]::Abs($pt.X-$state.start.X)+[Math]::Abs($pt.Y-$state.start.Y) -lt 6) {return}
            $state.start=$null
            [string[]]$files=@($items.SelectedItems | ForEach-Object {$_.Tag.path} | Where-Object {Test-Path -LiteralPath $_})
            if (!$files.Count) {return}
            $obj=[Windows.DataObject]::new([Windows.DataFormats]::FileDrop,$files)
            $state.dragging=$true
            try {[void][Windows.DragDrop]::DoDragDrop($items,$obj,[Windows.DragDropEffects]::Copy)} finally {$state.dragging=$false}
        })
        Load-Shelf
        $timer = [Windows.Threading.DispatcherTimer]::new()
        $timer.Interval=[timespan]::FromSeconds(1)
        $timer.Add_Tick({if ($state.stamp -ne [IO.File]::GetLastWriteTimeUtc((Join-Path $root 'shelf.json'))) {Load-Shelf}})
        if (!$Check) {$timer.Start()}
    } else {
        $clipSvg = 'M 6,4 H 4 Q 3,4 3,5 V 15 Q 3,16 4,16 H 14 Q 15,16 15,15 V 5 Q 15,4 14,4 H 12 M 6,2 H 12 V 5 H 6 Z M 6,9 H 12 M 6,12 H 10'
        Set-Svg $headerIcon $clipSvg
        Set-Svg $emptyIcon $clipSvg
        $heading.Text='剪贴板'
        $hint.Text='单击条目直接复制，点右侧 ☆ 可加密收藏在本机。'
        $queryPlaceholder.Text='搜索剪贴板历史…'
        $footerHint.Text='单击复制 · ↑↓ Enter'
        $headerAction.Content='★ 仅收藏'
        $headerAction.Visibility='Visible'
        $headerAction.Add_Click({
            $script:state.favOnly = !$script:state.favOnly
            if ($script:state.favOnly) {
                $headerAction.Background = $selectedBrush
                $headerAction.BorderBrush = $selectedBorderBrush
                $headerAction.Foreground = $accentBrush
            } else {
                $headerAction.Background = $cardBrush
                $headerAction.BorderBrush = $strokeBrush
                $headerAction.Foreground = $mutedBrush
            }
            Show-Rows
        })
        $aux.Visibility='Collapsed'
        $ok.Content='复制'
        $items.Add_MouseLeftButtonUp({
            param($s,$ev)
            if ($script:state.suppressClick) { $script:state.suppressClick = $false; return }
            if ($items.SelectedItem -and $items.SelectedItem.Tag) { Copy-Entry $items.SelectedItem.Tag }
        })
        if (!$Check) {$window.Add_ContentRendered({Load-Clipboard})} else { Show-Rows }
    }
}
$window.Title='Pudding · '+$heading.Text
if ($Check) {
    $window.Measure([Windows.Size]::new($window.Width,$window.Height))
    $window.Arrange([Windows.Rect]::new(0,0,$window.Width,$window.Height))
    $window.UpdateLayout()
    Write-Output $window.Title
} else { [void]$window.ShowDialog() }
