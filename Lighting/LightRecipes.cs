using System.IO;
using System.Text.Json;
using System.Windows.Media;

namespace Pudding.Lighting;

internal enum LightEffect { Static, Breathe, Gradient, Cycle }
internal sealed record LightRecipe
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public LightEffect Effect { get; init; }
    public bool White { get; init; }
    public int Temperature { get; init; } = 2700;
    public string[] Colors { get; init; } = ["#FFB566"];
    public int Brightness { get; init; } = 40;
    public int MinimumBrightness { get; init; } = 10;
    public double PeriodSeconds { get; init; } = 16;
    internal bool Dynamic => Effect != LightEffect.Static;
    internal string EffectName => Effect switch { LightEffect.Breathe => "呼吸", LightEffect.Gradient => "渐变", LightEffect.Cycle => "循环", _ => "静态" };
    internal string Summary => $"{(Dynamic ? EffectName + " · " + PeriodSeconds.ToString("0") + "秒" : White ? Temperature + "K" : Colors[0])} · {Brightness}%";
    internal bool Supports(LightSnapshot snapshot) => snapshot.CanWrite("brightness") && snapshot.CanWrite(White ? "color-temperature" : "color");
    internal LightRecipe Normalize()
    {
        string name = (Name ?? "").Trim();
        if (name.Length is < 1 or > 24) throw new ArgumentException("名称需要 1–24 个字。");
        if (!Enum.IsDefined(Effect) || Brightness is < 1 or > 100 ||
            Effect == LightEffect.Breathe && (MinimumBrightness < 1 || MinimumBrightness > Brightness) ||
            Dynamic && (PeriodSeconds is < 6 or > 600 || !double.IsFinite(PeriodSeconds)) ||
            White && (Temperature is < 1000 or > 20000))
            throw new ArgumentException("请检查亮度、色温和周期。周期为 6–600 秒，最低亮度不能高于最高亮度。");
        if (White && Effect is LightEffect.Gradient or LightEffect.Cycle) throw new ArgumentException("渐变和循环需要使用彩光。");
        string[] palette = White ? ["#FFFFFF"] : Colors;
        if (palette is null || palette.Length is < 1 or > 8 || palette.Any(c => c is null || !LightingColor.TryHex(c, out _))) throw new ArgumentException("请输入 1–8 个 HEX 颜色，用逗号分隔。");
        if (Effect is LightEffect.Gradient or LightEffect.Cycle && palette.Length < 2) throw new ArgumentException("渐变和循环至少需要两个颜色。");
        return this with { Name = name, MinimumBrightness = Math.Clamp(MinimumBrightness, 1, Brightness), PeriodSeconds = Dynamic ? PeriodSeconds : 16, Temperature = White ? Temperature : 2700,
            Colors = palette.Select(c => { LightingColor.TryHex(c, out var color); return $"#{LightingColor.ToRgb(color):X6}"; }).ToArray() };
    }
    internal Dictionary<string, object> Frame(LightSnapshot snapshot, double elapsedSeconds, bool power = false)
    {
        if (!Supports(snapshot)) throw new InvalidOperationException("这台灯暂不支持此预设。");
        double phase = ((elapsedSeconds / PeriodSeconds) % 1 + 1) % 1;
        double brightness = Effect == LightEffect.Breathe ? MinimumBrightness + (Brightness - MinimumBrightness) * (1 - Math.Cos(phase * Math.PI * 2)) / 2 : Brightness;
        var frame = new Dictionary<string, object>();
        if (power && snapshot.CanWrite("on")) frame["on"] = true;
        if (White) frame["color-temperature"] = Clamp(snapshot.Properties["color-temperature"], Temperature);
        else
        {
            var palette = Colors.Select(hex => { LightingColor.TryHex(hex, out var color); return color; }).ToArray();
            Color color = palette[0];
            if (Effect == LightEffect.Gradient)
            {
                double position = (1 - Math.Cos(phase * Math.PI * 2)) / 2 * (palette.Length - 1);
                int index = Math.Min((int)position, palette.Length - 1);
                color = Blend(palette[index], palette[Math.Min(index + 1, palette.Length - 1)], position - index);
            }
            else if (Effect == LightEffect.Cycle)
            {
                double position = phase * palette.Length;
                int index = (int)position;
                double fraction = position - index;
                color = Blend(palette[index % palette.Length], palette[(index + 1) % palette.Length], fraction * fraction * (3 - 2 * fraction));
            }
            frame["color"] = Math.Max(1, LightingColor.ToRgb(color));
        }
        frame["brightness"] = Clamp(snapshot.Properties["brightness"], brightness);
        return frame;
    }
    private static int Clamp(LightProperty prop, double value)
    {
        int step = Math.Max(1, prop.Step);
        return Math.Clamp(prop.Minimum + (int)Math.Round((value - prop.Minimum) / step) * step, prop.Minimum, prop.Maximum);
    }
    private static Color Blend(Color a, Color b, double t) => Color.FromRgb((byte)Math.Round(a.R + (b.R - a.R) * t), (byte)Math.Round(a.G + (b.G - a.G) * t), (byte)Math.Round(a.B + (b.B - a.B) * t));
}

