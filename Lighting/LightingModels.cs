using System.Globalization;
using System.Text.Json;
using System.Windows.Media;

namespace Pudding.Lighting;

internal sealed record LightDevice(string Id, string Name, string Model, string SpecType, bool Online)
{
    public override string ToString() => Name;
}

internal sealed record LightProperty(string Name, int Service, int Id, bool Readable, bool Writable,
    int Minimum, int Maximum, int Step, IReadOnlyList<LightScene> Choices);
internal sealed record LightScene(int Value, string Name);
internal sealed record LightSnapshot(LightDevice Device, IReadOnlyDictionary<string, LightProperty> Properties,
    IReadOnlyDictionary<string, JsonElement> Values)
{
    internal int? Number(string name) => Values.TryGetValue(name, out var value) && value.TryGetInt32(out int number) ? number : null;
    internal bool? Power => Values.TryGetValue("on", out var value) && value.ValueKind is JsonValueKind.True or JsonValueKind.False ? value.GetBoolean() : null;
    internal bool CanWrite(string name) => Properties.TryGetValue(name, out var prop) && prop.Writable;
}

internal static class LightingColor
{
    internal static int ToRgb(Color color) => (color.R << 16) | (color.G << 8) | color.B;
    internal static Color FromRgb(int value) => Color.FromRgb((byte)(value >> 16), (byte)(value >> 8), (byte)value);
    internal static bool TryHex(string text, out Color color)
    {
        string hex = text.Trim().TrimStart('#');
        if (hex.Length == 6 && int.TryParse(hex, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out int value))
        { color = FromRgb(value); return true; }
        color = Colors.White;
        return false;
    }
    internal static Color FromHsv(double hue, double saturation, double value)
    {
        hue = ((hue % 360) + 360) % 360;
        saturation = Math.Clamp(saturation, 0, 1); value = Math.Clamp(value, 0, 1);
        double c = value * saturation, x = c * (1 - Math.Abs((hue / 60) % 2 - 1)), m = value - c;
        var (r, g, b) = hue switch
        {
            < 60 => (c, x, 0d), < 120 => (x, c, 0d), < 180 => (0d, c, x),
            < 240 => (0d, x, c), < 300 => (x, 0d, c), _ => (c, 0d, x)
        };
        return Color.FromRgb((byte)Math.Round((r + m) * 255), (byte)Math.Round((g + m) * 255), (byte)Math.Round((b + m) * 255));
    }
    internal static (double Hue, double Saturation, double Value) ToHsv(Color color)
    {
        double r = color.R / 255d, g = color.G / 255d, b = color.B / 255d;
        double max = Math.Max(r, Math.Max(g, b)), min = Math.Min(r, Math.Min(g, b)), delta = max - min;
        double hue = delta == 0 ? 0 : max == r ? 60 * (((g - b) / delta) % 6) : max == g ? 60 * ((b - r) / delta + 2) : 60 * ((r - g) / delta + 4);
        return ((hue + 360) % 360, max == 0 ? 0 : delta / max, max);
    }
}
