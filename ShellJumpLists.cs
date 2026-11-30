using System.Runtime.InteropServices;
using System.Text;

namespace Pudding;

internal sealed record ShellJumpEntry(string Title, string Target, string Arguments = "", string? WorkingDirectory = null,
    string? ActivationAppId = null, string? IconPath = null, int IconIndex = 0);
internal sealed record ShellJumpGroup(string Title, IReadOnlyList<ShellJumpEntry> Entries);

internal static class ShellJumpLists
{
    private static readonly Guid DestinationList = new("77f10cf0-3db5-4966-b520-b7c54fd35ed6");
    private static readonly Guid ApplicationDocumentLists = new("86bec222-30f2-47e0-9f25-60d11cd75c28");
    private static readonly Guid ObjectCollection = new("5632b1a4-e38a-400a-928a-d4cd63230295");
    private static readonly Guid Unknown = new("00000000-0000-0000-c000-000000000046");
    private static readonly Guid ShellUiObject = new("3981e225-f559-11d3-8e3a-00c04f6837d5");
    private static readonly Guid AppModel = new("9f4c2855-9f79-4b39-a8d0-e1d42de1d5f3");
    private static readonly PropertyKey AppIdKey = new(AppModel, 5);
    private static readonly PropertyKey ActivationKey = new(AppModel, 20);
    private static readonly PropertyKey TitleKey = new(new Guid("f29f85e0-4ff9-1068-ab91-08002b27b3d9"), 2);

    internal static IReadOnlyList<ShellJumpGroup> Read(DockApp app, IReadOnlyList<OpenWindow> windows)
    {
        // A browser window can have a profile-specific ID while its pin has the default ID.
        foreach (string id in windows.Select(window => window.AppId).Append(app.Id).OfType<string>()
            .Where(id => !string.IsNullOrWhiteSpace(id) && !id.Contains(':')).Distinct(StringComparer.OrdinalIgnoreCase))
        {
            var groups = ReadForApp(id);
            if (groups.Count > 0)
                return groups;
        }
        return [];
    }

    private static IReadOnlyList<ShellJumpGroup> ReadForApp(string appId)
    {
        List<ShellJumpGroup> destinations = [];
        List<ShellJumpEntry> tasks = [];
        object? instance = null;
        try
        {
            instance = Activator.CreateInstance(Type.GetTypeFromCLSID(DestinationList, throwOnError: true)!);
            if (instance is IDestinations list && list.SetAppId(appId) >= 0 && list.GetCategoryCount(out uint count) >= 0)
            {
                for (uint i = 0; i < Math.Min(count, 24u); i++)
                {
                    if (list.GetCategory(i, 1, out var category) < 0 || category.Kind is not (0 or 2))
                        continue;
                    bool taskCategory = category.Kind == 2;
                    string? title = !taskCategory ? ResolveName(ReadOwnedName(category.Name)) : null;
                    int result = list.GetDestinations(i, in ObjectCollection, out var raw);
                    try
                    {
                        if (result < 0 || raw is not IObjectArray items)
                            continue;
                        var entries = ReadEntries(items, appId, taskCategory);
                        if (taskCategory)
                            tasks.AddRange(entries);
                        else if (entries.Count > 0 && !string.IsNullOrWhiteSpace(title))
                            destinations.Add(new ShellJumpGroup(title, entries));
                    }
                    finally { Release(raw); }
                }
            }
        }
        catch (COMException) { }
        finally { Release(instance); }

        if (!destinations.Any(group => group.Title is "最近" or "常用") && ReadAutomatic(appId) is { } automatic)
            destinations.Insert(0, automatic);
        if (tasks.Count > 0)
            destinations.Add(new ShellJumpGroup("任务", tasks));
        return destinations;
    }

