using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Pudding;

internal sealed record DockApp(string Id, string Name, string LaunchItem, string? ImagePath, bool Background = false);

internal sealed class ShellApps
{
    private const string AppsFolder = @"shell:AppsFolder\";
    private const int IconCacheCapacity = 64;
    private readonly DockApp[] _catalog = ReadCatalog();
    private readonly Dictionary<string, LinkedListNode<(string Id, ImageSource? Image)>> _icons = new(StringComparer.OrdinalIgnoreCase);
    private readonly LinkedList<(string Id, ImageSource? Image)> _recentIcons = new();
    private readonly Dictionary<string, bool> _weGameExecutables = new(StringComparer.OrdinalIgnoreCase);

    internal IReadOnlyList<DockApp> Catalog => _catalog;

    internal DockApp? Find(string id) =>
        Array.Find(_catalog, app => SameId(app.Id, id));

    internal static bool IsShortcut(string path) =>
        Path.GetExtension(path) is string extension &&
        (SameId(extension, ".lnk") || SameId(extension, ".url"));

    internal static bool CanPinFile(string path) => IsShortcut(path) || SameId(Path.GetExtension(path), ".exe");

    internal static string? ResolveFilePath(DockApp app, IReadOnlyList<OpenWindow> windows)
    {
        if (!string.IsNullOrWhiteSpace(app.ImagePath) && File.Exists(app.ImagePath))
            return app.ImagePath;
        foreach (var window in windows)
        {
            if (!string.IsNullOrWhiteSpace(window.ImagePath) && File.Exists(window.ImagePath))
                return window.ImagePath;
        }
        if (!string.IsNullOrWhiteSpace(app.LaunchItem) && Path.IsPathFullyQualified(app.LaunchItem) && File.Exists(app.LaunchItem))
            return app.LaunchItem;
        return null;
    }

    internal static bool RunAsAdministrator(string path, out bool cancelled) =>
        DesktopShell.Launch(path, "", "runas", null, out cancelled);

    internal static bool OpenFileLocation(string path) => DesktopShell.Launch("explorer.exe", $"/select,\"{path}\"");

    internal static bool ShowFileProperties(string path, nint ownerWindow)
    {
        nint verb = Marshal.StringToHGlobalUni("properties");
        nint file = Marshal.StringToHGlobalUni(path);
        try
        {
            var info = new ShellExecuteInfo
            {
                Size = Marshal.SizeOf<ShellExecuteInfo>(),
                Mask = 0x0000000C, // SEE_MASK_INVOKEIDLIST
                Window = ownerWindow,
                Verb = verb,
                File = file,
                Show = 5 // SW_SHOW
            };
            return ShellExecuteExW(ref info);
        }
        finally
        {
            Marshal.FreeHGlobal(file);
            Marshal.FreeHGlobal(verb);
        }
    }

    internal DockApp? FromDroppedFile(string path, IEnumerable<DockApp> visibleApps)
    {
        if (!CanPinFile(path) || !File.Exists(path))
            return null;

        string name = Path.GetFileNameWithoutExtension(path);
        if (string.IsNullOrWhiteSpace(name))
            return null;

        string? imagePath = SameId(Path.GetExtension(path), ".lnk") ? ShortcutExecutable(path) :
            IsShortcut(path) ? null : path;
        if (imagePath is not null && SameId(imagePath, Environment.ProcessPath))
            return null;

        // Add app shortcuts with arguments, folder shortcuts and internet shortcuts
        // as separate launchers. Their target alone cannot reproduce the command.
        var existing = imagePath is null ? null : visibleApps.Concat(_catalog)
            .FirstOrDefault(app => SameId(app.ImagePath, imagePath));
        return new DockApp(existing?.Id ?? imagePath ?? "shortcut:" + path, name, path, imagePath);
    }

    private static string? ShortcutExecutable(string path)
    {
        var type = Type.GetTypeFromProgID("WScript.Shell");
        if (type is null)
            return null;

        object? shell = null, shortcut = null;
        try
        {
            shell = Activator.CreateInstance(type);
            if (shell is null)
                return null;
            shortcut = ((dynamic)shell).CreateShortcut(path);
            if (shortcut is null)
                return null;
            string target = Environment.ExpandEnvironmentVariables((string)((dynamic)shortcut).TargetPath);
            string arguments = (string)((dynamic)shortcut).Arguments;
            return arguments.Length == 0 && Path.IsPathFullyQualified(target) && SameId(Path.GetExtension(target), ".exe")
                ? target : null;
        }
        catch (COMException) { return null; }
        finally
        {
            Release(shortcut);
            Release(shell);
        }
    }

