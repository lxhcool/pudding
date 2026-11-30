using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Pudding;

internal static class DockMenuIcons
{
    internal static readonly Geometry Start = Parse("M 0,0 H 11 V 11 H 0 Z M 13,0 H 24 V 11 H 13 Z " +
        "M 0,13 H 11 V 24 H 0 Z M 13,13 H 24 V 24 H 13 Z");

    internal static readonly Geometry Wifi = Parse("M 2,8 C 7,3 17,3 22,8 M 5,12 C 9,8 15,8 19,12 M 8,16 C 10,14 14,14 16,16 M 11.8,19 H 12.2");
    internal static readonly Geometry TaskManager = Parse("M 5,4 H 19 Q 22,4 22,7 V 17 Q 22,20 19,20 H 5 Q 2,20 2,17 V 7 Q 2,4 5,4 Z M 5,13 H 8 L 10.5,8 L 14,16 L 16,11 H 19");
    internal static readonly Geometry WiredNetwork = Parse("M 14,4 H 4 A 2,2 0 0 0 2,6 V 15 A 2,2 0 0 0 4,17 H 14 M 9,17 V 21 M 5,21 H 13 M 17,4 H 22 V 9 H 17 Z M 19.5,9 V 18 A 3,3 0 0 1 16.5,21");
    internal static readonly Geometry OfflineNetwork = Parse("M 12,2 A 10,10 0 1 0 12,22 A 10,10 0 1 0 12,2 Z M 2,12 H 22 M 12,2 C 6,7 6,17 12,22 M 12,2 C 18,7 18,17 12,22");
    internal static readonly Geometry Bluetooth = Parse("M 7,6 L 17,16 L 12,21 V 3 L 17,8 L 7,18");
    private const string Speaker = "M 3,9 H 7 L 12,5 V 19 L 7,15 H 3 Z";
    internal static readonly Geometry Volume = Parse(Speaker + " M 15,8 C 17,10 17,14 15,16 M 18,5 C 22,9 22,15 18,19");
    internal static readonly Geometry Muted = Parse(Speaker + " M 16,9 L 22,15 M 22,9 L 16,15");
    internal static readonly Geometry Music = Parse("M 9,18 V 6 L 20,3 V 15 M 9,18 C 9,22 3,22 3,19 C 3,16 9,15 9,18 M 20,15 C 20,19 14,19 14,16 C 14,13 20,12 20,15");
    internal static readonly Geometry MusicPlay = Parse("M 8,4 L 20,12 L 8,20 Z");
    internal static readonly Geometry MusicPause = Parse("M 7,4 H 10 V 20 H 7 Z M 14,4 H 17 V 20 H 14 Z");
    internal static readonly Geometry MusicPending = Parse("M 2,10 H 6 V 14 H 2 Z M 10,10 H 14 V 14 H 10 Z M 18,10 H 22 V 14 H 18 Z");
    internal static readonly Geometry MusicPrevious = Parse("M 4,5 H 6 V 19 H 4 Z M 19,5 L 8,12 L 19,19 Z");
    internal static readonly Geometry MusicNext = Parse("M 20,5 H 18 V 19 H 20 Z M 5,5 L 16,12 L 5,19 Z");
    internal static readonly Geometry Check = Parse("M 5,12 L 10,17 L 19,7");
    internal static readonly Geometry Theme = Parse("M 12,7 A 5,5 0 1 0 12,17 A 5,5 0 1 0 12,7 M 12,1.5 V 4 M 12,20 V 22.5 M 1.5,12 H 4 M 20,12 H 22.5 M 4.5,4.5 L 6.3,6.3 M 17.7,17.7 L 19.5,19.5 M 4.5,19.5 L 6.3,17.7 M 17.7,6.3 L 19.5,4.5");
    internal static readonly Geometry InputUnavailable = FitStatusGlyph(Parse("""
        F0 M 3,5 H 21 Q 23,5 23,7 V 17 Q 23,19 21,19 H 3 Q 1,19 1,17 V 7 Q 1,5 3,5 Z
        M 3,6.7 H 21 Q 21.3,6.7 21.3,7 V 17 Q 21.3,17.3 21,17.3 H 3 Q 2.7,17.3 2.7,17 V 7 Q 2.7,6.7 3,6.7 Z
        M 5,9 H 7 V 11 H 5 Z M 9,9 H 11 V 11 H 9 Z M 13,9 H 15 V 11 H 13 Z M 17,9 H 19 V 11 H 17 Z
        M 5,13 H 7 V 15 H 5 Z M 9,13 H 19 V 15 H 9 Z
        """), 14.75);

    private static readonly Dictionary<Geometry, Geometry> StatusGlyphs =
        new[] { Wifi, WiredNetwork, OfflineNetwork, Volume, Muted }.ToDictionary(glyph => glyph, glyph => FitStatusGlyph(glyph, 14.75));