internal sealed class LightRecipeStore
{
    internal static readonly LightRecipeStore Shared = new(Path.Combine(LightingAccountStore.DirectoryPath, "recipes.json"));
    private readonly string _path;
    private List<LightRecipe> _custom = [];
    private LightRecipe? _removed;
    internal event Action? Changed;
    internal IReadOnlyList<LightRecipe> All => Defaults.Concat(_custom).ToArray();
    internal static IReadOnlyList<LightRecipe> Defaults { get; } = new LightRecipe[]
    {
        new() { Id = "reading", Name = "专注阅读", White = true, Temperature = 4000, Brightness = 70 },
        new() { Id = "evening", Name = "晚间暖光", White = true, Temperature = 2700, Brightness = 25 },
        new() { Id = "night", Name = "柔和夜灯", White = true, Temperature = 2200, Brightness = 5, MinimumBrightness = 1 },
        new() { Id = "peach", Name = "蜜桃日落", Colors = ["#FF9E70"], Brightness = 40 },
        new() { Id = "blue", Name = "雾蓝时刻", Colors = ["#7BA5FF"], Brightness = 30 },
        new() { Id = "mint", Name = "薄荷森林", Colors = ["#9CE4BB"], Brightness = 35 },
        new() { Id = "breathe", Name = "暖光呼吸", Effect = LightEffect.Breathe, White = true, Temperature = 2700, Brightness = 40, MinimumBrightness = 10, PeriodSeconds = 12 },
        new() { Id = "gradient", Name = "晚霞渐变", Effect = LightEffect.Gradient, Colors = ["#FFAC76", "#B196EE"], Brightness = 40, PeriodSeconds = 20 },
        new() { Id = "cycle", Name = "极光流转", Effect = LightEffect.Cycle, Colors = ["#9CE4BB", "#7BA5FF", "#B196EE"], Brightness = 35, PeriodSeconds = 30 }
    };
    internal LightRecipeStore(string path)
    {
        _path = path;
        foreach (string candidate in new[] { path, path + ".bak" })
        {
            try
            {
                if (!File.Exists(candidate)) continue;
                _custom = (JsonSerializer.Deserialize<LightRecipe[]>(File.ReadAllText(candidate)) ?? []).Select(r => r?.Normalize() ?? throw new ArgumentException("Invalid preset.")).ToList();
                break;
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException or ArgumentException) { }
        }
    }
    internal bool IsCustom(string id) => _custom.Any(r => r.Id == id);
    internal LightRecipe Save(LightRecipe recipe)
    {
        recipe = recipe.Normalize();
        if (!IsCustom(recipe.Id)) recipe = recipe with { Id = "custom-" + Guid.NewGuid().ToString("N") };
        var next = _custom.Where(r => r.Id != recipe.Id).Append(recipe).ToList();
        Write(next); _custom = next; Changed?.Invoke(); return recipe;
    }
    internal void Remove(string id)
    {
        var removed = _custom.FirstOrDefault(r => r.Id == id);
        var next = _custom.Where(r => r.Id != id).ToList();
        Write(next); _custom = next; _removed = removed; Changed?.Invoke();
    }
    internal void UndoRemove()
    {
        if (_removed is null) return;
        var next = _custom.Append(_removed).ToList();
        Write(next); _custom = next; _removed = null; Changed?.Invoke();
    }
    private void Write(List<LightRecipe> next)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(_path))!);
        if (File.Exists(_path)) File.Copy(_path, _path + ".bak", true);
        string temporary = _path + ".tmp";
        try
        {
            File.WriteAllText(temporary, JsonSerializer.Serialize(next, new JsonSerializerOptions { WriteIndented = true }));
            File.Move(temporary, _path, true);
        }
        finally { if (File.Exists(temporary)) File.Delete(temporary); }
    }
}
