using Microsoft.Win32;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;

namespace Pudding;

internal sealed record InputProfile(string Name, string Language, bool Active, InputProfiles.NativeProfile Native);

internal static class InputProfiles
{
    private const uint Enabled = 2;
    private const uint TextService = 1;
    private const uint KeyboardLayout = 2;
    private const uint CurrentDesktop = 0x20000000;
    private const uint ImeControl = 0x0283;
    private const int GetConversion = 1;
    private const int GetOpenStatus = 5;
    private const int NativeConversion = 1;
    private static readonly Guid KeyboardCategory = new("34745C63-B2F0-4784-8B67-5E12C8701A31");
    private static readonly Guid WeType = new("86598FB9-66A2-463E-B9C2-AEB906D477AD");
    private static readonly Guid MicrosoftPinyin = new("81D4E9C9-1D3B-41BC-9E6C-4B40BF79E35E");

    internal static string? ModeBadge(nint foreground)
    {
        nint focused = FocusedWindow(foreground);
        var language = InputLanguage(foreground, focused);
        return (language & 0x3ff) switch
        {
            0x04 when TryReadMode(foreground, focused, out var mode) => mode.Chinese ? "中" : "英",
            0x09 => "英",
            0x11 => "日",
            0x12 => "한",
            _ => null
        };
    }

    internal static async Task<string?> ToggleModeAsync(nint foreground, bool allowTrayFallback = true)
    {
        nint focused = FocusedWindow(foreground);
        ushort language = InputLanguage(foreground, focused);
        if (!StillFocused(foreground, focused) || (language & 0x3ff) != 0x04)
            return null;

        bool hasOriginal = TryReadMode(foreground, focused, out var original);
        bool sent = await Task.Run(() =>
        {
            // The IME's own shortcut keeps the editor focused throughout the switch.
            if (UsesShiftShortcut())
                return StillFocused(foreground, focused) && NativeWindows.SendImeShift(foreground);
            if (!StillFocused(foreground, focused))
                return false;
            uint hotkey = language is 0x0404 or 0x0c04 or 0x1404 ? 0x70u : 0x10u;
            if (ImmSimulateHotKey(focused, hotkey))
                return true;
            if (!allowTrayFallback)
                return false;
            var modeButton = TrayIcons.FindInputModeButton();
            return modeButton is not null && StillFocused(foreground, focused) && TrayIcons.Invoke(modeButton);
        });

        if (!sent || !hasOriginal)
            return null;
        for (int attempt = 0; attempt < 8; attempt++)
        {
            await Task.Delay(40);
            if (!StillFocused(foreground, focused))
                break;
            if (TryReadMode(foreground, focused, out var current) && current.Chinese != original.Chinese)
                return current.Chinese ? "中" : "英";
        }
        return null;
    }

    private static bool StillFocused(nint foreground, nint focused) => foreground != 0 && focused != 0 &&
        NativeWindows.GetForegroundWindow() == foreground && FocusedWindow(foreground) == focused;

    private static bool UsesShiftShortcut()
    {
        try
        {
            Guid service = ReadActive()?.Native.Class ?? Guid.Empty;
            return service == WeType || service == MicrosoftPinyin;
        }
        catch (Exception error) when (error is COMException or InvalidOperationException or UnauthorizedAccessException) { return false; }
    }

    private static ushort InputLanguage(nint foreground, nint focused)
    {
        ushort language = WindowLanguage(focused);
        return language == 0 && foreground != focused ? WindowLanguage(foreground) : language;
    }

    private static ushort WindowLanguage(nint window)
    {
        uint thread = window == 0 ? 0 : GetWindowThreadProcessId(window, out _);
        return thread == 0 ? (ushort)0 : unchecked((ushort)GetKeyboardLayout(thread).ToInt64());
    }

    private static nint FocusedWindow(nint foreground)
    {
        if (foreground == 0)
            return 0;
        uint thread = GetWindowThreadProcessId(foreground, out _);
        var info = new GuiThreadInfo { Size = Marshal.SizeOf<GuiThreadInfo>() };
        if (thread != 0 && GetGUIThreadInfo(thread, ref info) && info.Focus != 0 && GetAncestor(info.Focus, 2) == foreground)
            return info.Focus;
        return foreground;
    }

    private static nint ImeWindow(nint focused) => focused == 0 ? 0 : ImmGetDefaultIMEWnd(focused);

    private static bool TryReadMode(nint foreground, nint focused, out ImeMode mode)
    {
        nint ime = ImeWindow(focused);
        if (TryReadMode(ime, out mode))
            return true;

        nint fallback = focused == foreground ? 0 : ImeWindow(foreground);
        return fallback != ime && TryReadMode(fallback, out mode);
    }