    private static readonly Dictionary<string, Geometry> InputGlyphs =
        new[] { "中", "英", "日", "한" }.ToDictionary(text => text, CreateInputGlyph);

    internal static Geometry StatusGlyph(Geometry glyph) => StatusGlyphs[glyph];
    internal static Geometry InputGlyph(string text) => InputGlyphs[text];

    private static Geometry CreateInputGlyph(string text)
    {
        var typeface = new Typeface(new FontFamily("Microsoft YaHei UI, Segoe UI"), FontStyles.Normal, FontWeights.Medium, FontStretches.Normal);
        var formatted = new FormattedText(text, CultureInfo.GetCultureInfo("zh-CN"), FlowDirection.LeftToRight, typeface, 16, Brushes.White, 1);
        return FitStatusGlyph(formatted.BuildGeometry(new Point()), 13.25);
    }

    private static Geometry FitStatusGlyph(Geometry glyph, double visibleSize)
    {
        const double size = 16;
        var bounds = glyph.Bounds;
        double scale = visibleSize / Math.Max(bounds.Width, bounds.Height);
        double x = size / 2 - (bounds.Left + bounds.Width / 2) * scale;
        double y = size / 2 - (bounds.Top + bounds.Height / 2) * scale;
        var result = glyph.Clone();
        result.Transform = new MatrixTransform(scale, 0, 0, scale, x, y);
        result.Freeze();
        return result;
    }

    internal static readonly Geometry Exit = Parse("M 12,4 H 5 Q 4,4 4,5 V 19 Q 4,20 5,20 H 12 M 10,12 H 21 M 17,8 L 21,12 L 17,16");

    internal static readonly Geometry Home = Parse("M 3,10 L 12,3 L 21,10 M 5,9 V 19 Q 5,21 7,21 H 17 Q 19,21 19,19 V 9 M 9,21 V 14 H 15 V 21");
    internal static readonly Geometry Taskbar = Parse("M 5,7 H 19 Q 22,7 22,10 V 15 Q 22,18 19,18 H 5 Q 2,18 2,15 V 10 Q 2,7 5,7 Z M 6,11 V 14 M 10,11 V 14 M 14,11 V 14 M 18,11 V 14");
    internal static readonly Geometry Shield = Parse("M 12,3 L 19,6 V 11.5 C 19,16.2 16,19.4 12,21 C 8,19.4 5,16.2 5,11.5 V 6 Z M 12,8.5 V 13.5 M 9.5,11 H 14.5");
    internal static readonly Geometry Folder = Parse("M 3,7 Q 3,5 5,5 H 9.5 L 11.5,7.5 H 19 Q 21,7.5 21,9.5 V 17 Q 21,19 19,19 H 5 Q 3,19 3,17 Z");
    internal static readonly Geometry CopyPath = Parse("M 9,9 H 18 Q 20,9 20,11 V 19 Q 20,21 18,21 H 9 Q 7,21 7,19 V 11 Q 7,9 9,9 Z M 15,9 V 6 Q 15,4 13,4 H 6 Q 4,4 4,6 V 14 Q 4,16 6,16 H 7");
    internal static readonly Geometry Properties = Parse("M 12,3 A 9,9 0 1 0 12,21 A 9,9 0 1 0 12,3 Z M 12,11 V 16 M 12,8 H 12.01");

    // Hugeicons Stroke Rounded, @hugeicons/core-free-icons 4.4.0.
    // https://github.com/hugeicons/hugeicons   License: licenses/Hugeicons.txt
    internal static readonly Geometry Close = Parse("""
        M18.9991 19 L5 5.00098
        M19 5 L5.00092 18.999
        """);

    internal static readonly Geometry File = Parse("""
        M8 7 L16 7 M8 11 L12 11
        M13 21.5 V21 C13 18.1716 13 16.7574 13.8787 15.8787 C14.7574 15 16.1716 15 19 15 H19.5
        M20 13.3431 V10 C20 6.22876 20 4.34315 18.8284 3.17157 C17.6569 2 15.7712 2 12 2
        C8.22877 2 6.34315 2 5.17157 3.17157 C4 4.34314 4 6.22876 4 10 L4 14.5442
        C4 17.7892 4 19.4117 4.88607 20.5107 C5.06508 20.7327 5.26731 20.9349 5.48933 21.1139
        C6.58831 22 8.21082 22 11.4558 22 C12.1614 22 12.5141 22 12.8372 21.886
        C12.9044 21.8623 12.9702 21.835 13.0345 21.8043 C13.3436 21.6564 13.593 21.407 14.0919 20.9081
        L18.8284 16.1716 C19.4065 15.5935 19.6955 15.3045 19.8478 14.9369 C20 14.5694 20 14.1606 20 13.3431 Z
        """);

