using System.IO;
using System.Text.Json;

namespace Pudding;

internal sealed record PuddingPreferences
{
    public bool DockEnabled { get; init; } = true;
    public bool HideWindowsTaskbar { get; init; }
    public bool ShowWallpaperEngine { get; init; } = true;
    public bool ShowNotificationBell { get; init; } = true;
    public PuddingThemeMode Theme { get; init; } = PuddingThemeMode.System;
    public QuickControlModules QuickControls { get; init; } = QuickControlModules.All;
    public int QuickControlsSchema { get; init; } = 1;
}

internal sealed class PuddingPreferencesFile
{
    private readonly string _path;
    private static readonly JsonSerializerOptions Options = new() { WriteIndented = true, PropertyNameCaseInsensitive = true };
    internal PuddingPreferences Current { get; private set; }
    internal PuddingPreferencesFile(string? path = null)
    {
        _path = path ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Pudding", "preferences.json");
        Current = new();
        try
        {
            if (File.Exists(_path))
            {
                using var document = JsonDocument.Parse(File.ReadAllText(_path));
                if (document.RootElement.Deserialize<PuddingPreferences>(Options) is { } saved)
                {
                    // Introduce Lighting once. Later, hiding it in Edit stays hidden.
                    if (!document.RootElement.TryGetProperty(nameof(PuddingPreferences.QuickControlsSchema), out _))
                        saved = saved with { QuickControls = saved.QuickControls | QuickControlModules.Lighting };
                    Current = Normalize(saved);
                }
            }
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or JsonException) { }
    }

    internal void Save(PuddingPreferences value)
    {
        value = Normalize(value);
        Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
        string staged = _path + ".tmp";
        File.WriteAllText(staged, JsonSerializer.Serialize(value, Options));
        File.Move(staged, _path, true);
        Current = value;
    }

    private static PuddingPreferences Normalize(PuddingPreferences value) => value with
    {
        Theme = Enum.IsDefined(value.Theme) ? value.Theme : PuddingThemeMode.System,
        QuickControls = value.QuickControls & QuickControlModules.All,
        HideWindowsTaskbar = value.DockEnabled && value.HideWindowsTaskbar
    };
}