    private static ShellJumpGroup? ReadAutomatic(string appId)
    {
        object? instance = null;
        try
        {
            instance = Activator.CreateInstance(Type.GetTypeFromCLSID(ApplicationDocumentLists, throwOnError: true)!);
            if (instance is not IApplicationDocumentLists lists || lists.SetAppId(appId) < 0)
                return null;

            Guid arrayId = typeof(IObjectArray).GUID;
            foreach (var (kind, title) in new[] { (0, "最近"), (1, "常用") })
            {
                int result = lists.GetList(kind, 12, in arrayId, out var raw);
                try
                {
                    if (result < 0 || raw is not IObjectArray items)
                        continue;
                    var entries = ReadEntries(items, appId, taskCategory: false);
                    if (entries.Count > 0)
                        return new ShellJumpGroup(title, entries);
                }
                finally { Release(raw); }
            }
        }
        catch (COMException) { }
        finally { Release(instance); }
        return null;
    }

    private static List<ShellJumpEntry> ReadEntries(IObjectArray items, string appId, bool taskCategory)
    {
        List<ShellJumpEntry> entries = [];
        if (items.GetCount(out uint count) < 0)
            return entries;
        for (uint i = 0; i < Math.Min(count, 32u); i++)
        {
            int result = items.GetAt(i, in Unknown, out var item);
            try
            {
                if (result >= 0 && ReadEntry(item, appId, taskCategory) is { } entry)
                    entries.Add(entry);
            }
            finally { Release(item); }
        }
        return entries;
    }

    private static ShellJumpEntry? ReadEntry(object? item, string appId, bool taskCategory)
    {
        const uint parsingName = 0x80028000; // SIGDN_DESKTOPABSOLUTEPARSING
        if (item is IShellItem shellItem)
        {
            int hr = shellItem.GetDisplayName(0, out nint text);
            string? label = ReadOwnedName(text);
            if (hr < 0 || string.IsNullOrWhiteSpace(label))
                return null;
            hr = shellItem.GetDisplayName(parsingName, out nint targetName);
            string? target = ReadOwnedName(targetName);
            return hr >= 0 && !string.IsNullOrWhiteSpace(target) ? new ShellJumpEntry(label, target) : null;
        }
        if (item is not IShellLink link || LinkTitle(link, item as IPropertyStore) is not { Length: > 0 } title)
            return null;

        if (taskCategory)
            title = RemoveMnemonics(title);
        var buffer = new StringBuilder(32768);
        string? iconPath = link.GetIconLocation(buffer, buffer.Capacity, out int iconIndex) >= 0 && buffer.Length > 0
            ? buffer.ToString() : null;
        if (item is IPropertyStore store && ReadString(store, ActivationKey) is { Length: > 0 } context)
            return new ShellJumpEntry(title, "", context, ActivationAppId: ReadString(store, AppIdKey) ?? appId,
                IconPath: iconPath, IconIndex: iconIndex);

        buffer.Clear();
        string? path = link.GetPath(buffer, buffer.Capacity, 0, 0) >= 0 && buffer.Length > 0
            ? buffer.ToString() : LinkTargetName(link, parsingName);
        if (string.IsNullOrWhiteSpace(path))
            return null;
        buffer.Clear();
        string arguments = link.GetArguments(buffer, buffer.Capacity) >= 0 ? buffer.ToString() : "";
        buffer.Clear();
        string? workingDirectory = link.GetWorkingDirectory(buffer, buffer.Capacity) >= 0 && buffer.Length > 0
            ? buffer.ToString() : null;
        return new ShellJumpEntry(title, path, arguments, workingDirectory, IconPath: iconPath, IconIndex: iconIndex);
    }

    private static string? LinkTitle(IShellLink link, IPropertyStore? store)
    {
        if (store is not null && ResolveName(ReadString(store, TitleKey)) is { Length: > 0 } title)
            return title;

        var description = new StringBuilder(1024);
        if (link.GetDescription(description, description.Capacity) >= 0 && description.Length > 0)
            return ResolveName(description.ToString());

        return LinkTargetName(link, 0);
    }

