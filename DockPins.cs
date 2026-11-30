using System.IO;
using System.Text.Json;

namespace Pudding;

internal static class DockPins
{
    private static readonly string Folder = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Pudding");
    private static readonly string FilePath = Path.Combine(Folder, "pins.json");
    private static readonly string Shortcuts = Path.Combine(Folder, "Shortcuts");

    internal static List<DockApp> Read(ShellApps apps)
    {
        try
        {
            if (File.Exists(FilePath) && JsonSerializer.Deserialize<DockApp[]>(File.ReadAllText(FilePath)) is { } pins)
            {
                return pins.Where(app => app is not null &&
                    !string.IsNullOrWhiteSpace(app.Id) &&
                    !string.IsNullOrWhiteSpace(app.Name) &&
                    !string.IsNullOrWhiteSpace(app.LaunchItem))
                    .Select(app => !ShellApps.IsShortcut(app.LaunchItem) && apps.Find(app.Id) is { } registered
                        ? registered with { Background = app.Background } : app)
                    .Select(TrayIcons.UseProductName)
                    .DistinctBy(app => app.Id, StringComparer.OrdinalIgnoreCase)
                    .ToList();
            }
        }
        catch (JsonException) { }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }

        string[] defaultIds =
        [
            "Microsoft.Windows.Explorer",
            apps.Find("Chrome") is null ? "MSEdge" : "Chrome",
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        ];
        return defaultIds.Select(apps.Find).OfType<DockApp>().ToList();
    }

    internal static void Write(IReadOnlyList<DockApp> pins)
    {
        Directory.CreateDirectory(Folder);
        string temporary = FilePath + ".tmp";
        File.WriteAllText(temporary, JsonSerializer.Serialize(pins));
        File.Move(temporary, FilePath, overwrite: true);
    }

    internal static string CopyShortcut(string source)
    {
        Directory.CreateDirectory(Shortcuts);
        string copy = Path.Combine(Shortcuts, Guid.NewGuid().ToString("N") + Path.GetExtension(source));
        try
        {
            File.Copy(source, copy);
            return copy;
        }
        catch
        {
            DeleteShortcut(copy);
            throw;
        }
    }

    internal static void DeleteShortcut(string path)
    {
        if (!ShellApps.IsShortcut(path) || !ShellApps.SameId(Path.GetDirectoryName(path), Shortcuts) ||
            !Guid.TryParseExact(Path.GetFileNameWithoutExtension(path), "N", out _))
            return;

        try { File.Delete(path); }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }
}