    internal DockApp Resolve(OpenWindow window, IReadOnlyList<DockApp> pinned)
    {
        if (window.ImagePath is { Length: > 0 } executable &&
            pinned.FirstOrDefault(app => app.Background && SameId(app.ImagePath, executable)) is { } background)
            return background;
        if (pinned.FirstOrDefault(app => SameId(app.Id, window.AppId)) is { } exactPin)
            return exactPin;

        var registered = window.AppId is { Length: > 0 } id ? Find(id) : null;

        if (window.ImagePath is { Length: > 0 } path)
        {
            var matchingPin = pinned.FirstOrDefault(app => SameId(app.ImagePath, path));
            if (matchingPin is not null && (registered is null || SameId(registered.Id, path)))
                return matchingPin;

            return pinned.FirstOrDefault(app => MatchesLauncher(app, path))
                ?? registered
                ?? Array.Find(_catalog, app => SameId(app.ImagePath, path))
                ?? Array.Find(_catalog, app => MatchesLauncher(app, path))
                ?? new DockApp(window.AppId ?? path, FileDescription(path), path, path);
        }

        string key = window.AppId ?? $"window:{window.ProcessId}";
        return registered ?? new DockApp(key, window.Title, window.AppId is null ? "" : AppsFolder + window.AppId, null);
    }