    internal static readonly Geometry Pin = Parse("""
        M3 21 L8 16
        M13.2585 18.8714 C9.51516 18.0215 5.97844 14.4848 5.12853 10.7415
        C4.99399 10.1489 4.92672 9.85266 5.12161 9.37197 C5.3165 8.89129 5.55457 8.74255 6.03071 8.44509
        C7.10705 7.77265 8.27254 7.55888 9.48209 7.66586 C11.1793 7.81598 12.0279 7.89104 12.4512 7.67048
        C12.8746 7.44991 13.1622 6.93417 13.7376 5.90269 L14.4664 4.59604
        C14.9465 3.73528 15.1866 3.3049 15.7513 3.10202 C16.316 2.89913 16.6558 3.02199 17.3355 3.26771
        C18.9249 3.84236 20.1576 5.07505 20.7323 6.66449 C20.978 7.34417 21.1009 7.68401 20.898 8.2487
        C20.6951 8.8134 20.2647 9.05346 19.4039 9.53358 L18.0672 10.2792
        C17.0376 10.8534 16.5229 11.1406 16.3024 11.568 C16.0819 11.9955 16.162 12.8256 16.3221 14.4859
        C16.4399 15.7068 16.2369 16.88 15.5555 17.9697 C15.2577 18.4458 15.1088 18.6839 14.6283 18.8786
        C14.1477 19.0733 13.8513 19.006 13.2585 18.8714 Z
        """);

    internal static readonly Geometry Unpin = Parse("""
        M7.5 8 C6.95863 8.1281 6.49932 8.14239 5.99268 8.45891
        C5.07234 9.03388 4.85108 9.71674 5.08821 10.7612 C5.94028 14.5139 9.48599 18.0596 13.2388 18.9117
        C14.2834 19.1489 14.9661 18.928 15.5416 18.0077 C15.8411 17.5288 15.8716 17.0081 16 16.5
        M12 7.79915 C12.1776 7.77794 12.3182 7.74034 12.4295 7.68235
        C13.3997 7.17686 13.9291 5.53361 14.4498 4.60009 C14.9311 3.73715 15.1718 3.30567 15.7379 3.10227
        C16.3041 2.89888 16.6448 3.02205 17.3262 3.26839 C18.9197 3.8445 20.1555 5.08032 20.7316 6.6738
        C20.9779 7.35521 21.1011 7.69591 20.8977 8.26204 C20.6943 8.82817 20.2628 9.06884 19.3999 9.55018
        C18.4608 10.074 16.7954 10.6108 16.2905 11.5898 C16.2345 11.6983 16.1978 11.8327 16.1769 12
        M3 21 L8 16
        M3 3 L21 21
        """);

    internal static readonly Geometry Windows = Parse("""
        M7.5 14.5 C7.5 11.2002 7.5 9.55025 8.52513 8.52513 C9.55025 7.5 11.2002 7.5 14.5 7.5
        C17.7998 7.5 19.4497 7.5 20.4749 8.52513 C21.5 9.55025 21.5 11.2002 21.5 14.5
        C21.5 17.7998 21.5 19.4497 20.4749 20.4749 C19.4497 21.5 17.7998 21.5 14.5 21.5
        C11.2002 21.5 9.55025 21.5 8.52513 20.4749 C7.5 19.4497 7.5 17.7998 7.5 14.5 Z
        M7.5 16.5 C6.10355 16.5 5.40533 16.5 4.84402 16.3036
        C3.83866 15.9518 3.0482 15.1613 2.69641 14.156 C2.5 13.5947 2.5 12.8964 2.5 11.5 V9.5
        C2.5 6.20017 2.5 4.55025 3.52513 3.52513 C4.55025 2.5 6.20017 2.5 9.5 2.5 H11.5
        C12.8964 2.5 13.5947 2.5 14.156 2.69641 C15.1613 3.0482 15.9518 3.83866 16.3036 4.84402
        C16.5 5.40533 16.5 6.10355 16.5 7.5
        """);