    private static bool TryReadMode(nint ime, out ImeMode mode)
    {
        mode = default;
        if (!ReadIme(ime, GetOpenStatus, out var open))
            return false;
        if (open == 0)
            return true;
        if (!ReadIme(ime, GetConversion, out var conversion))
            return false;

        mode = new ImeMode(true, (int)conversion);
        return true;
    }

    private static bool ReadIme(nint ime, int command, out nint result)
    {
        result = 0;
        return ime != 0 && SendMessageTimeoutW(ime, ImeControl, command, 0, 0x23, 32, out result) != 0;
    }

    private readonly record struct ImeMode(bool Open, int Conversion)
    {
        internal bool Chinese => Open && (Conversion & NativeConversion) != 0;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct GuiThreadInfo
    {
        internal int Size;
        internal uint Flags;
        internal nint Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        internal int CaretLeft, CaretTop, CaretRight, CaretBottom;
    }

    internal static IReadOnlyList<InputProfile> Read()
    {
        CreateProfiles(out var profiles);
        try
        {
            var manager = (IProfileManager)profiles;
            bool hasActive = manager.GetActiveProfile(in KeyboardCategory, out var active) == 0;
            manager.EnumProfiles(0, out var enumerator);
            try
            {
                var result = new List<InputProfile>();
                while (enumerator.Next(1, out var item, out _) == 0)
                {
                    if ((item.Flags & Enabled) == 0 || (item.Type == TextService && item.Category != KeyboardCategory) ||
                        item.Type is not (TextService or KeyboardLayout))
                        continue;
                    string language = LanguageName(item.Language);
                    string name = item.Type == TextService
                        ? Description(profiles, item) ?? language
                        : LayoutName(item.Layout) ?? language;
                    bool selected = hasActive && SameProfile(item, active);
                    result.Add(new InputProfile(name, language, selected, item));
                }
                return result;
            }
            finally { Marshal.ReleaseComObject(enumerator); }
        }
        finally { Marshal.ReleaseComObject(profiles); }
    }

    internal static InputProfile? ReadActive()
    {
        CreateProfiles(out var profiles);
        try
        {
            if (((IProfileManager)profiles).GetActiveProfile(in KeyboardCategory, out var active) != 0)
                return null;
            string language = LanguageName(active.Language);
            var name = active.Type == TextService ? Description(profiles, active) : LayoutName(active.Layout);
            return new InputProfile(name ?? language, language, true, active);
        }
        finally { Marshal.ReleaseComObject(profiles); }
    }

    internal static bool OpenSettings(InputProfile? profile, nint owner)
    {
        if (profile?.Native is { Type: TextService } service && TryConfigure(service, owner))
            return true;

        return DesktopShell.Launch("ms-settings:regionlanguage");
    }

    private static bool TryConfigure(NativeProfile service, nint owner)
    {
        Guid iid = typeof(IConfigure).GUID;
        if (CoCreateInstance(in service.Class, 0, 1, in iid, out IConfigure? configure) < 0 || configure is null)
            return false;

        try { return configure.Show(owner, service.Language, in service.Profile) == 0; }
        finally { Marshal.ReleaseComObject(configure); }
    }

    internal static async Task<bool> ActivateAsync(InputProfile profile, nint foreground)
    {
        nint focused = FocusedWindow(foreground);
        if (!StillFocused(foreground, focused))
            return false;

        try
        {
            if (!Activate(profile))
                return false;

            for (int attempt = 0; attempt < 8 && StillFocused(foreground, focused); attempt++)
            {
                if (ReadActive() is { } active && SameProfile(profile.Native, active.Native))
                    return true;
                await Task.Delay(40);
            }
        }
        catch (Exception error) when (error is COMException or InvalidOperationException or UnauthorizedAccessException) { }
        return false;
    }

    private static bool SameProfile(NativeProfile a, NativeProfile b) =>
        a.Type == b.Type && a.Language == b.Language && a.Class == b.Class && a.Profile == b.Profile &&
        (a.Type != KeyboardLayout || a.Layout == b.Layout);

    private static bool Activate(InputProfile profile)
    {
        CreateProfiles(out var profiles);
        try
        {
            var item = profile.Native;
            var manager = (IProfileManager)profiles;
            int result = Activate(manager, item);
            if (result >= 0)
                return result == 0;

            if (profiles.GetCurrentLanguage(out ushort original) != 0 || original == item.Language ||
                profiles.ChangeCurrentLanguage(item.Language) != 0)
                return false;
            if (Activate(manager, item) == 0)
                return true;

            profiles.ChangeCurrentLanguage(original);
            return false;
        }
        finally { Marshal.ReleaseComObject(profiles); }
    }

    private static int Activate(IProfileManager manager, NativeProfile item) => manager.ActivateProfile(
        item.Type, item.Language, in item.Class, in item.Profile, item.Type == KeyboardLayout ? item.Layout : 0, CurrentDesktop);

    private static string? Description(IProfiles profiles, NativeProfile item) =>
        profiles.GetLanguageProfileDescription(in item.Class, item.Language, in item.Profile, out string name) == 0 ? name : null;

    private static string LanguageName(ushort language)
    {
        try { return CultureInfo.GetCultureInfo(language).NativeName; }
        catch (CultureNotFoundException) { return $"{language:X4}"; }
    }

    private static string? LayoutName(nint layout)
    {
        uint identifier = unchecked((uint)layout) >> 16;
        using var layouts = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Keyboard Layouts");
        if ((identifier & 0xf000) != 0xf000)
        {
            using var key = layouts?.OpenSubKey(identifier.ToString("X8"));
            return key?.GetValue("Layout Text") as string;
        }

        foreach (string keyName in layouts?.GetSubKeyNames() ?? [])
        {
            using var key = layouts!.OpenSubKey(keyName);
            if (key?.GetValue("Layout Id") is string id && uint.TryParse(id, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out uint value) &&
                value == (identifier & 0xfff))
                return key.GetValue("Layout Text") as string;
        }
        return null;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct NativeProfile
    {
        internal uint Type;
        internal ushort Language;
        internal Guid Class, Profile, Category;
        internal nint Substitute;
        internal uint Capabilities;
        internal nint Layout;
        internal uint Flags;
    }

    [ComImport, Guid("1F02B6C5-7842-4EE6-8A0B-9A24183A95CA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IProfiles
    {
        void Register();
        void Unregister();
        void AddLanguageProfile();
        void RemoveLanguageProfile();
        void EnumInputProcessorInfo();
        void GetDefaultLanguageProfile();
        void SetDefaultLanguageProfile();
        void ActivateLanguageProfile();
        void GetActiveLanguageProfile();
        [PreserveSig] int GetLanguageProfileDescription(in Guid clsid, ushort language, in Guid profile,
            [MarshalAs(UnmanagedType.BStr)] out string description);
        [PreserveSig] int GetCurrentLanguage(out ushort language);
        [PreserveSig] int ChangeCurrentLanguage(ushort language);
    }

    [ComImport, Guid("71C6E74C-0F28-11D8-A82A-00065B84435C"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IProfileManager
    {
        [PreserveSig] int ActivateProfile(uint type, ushort language, in Guid clsid, in Guid profile, nint layout, uint flags);
        void DeactivateProfile();
        void GetProfile();
        void EnumProfiles(ushort language, out IProfileEnumerator enumerator);
        void ReleaseInputProcessor();
        void RegisterProfile();
        void UnregisterProfile();
        [PreserveSig] int GetActiveProfile(in Guid category, out NativeProfile profile);
    }

    [ComImport, Guid("71C6E74D-0F28-11D8-A82A-00065B84435C"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IProfileEnumerator
    {
        void Clone();
        [PreserveSig] int Next(uint count, out NativeProfile profile, out uint fetched);
    }

    [ComImport, Guid("88F567C6-1757-49F8-A1B2-89234C1EEFF9"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IConfigure
    {
        void GetDisplayName();
        [PreserveSig] int Show(nint owner, ushort language, in Guid profile);
    }

    [DllImport("msctf.dll", EntryPoint = "TF_CreateInputProcessorProfiles", PreserveSig = false)]
    private static extern void CreateProfiles(out IProfiles profiles);

    [DllImport("ole32.dll")]
    private static extern int CoCreateInstance(in Guid clsid, nint outer, uint context, in Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out IConfigure? instance);
    [DllImport("imm32.dll")] private static extern nint ImmGetDefaultIMEWnd(nint window);
    [DllImport("imm32.dll")] private static extern bool ImmSimulateHotKey(nint window, uint hotkey);
    [DllImport("user32.dll")] private static extern nint GetAncestor(nint window, uint flags);
    [DllImport("user32.dll")] private static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll")] private static extern nint SendMessageTimeoutW(nint window, uint message, nint command, nint value,
        uint flags, uint timeout, out nint result);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint window, out uint process);
    [DllImport("user32.dll")] private static extern nint GetKeyboardLayout(uint thread);
}