    internal bool MatchesLauncher(DockApp app, string executable)
    {
        if (app.ImagePath is not { } launchPath ||
            Path.GetDirectoryName(launchPath) is not { Length: > 0 } directory)
            return false;

        bool genshin = SameId(app.Name, "原神") || SameId(app.Name, "Genshin Impact");
        bool weGame = SameId(app.Name, "WeGame");
        bool steam = SameId(app.Name, "Steam") || SameId(Path.GetFileName(launchPath), "steam.exe");
        if (!genshin && !weGame && !steam)
            return false;

        string prefix = Path.TrimEndingDirectorySeparator(directory) + Path.DirectorySeparatorChar;
        if (!executable.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
            return false;

        string launchFile = Path.GetFileName(launchPath);
        string runningFile = Path.GetFileName(executable);
        if (genshin)
            return SameId(launchFile, "launcher.exe") && (SameId(runningFile, "YuanShen.exe") || SameId(runningFile, "GenshinImpact.exe"));
        if (steam)
            return SameId(launchFile, "steam.exe") && SameId(runningFile, "steamwebhelper.exe");

        if (!SameId(launchFile, "WeGame.exe"))
            return false;

        if (!_weGameExecutables.TryGetValue(executable, out bool matches))
        {
            var version = ReadVersion(executable);
            matches = SameId(version?.CompanyName, "Tencent") && SameId(version?.ProductName, "WeGame") &&
                SameId(version?.FileDescription, "WeGame");
            _weGameExecutables[executable] = matches;
        }
        return matches;
    }

    internal IReadOnlyList<DockApp> BackgroundApps()
    {
        using var current = Process.GetCurrentProcess();
        int session = current.SessionId;
        string windows = Path.TrimEndingDirectorySeparator(Environment.GetFolderPath(Environment.SpecialFolder.Windows)) + Path.DirectorySeparatorChar;
        var windowPaths = NativeWindows.Snapshot().Select(window => window.ImagePath).ToHashSet(StringComparer.OrdinalIgnoreCase);
        var found = new Dictionary<string, DockApp>(StringComparer.OrdinalIgnoreCase);
        foreach (var process in Process.GetProcesses())
        {
            using (process)
            {
                try
                {
                    if (process.Id == current.Id || process.SessionId != session || process.MainWindowHandle != 0)
                        continue;
                    string? path = process.MainModule?.FileName;
                    if (string.IsNullOrEmpty(path) || path.StartsWith(windows, StringComparison.OrdinalIgnoreCase) ||
                        windowPaths.Contains(path) || found.ContainsKey(path) || !File.Exists(path))
                        continue;
                    var app = _catalog.FirstOrDefault(item => SameId(item.ImagePath, path));
                    found.Add(path, TrayIcons.UseProductName(app is null
                        ? new DockApp(path, FileDescription(path), path, path, true)
                        : app with { Background = true }));
                }
                catch (Exception error) when (error is Win32Exception or InvalidOperationException or NotSupportedException)
                {
                    // Background processes may exit or be inaccessible while enumerating them.
                }
            }
        }
        return found.Values.OrderBy(app => app.Name, StringComparer.CurrentCultureIgnoreCase).ToArray();
    }

    internal bool Launch(DockApp app)
    {
        return DesktopShell.Launch(app.LaunchItem) ||
            (app.ImagePath is { } path && !SameId(path, app.LaunchItem) && DesktopShell.Launch(path));
    }

    internal ImageSource? Icon(DockApp app)
    {
        if (_icons.TryGetValue(app.Id, out var cached))
        {
            if (cached != _recentIcons.First)
            {
                _recentIcons.Remove(cached);
                _recentIcons.AddFirst(cached);
            }
            return cached.Value.Image;
        }

        var icon = LoadIcon(app.LaunchItem) ?? (app.ImagePath is { } path ? LoadIcon(path) : null);
        _icons.Add(app.Id, _recentIcons.AddFirst((app.Id, icon)));
        if (_icons.Count > IconCacheCapacity)
        {
            _icons.Remove(_recentIcons.Last!.Value.Id);
            _recentIcons.RemoveLast();
        }
        return icon;
    }

    internal static bool SameId(string? first, string? second) =>
        string.Equals(first, second, StringComparison.OrdinalIgnoreCase);

    internal static bool IsNetEaseCloudMusic(string? path) =>
        path is not null && SameId(Path.GetFileName(path), "cloudmusic.exe") &&
        SameId(ReadVersion(path)?.ProductName, "NetEase Cloud Music");

    private static string FileDescription(string path)
    {
        string? description = ReadVersion(path)?.FileDescription;
        return string.IsNullOrWhiteSpace(description) ? Path.GetFileNameWithoutExtension(path) : description;
    }

    private static FileVersionInfo? ReadVersion(string path)
    {
        try
        {
            return FileVersionInfo.GetVersionInfo(path);
        }
        catch (Win32Exception) { }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
        return null;
    }

    private static DockApp[] ReadCatalog()
    {
        var catalog = new Dictionary<string, DockApp>(StringComparer.OrdinalIgnoreCase);
        var shellType = Type.GetTypeFromProgID("Shell.Application");
        if (shellType is null)
            return [];

        dynamic? shell = Activator.CreateInstance(shellType);
        if (shell is null)
            return [];

        dynamic? folder = null;
        dynamic? items = null;
        try
        {
            folder = shell.NameSpace("shell:AppsFolder");
            if (folder is null)
                return [];

            items = folder.Items();
            int count = items.Count;
            for (int i = 0; i < count; i++)
            {
                dynamic? item = items.Item(i);
                if (item is null)
                    continue;

                try
                {
                    string? id = item.ExtendedProperty("System.AppUserModel.ID") as string;
                    id ??= item.Path as string;
                    string? title = item.Name as string;
                    if (string.IsNullOrWhiteSpace(id) || string.IsNullOrWhiteSpace(title))
                        continue;

                    string? path = item.ExtendedProperty("System.Link.TargetParsingPath") as string;
                    if (id == "Microsoft.Windows.Explorer")
                        path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe");
                    if (string.IsNullOrEmpty(path) || !Path.IsPathFullyQualified(path))
                        path = null;

                    catalog.TryAdd(id, new DockApp(id, title, AppsFolder + id, path));
                }
                catch (COMException) { }
                finally
                {
                    Release(item);
                }
            }
        }
        catch (COMException) { }
        finally
        {
            Release(items);
            Release(folder);
            Release(shell);
        }

        return catalog.Values.OrderBy(app => app.Name, StringComparer.CurrentCultureIgnoreCase).ToArray();
    }

    private static ImageSource? LoadIcon(string path)
    {
        if (path.Length == 0)
            return null;

        Guid iid = typeof(IShellItemImageFactory).GUID;
        if (SHCreateItemFromParsingName(path, 0, ref iid, out IShellItemImageFactory? factory) >= 0 && factory is not null)
        {
            try
            {
                if (factory.GetImage(new BitmapSize(96, 96), 0x5, out nint bitmap) >= 0 && bitmap != 0)
                {
                    try
                    {
                        var source = Imaging.CreateBitmapSourceFromHBitmap(bitmap, 0, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
                        return FitIcon(source);
                    }
                    finally
                    {
                        DeleteObject(bitmap);
                    }
                }
            }
            finally
            {
                Release(factory);
            }
        }

        return null;
    }

    internal static ImageSource? LoadWindowIcon(nint window)
    {
        nint icon = NativeWindows.WindowIcon(window);
        if (icon == 0)
            return null;

        return FitIcon(Imaging.CreateBitmapSourceFromHIcon(icon, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions()));
    }

    internal static ImageSource? LoadShortcutIcon(string path, int index)
    {
        path = Environment.ExpandEnvironmentVariables(path);
        if (!Path.IsPathFullyQualified(path) || path.StartsWith(@"\\", StringComparison.Ordinal) ||
            ExtractIconExW(path, index, 0, out nint icon, 1) == 0 || icon == 0)
            return null;

        try { return FitIcon(Imaging.CreateBitmapSourceFromHIcon(icon, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions())); }
        finally { DestroyIcon(icon); }
    }

    private static ImageSource FitIcon(BitmapSource source)
    {
        var artwork = CropIconPadding(source, out double coverage);
        if (coverage == 0)
        {
            source.Freeze();
            return source;
        }

        // Nearly solid squares read larger than circular or outlined artwork.
        double scale = 1 - 0.08 * Math.Clamp((coverage - 0.80) / 0.20, 0, 1);
        double unit = scale / Math.Max(artwork.PixelWidth, artwork.PixelHeight);
        double drawnWidth = artwork.PixelWidth * unit;
        double drawnHeight = artwork.PixelHeight * unit;

        var frame = new Rect((1 - drawnWidth) / 2, (1 - drawnHeight) / 2, drawnWidth, drawnHeight);
        var image = new ImageDrawing(artwork, frame);
        var drawing = new DrawingGroup();
        drawing.Children.Add(new GeometryDrawing(Brushes.Transparent, null, new RectangleGeometry(new Rect(0, 0, 1, 1))));
        if (coverage >= 0.85 && Math.Min(drawnWidth, drawnHeight) >= scale * 0.94)
        {
            double radius = scale * 0.16;
            var rounded = new DrawingGroup { ClipGeometry = new RectangleGeometry(frame, radius, radius) };
            rounded.Children.Add(image);
            drawing.Children.Add(rounded);
        }
        else
            drawing.Children.Add(image);
        var icon = new DrawingImage(drawing);
        icon.Freeze();
        return icon;
    }

    internal static BitmapSource CropIconPadding(BitmapSource source, out double coverage)
    {
        var readable = source.Format == PixelFormats.Bgra32 || source.Format == PixelFormats.Pbgra32
            ? source : new FormatConvertedBitmap(source, PixelFormats.Bgra32, null, 0);
        int width = source.PixelWidth;
        int height = source.PixelHeight;
        int stride = width * 4;
        var pixels = new byte[stride * height];
        readable.CopyPixels(pixels, stride, 0);

        const byte visibleAlpha = 48;
        int left = width, top = height, right = -1, bottom = -1;
        int visiblePixels = 0;
        for (int y = 0; y < height; y++)
        {
            int row = y * stride;
            for (int x = 0; x < width; x++)
            {
                if (pixels[row + x * 4 + 3] < visibleAlpha)
                    continue;
                left = Math.Min(left, x);
                top = Math.Min(top, y);
                right = Math.Max(right, x);
                bottom = Math.Max(bottom, y);
                visiblePixels++;
            }
        }

        if (visiblePixels == 0)
        {
            coverage = 0;
            return source;
        }

        int visibleSize = Math.Max(right - left, bottom - top) + 1;
        coverage = visiblePixels / ((double)visibleSize * visibleSize);

        // Keep one pixel around the measured bounds for antialiased edges.
        int x0 = Math.Max(0, left - 1);
        int y0 = Math.Max(0, top - 1);
        int cropWidth = Math.Min(width, right + 2) - x0;
        int cropHeight = Math.Min(height, bottom + 2) - y0;
        return cropWidth == width && cropHeight == height ? source :
            new CroppedBitmap(source, new Int32Rect(x0, y0, cropWidth, cropHeight));
    }

    private static void Release(object? value)
    {
        if (value is not null && Marshal.IsComObject(value))
            Marshal.ReleaseComObject(value);
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern uint ExtractIconExW(string path, int index, nint largeIcons, out nint smallIcon, uint count);

    [DllImport("user32.dll")]
    private static extern bool DestroyIcon(nint icon);

    [ComImport, Guid("BCC18B79-BA16-442F-80C4-8A59C30C463B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItemImageFactory
    {
        [PreserveSig] int GetImage(BitmapSize size, uint flags, out nint bitmap);
    }

    [StructLayout(LayoutKind.Sequential)]
    private readonly struct BitmapSize(int width, int height)
    {
        public readonly int Width = width;
        public readonly int Height = height;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ShellExecuteInfo
    {
        public int Size;
        public uint Mask;
        public nint Window, Verb, File, Parameters, Directory;
        public int Show;
        public nint Instance, IdList, Class, ClassKey;
        public uint HotKey;
        public nint IconOrMonitor, Process;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int SHCreateItemFromParsingName(string path, nint bindingContext, ref Guid iid, out IShellItemImageFactory? factory);

    [DllImport("shell32.dll", ExactSpelling = true)]
    private static extern bool ShellExecuteExW(ref ShellExecuteInfo execute);

    [DllImport("gdi32.dll")]
    private static extern bool DeleteObject(nint bitmap);
}