    internal static readonly Geometry Settings = Parse("""
        M15.5 12 C15.5 13.933 13.933 15.5 12 15.5 C10.067 15.5 8.5 13.933 8.5 12
        C8.5 10.067 10.067 8.5 12 8.5 C13.933 8.5 15.5 10.067 15.5 12 Z
        M21.011 14.0965 C21.5329 13.9558 21.7939 13.8854 21.8969 13.7508 C22 13.6163 22 13.3998 22 12.9669
        V11.0332 C22 10.6003 22 10.3838 21.8969 10.2493 C21.7938 10.1147 21.5329 10.0443 21.011 9.90358
        C19.0606 9.37759 17.8399 7.33851 18.3433 5.40087 C18.4817 4.86799 18.5509 4.60156 18.4848 4.44529
        C18.4187 4.28902 18.2291 4.18134 17.8497 3.96596 L16.125 2.98673
        C15.7528 2.77539 15.5667 2.66972 15.3997 2.69222 C15.2326 2.71472 15.0442 2.90273 14.6672 3.27873
        C13.208 4.73448 10.7936 4.73442 9.33434 3.27864 C8.95743 2.90263 8.76898 2.71463 8.60193 2.69212
        C8.43489 2.66962 8.24877 2.77529 7.87653 2.98663 L6.15184 3.96587
        C5.77253 4.18123 5.58287 4.28891 5.51678 4.44515 C5.45068 4.6014 5.51987 4.86787 5.65825 5.4008
        C6.16137 7.3385 4.93972 9.37763 2.98902 9.9036 C2.46712 10.0443 2.20617 10.1147 2.10308 10.2492
        C2 10.3838 2 10.6003 2 11.0332 V12.9669 C2 13.3998 2 13.6163 2.10308 13.7508
        C2.20615 13.8854 2.46711 13.9558 2.98902 14.0965 C4.9394 14.6225 6.16008 16.6616 5.65672 18.5992
        C5.51829 19.1321 5.44907 19.3985 5.51516 19.5548 C5.58126 19.7111 5.77092 19.8188 6.15025 20.0341
        L7.87495 21.0134 C8.24721 21.2247 8.43334 21.3304 8.6004 21.3079
        C8.76746 21.2854 8.95588 21.0973 9.33271 20.7213 C10.7927 19.2644 13.2088 19.2643 14.6689 20.7212
        C15.0457 21.0973 15.2341 21.2853 15.4012 21.3078 C15.5682 21.3303 15.7544 21.2246 16.1266 21.0133
        L17.8513 20.034 C18.2307 19.8187 18.4204 19.711 18.4864 19.5547
        C18.5525 19.3984 18.4833 19.132 18.3448 18.5991 C17.8412 16.6616 19.0609 14.6226 21.011 14.0965 Z
        """);

    private static Geometry Parse(string data)
    {
        var geometry = Geometry.Parse(data);
        geometry.Freeze();
        return geometry;
    }
}

internal static class PuddingIconArtwork
{
    internal static readonly BitmapSource Source = Load();

    internal static BitmapSource AtSize(int pixels)
    {
        double scale = (double)pixels / Math.Max(Source.PixelWidth, Source.PixelHeight);
        if (scale >= 1)
            return Source;

        var resized = new TransformedBitmap(Source, new ScaleTransform(scale, scale));
        resized.Freeze();
        return resized;
    }

    private static BitmapSource Load()
    {
        var icon = new BitmapImage();
        icon.BeginInit();
        icon.UriSource = new Uri("pack://application:,,,/Pudding;component/assets/Pudding.png");
        icon.DecodePixelWidth = 144;
        icon.CacheOption = BitmapCacheOption.OnLoad;
        icon.EndInit();
        var source = new FormatConvertedBitmap(icon, PixelFormats.Pbgra32, null, 0);
        var artwork = ShellApps.CropIconPadding(source, out _);
        artwork.Freeze();
        return artwork;
    }
}

internal sealed class PuddingDockIcon : Image
{
    private BitmapSource _restingIcon = PuddingIconArtwork.Source;
    private bool _magnified;

    internal PuddingDockIcon()
    {
        Source = _restingIcon;
        IsHitTestVisible = false;
        RenderOptions.SetBitmapScalingMode(this, BitmapScalingMode.HighQuality);
    }

    internal void SetMagnified(bool magnified)
    {
        if (_magnified == magnified)
            return;

        _magnified = magnified;
        Source = magnified ? PuddingIconArtwork.Source : _restingIcon;
    }

    protected override void OnRenderSizeChanged(SizeChangedInfo sizeInfo)
    {
        base.OnRenderSizeChanged(sizeInfo);
        UpdateRestingIcon(VisualTreeHelper.GetDpi(this));
    }

    protected override void OnDpiChanged(DpiScale oldDpi, DpiScale newDpi)
    {
        base.OnDpiChanged(oldDpi, newDpi);
        UpdateRestingIcon(newDpi);
    }

    private void UpdateRestingIcon(DpiScale dpi)
    {
        var original = PuddingIconArtwork.Source;
        int pixels = Math.Min(Math.Max(original.PixelWidth, original.PixelHeight),
            (int)Math.Round(Math.Min(ActualWidth * dpi.DpiScaleX, ActualHeight * dpi.DpiScaleY)));
        if (pixels < 1 || Math.Max(_restingIcon.PixelWidth, _restingIcon.PixelHeight) == pixels)
            return;

        // Filter the transparent edges at the actual display size before composition.
        _restingIcon = PuddingIconArtwork.AtSize(pixels);
        if (!_magnified)
            Source = _restingIcon;
    }
}

