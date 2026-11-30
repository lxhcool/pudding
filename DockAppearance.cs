using System.Globalization;
using System.IO;
using System.Reflection;
using System.Text.Json;

namespace Pudding;

internal sealed record DockAppearance
{
    private const double ReferenceIconSize = 28;
    public double Height { get; init; } = 58;
    public double CornerRadius { get; init; } = 16;
    public double HorizontalPadding { get; init; } = 20;
    public string Background { get; init; } = "#C41A1C20";
    public double IconSize { get; init; } = ReferenceIconSize;
    public double HoverScale { get; init; } = 1.10;
    public double BottomGap { get; init; } = 10;

    internal double EffectiveHeight => Math.Max(IconSize + 16, Height + IconSize - ReferenceIconSize);
    internal DockControls Controls => new(IconSize, HoverScale, BottomGap);

    internal double Magnification(double distance, double reach)
    {
        double phase = Math.Min(distance / reach, 1);
        double influence = (1 + Math.Cos(Math.PI * phase)) / 2;
        return 1 + (HoverScale - 1) * influence;
    }

    internal bool IsValid =>
        Height is >= 40 and <= 90 &&
        CornerRadius >= 0 && CornerRadius <= Height / 2 &&
        HorizontalPadding is >= 0 and <= 80 &&
        Controls.IsValid &&
        Background is { Length: 7 or 9 } && Background[0] == '#' &&
        uint.TryParse(Background.AsSpan(1), NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out _);
}

internal sealed record DockControls(double IconSize, double HoverScale, double BottomGap)
{
    internal const double MaximumIconSize = 48;
    internal bool IsValid => IconSize is >= 16 and <= MaximumIconSize && HoverScale is >= 1 and <= 1.75 && BottomGap is >= 0 and <= 48;

    internal DockAppearance Apply(DockAppearance appearance) => appearance with
    {
        IconSize = IconSize, HoverScale = HoverScale, BottomGap = BottomGap
    };
}

internal sealed class DockAppearanceFile
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNameCaseInsensitive = true,
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        WriteIndented = true
    };
    private readonly string _path;
    private readonly string _preferencesPath;
    private DateTime? _lastRead;
    private DockAppearance _defaults = new();
    private DockControls? _saved;
    private DockControls? _preview;

    internal DockAppearanceFile() : this(FindStyleFile(), Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Pudding", "dock-settings.json")) { }

    internal DockAppearanceFile(string stylePath, string preferencesPath)
    {
        _path = stylePath;
        _preferencesPath = preferencesPath;
        Refresh();
        try
        {
            if (File.Exists(_preferencesPath) && JsonSerializer.Deserialize<DockControls>(
                File.ReadAllText(_preferencesPath), JsonOptions) is { IsValid: true } saved)
                _saved = saved;
        }
        catch (JsonException) { }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }

    internal DockAppearance Committed => _saved?.Apply(_defaults) ?? _defaults;
    internal DockAppearance Current => _preview?.Apply(_defaults) ?? Committed;
    internal DockControls DefaultControls => _defaults.Controls;

    internal void Preview(DockControls? controls) => _preview = controls;

    internal void Save(DockControls controls)
    {
        if (!controls.IsValid)
            throw new ArgumentOutOfRangeException(nameof(controls));

        Directory.CreateDirectory(Path.GetDirectoryName(_preferencesPath)!);
        string staged = _preferencesPath + ".tmp";
        File.WriteAllText(staged, JsonSerializer.Serialize(controls, JsonOptions));
        File.Move(staged, _preferencesPath, overwrite: true);
        _saved = controls;
        _preview = null;
    }

    internal bool Refresh()
    {
        try
        {
            var file = new FileInfo(_path);
            if (!file.Exists || file.LastWriteTimeUtc == _lastRead)
                return false;

            string json = File.ReadAllText(_path);
            _lastRead = file.LastWriteTimeUtc;

            // A file mid-save can be incomplete. Keep the last valid layout until the next save.
            if (JsonSerializer.Deserialize<DockAppearance>(json, JsonOptions) is { IsValid: true } appearance)
            {
                var previous = Current;
                _defaults = appearance;
                return Current != previous;
            }
        }
        catch (JsonException) { }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
        return false;
    }

    private static string FindStyleFile()
    {
        var previewPath = typeof(DockAppearanceFile).Assembly
            .GetCustomAttributes<AssemblyMetadataAttribute>()
            .FirstOrDefault(attribute => attribute.Key == "PuddingPreviewStylePath")?.Value;
        return File.Exists(previewPath) ? previewPath! : Path.Combine(AppContext.BaseDirectory, "dock-style.json");
    }
}