    private static string? LinkTargetName(IShellLink link, uint kind)
    {
        if (link.GetIdList(out nint target) < 0 || target == 0)
            return null;
        try
        {
            int hr = SHGetNameFromIDList(target, kind, out nint name);
            string? value = ReadOwnedName(name);
            return hr >= 0 ? value : null;
        }
        finally { Marshal.FreeCoTaskMem(target); }
    }

    private static string? ReadOwnedName(nint pointer)
    {
        if (pointer == 0)
            return null;
        try { return Marshal.PtrToStringUni(pointer); }
        finally { Marshal.FreeCoTaskMem(pointer); }
    }

    private static string RemoveMnemonics(string text)
    {
        var result = new StringBuilder(text.Length);
        for (int i = 0; i < text.Length; i++)
        {
            if (text[i] == '&' && i + 1 < text.Length && !char.IsWhiteSpace(text[i + 1]))
                i++;
            result.Append(text[i]);
        }
        return result.ToString();
    }

    internal static bool Invoke(ShellJumpEntry entry, nint owner)
    {
        if (entry.ActivationAppId is not { } appId)
            return DesktopShell.Launch(entry.Target, entry.Arguments, workingDirectory: entry.WorkingDirectory);

        try
        {
            var menu = BindAppMenu(appId);
            if (menu is null)
                return false;
            nint popup = CreatePopupMenu();
            try
            {
                if (popup == 0)
                    return false;
                int defaultId = DefaultCommand(menu, popup);
                if (defaultId < 0)
                    return false;

                const uint unicode = 0x00004000;
                var command = new InvokeCommandInfo
                {
                    Size = Marshal.SizeOf<InvokeCommandInfo>(), Mask = unicode, Window = owner,
                    Verb = defaultId, UnicodeVerb = defaultId, Show = 1,
                    Parameters = entry.Arguments, UnicodeParameters = entry.Arguments
                };
                return menu.InvokeCommand(in command) >= 0;
            }
            finally
            {
                if (popup != 0)
                    DestroyMenu(popup);
                Release(menu);
            }
        }
        catch (COMException) { return false; }
    }

    private static IContextMenu? BindAppMenu(string appId)
    {
        Guid itemId = typeof(IShellItem).GUID;
        if (SHCreateItemFromParsingName($@"shell:AppsFolder\{appId}", 0, in itemId, out var item) < 0 || item is null)
            return null;
        try
        {
            Guid menuId = typeof(IContextMenu).GUID;
            return item.BindToHandler(0, in ShellUiObject, in menuId, out var menu) >= 0 ? menu : null;
        }
        finally { Release(item); }
    }

    private static int DefaultCommand(IContextMenu menu, nint popup)
    {
        const uint defaultOnly = 1;
        return menu.QueryContextMenu(popup, 0, 1, 1000, defaultOnly) >= 0
            ? GetMenuDefaultItem(popup, false, 0) - 1 : -1;
    }

    private static string? ReadString(IPropertyStore store, PropertyKey key)
    {
        if (store.GetValue(in key, out var value) < 0)
            return null;
        try
        {
            return value.Pointer == 0 ? null : value.Type switch
            {
                31 => Marshal.PtrToStringUni(value.Pointer),
                8 => Marshal.PtrToStringBSTR(value.Pointer),
                _ => null
            };
        }
        finally { PropVariantClear(ref value); }
    }

    private static string? ResolveName(string? label)
    {
        if (label is null || !label.StartsWith('@'))
            return label;
        var resolved = new StringBuilder(1024);
        return SHLoadIndirectString(label, resolved, (uint)resolved.Capacity, 0) >= 0 ? resolved.ToString() : null;
    }

    private static void Release(object? value)
    {
        if (value is not null && Marshal.IsComObject(value))
            Marshal.ReleaseComObject(value);
    }

