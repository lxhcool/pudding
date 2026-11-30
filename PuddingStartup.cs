using System.IO;
using System.Security;
using Microsoft.Win32;

namespace Pudding;

internal static class PuddingStartup
{
    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string ValueName = "PuddingDock";

    internal static bool Enabled
    {
        get
        {
            try
            {
                using var key = Registry.CurrentUser.OpenSubKey(RunKey);
                return key?.GetValue(ValueName) is string { Length: > 0 };
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or SecurityException) { return false; }
        }
    }

    internal static bool SetEnabled(bool enabled)
    {
        try
        {
            if (!enabled)
            {
                using var key = Registry.CurrentUser.OpenSubKey(RunKey, writable: true);
                key?.DeleteValue(ValueName, throwOnMissingValue: false);
                return true;
            }
            string? executable = Environment.ProcessPath;
            if (executable is null || !string.Equals(Path.GetFileName(executable), "Pudding.exe", StringComparison.OrdinalIgnoreCase))
                return false;
            string command = $"\"{executable}\" --background";
            if (command.Length > 260)
                return false;
            using var run = Registry.CurrentUser.CreateSubKey(RunKey);
            run.SetValue(ValueName, command, RegistryValueKind.String);
            return true;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or SecurityException) { return false; }
    }
}
