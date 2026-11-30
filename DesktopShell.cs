using System.Runtime.InteropServices;
using Microsoft.CSharp.RuntimeBinder;

namespace Pudding;

internal static class DesktopShell
{
    internal static bool Launch(string target, string arguments = "", string verb = "", string? workingDirectory = null, int show = 1) =>
        Launch(target, arguments, verb, workingDirectory, out _, show);

    internal static bool Launch(string target, string arguments, string verb, string? workingDirectory, out bool cancelled, int show = 1)
    {
        cancelled = false;
        if (string.IsNullOrWhiteSpace(target) || Type.GetTypeFromProgID("Shell.Application") is not { } shellType)
            return false;

        object? shell = null, windows = null, desktop = null, view = null, application = null;
        try
        {
            shell = Activator.CreateInstance(shellType);
            if (shell is null)
                return false;
            windows = ((dynamic)shell).Windows();
            if (windows is null)
                return false;
            // The unsigned SWC_DESKTOP value selects Explorer's desktop view instead of a window index.
            desktop = ((dynamic)windows).Item(8u);
            if (desktop is null)
                return false;
            view = ((dynamic)desktop).Document;
            if (view is null)
                return false;
            application = ((dynamic)view).Application;
            if (application is null)
                return false;

            ((dynamic)application).ShellExecute(target, arguments, workingDirectory ?? "", verb, show);
            return true;
        }
        catch (COMException error)
        {
            cancelled = error.HResult == unchecked((int)0x800704C7);
            return false;
        }
        catch (RuntimeBinderException) { return false; }
        finally
        {
            Release(application);
            Release(view);
            Release(desktop);
            Release(windows);
            Release(shell);
        }
    }

    private static void Release(object? value)
    {
        if (value is not null && Marshal.IsComObject(value))
            Marshal.ReleaseComObject(value);
    }
}