    // Undocumented destination-list interface used by the Windows 10/11 shell.
    [ComImport, Guid("507101cd-f6ad-46c8-8e20-eeb9e6bac47f"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IDestinations
    {
        [PreserveSig] int Reserved0();
        [PreserveSig] int SetAppId([MarshalAs(UnmanagedType.LPWStr)] string appId);
        [PreserveSig] int Reserved2();
        [PreserveSig] int GetCategoryCount(out uint count);
        [PreserveSig] int GetCategory(uint index, int flags, out Category category);
        [PreserveSig] int Reserved5();
        [PreserveSig] int GetDestinations(uint index, in Guid iid, [MarshalAs(UnmanagedType.Interface)] out object? items);
    }

    [ComImport, Guid("92ca9dcd-5622-4bba-a805-5e9f541bd8c9"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IObjectArray
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int GetAt(uint index, in Guid iid, [MarshalAs(UnmanagedType.Interface)] out object? item);
    }

    [ComImport, Guid("3c594f9f-9f30-47a1-979a-c9e83d3d0a06"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IApplicationDocumentLists
    {
        [PreserveSig] int SetAppId([MarshalAs(UnmanagedType.LPWStr)] string appId);
        [PreserveSig] int GetList(int kind, uint count, in Guid iid, [MarshalAs(UnmanagedType.Interface)] out object? items);
    }

    [ComImport, Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        [PreserveSig] int Reserved0();
        [PreserveSig] int Reserved1();
        [PreserveSig] int GetValue(in PropertyKey key, out PropertyValue value);
    }

    [ComImport, Guid("000214f9-0000-0000-c000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellLink
    {
        [PreserveSig] int GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int length, nint findData, uint flags);
        [PreserveSig] int GetIdList(out nint idList);
        [PreserveSig] int Reserved2();
        [PreserveSig] int GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder description, int length);
        [PreserveSig] int Reserved4();
        [PreserveSig] int GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int length);
        [PreserveSig] int Reserved6();
        [PreserveSig] int GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder arguments, int length);
        [PreserveSig] int Reserved8();
        [PreserveSig] int Reserved9();
        [PreserveSig] int Reserved10();
        [PreserveSig] int Reserved11();
        [PreserveSig] int Reserved12();
        [PreserveSig] int GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int length, out int iconIndex);
    }

    [ComImport, Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItem
    {
        [PreserveSig] int BindToHandler(nint context, in Guid handler, in Guid iid, out IContextMenu? menu);
        [PreserveSig] int ReservedGetParent();
        [PreserveSig] int GetDisplayName(uint kind, out nint name);
    }

    [ComImport, Guid("000214e4-0000-0000-c000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IContextMenu
    {
        [PreserveSig] int QueryContextMenu(nint menu, uint index, uint firstId, uint lastId, uint flags);
        [PreserveSig] int InvokeCommand(in InvokeCommandInfo command);
    }

    [StructLayout(LayoutKind.Sequential, Size = 64)]
    private struct Category { public int Kind; public nint Name; }

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct PropertyKey(Guid Format, int Id);

    [StructLayout(LayoutKind.Explicit, Size = 24)]
    private struct PropertyValue
    {
        [FieldOffset(0)] public ushort Type;
        [FieldOffset(8)] public nint Pointer;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct InvokeCommandInfo
    {
        public int Size;
        public uint Mask;
        public nint Window, Verb;
        [MarshalAs(UnmanagedType.LPStr)] public string Parameters;
        public nint Directory;
        public int Show;
        public uint HotKey;
        public nint Icon, Title, UnicodeVerb;
        [MarshalAs(UnmanagedType.LPWStr)] public string UnicodeParameters;
        public nint UnicodeDirectory, UnicodeTitle;
        public int X, Y;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int SHCreateItemFromParsingName(string name, nint context, in Guid iid, out IShellItem? item);

    [DllImport("shell32.dll", ExactSpelling = true)]
    private static extern int SHGetNameFromIDList(nint idList, uint displayType, out nint name);

    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int SHLoadIndirectString(string source, StringBuilder output, uint count, nint reserved);

    [DllImport("ole32.dll", ExactSpelling = true)]
    private static extern int PropVariantClear(ref PropertyValue value);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern nint CreatePopupMenu();

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern int GetMenuDefaultItem(nint menu, bool byPosition, uint flags);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern bool DestroyMenu(nint menu);
}
