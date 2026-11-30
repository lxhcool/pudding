using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json.Nodes;

namespace Pudding.Lighting;

internal static class LightingAccountStore
{
    internal static string DirectoryPath => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Pudding", "Lighting");
    private static string AccountPath => Path.Combine(DirectoryPath, "account.dat");

    internal static JsonObject? Load()
    {
        try
        {
            if (File.Exists(AccountPath))
                return JsonNode.Parse(Encoding.UTF8.GetString(Protect(File.ReadAllBytes(AccountPath), false))) as JsonObject;
            string prototype = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MijiaLamp", "auth.json");
            if (File.Exists(prototype) && JsonNode.Parse(File.ReadAllText(prototype)) is JsonObject imported && imported["serviceToken"] is not null)
            { Save(imported); return imported; }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or System.Text.Json.JsonException or Win32Exception) { }
        return null;
    }
    internal static void Save(JsonObject account)
    {
        Directory.CreateDirectory(DirectoryPath);
        File.WriteAllBytes(AccountPath, Protect(Encoding.UTF8.GetBytes(account.ToJsonString()), true));
    }
    internal static byte[] Protect(byte[] value, bool encrypt)
    {
        var input = new Blob { Length = value.Length, Data = Marshal.AllocHGlobal(value.Length) };
        Blob output = default;
        try
        {
            Marshal.Copy(value, 0, input.Data, value.Length);
            bool success = encrypt ? CryptProtectData(ref input, null, 0, 0, 0, 1, out output) : CryptUnprotectData(ref input, 0, 0, 0, 0, 1, out output);
            if (!success) throw new Win32Exception(Marshal.GetLastWin32Error());
            byte[] result = new byte[output.Length];
            Marshal.Copy(output.Data, result, 0, result.Length);
            return result;
        }
        finally { Marshal.FreeHGlobal(input.Data); if (output.Data != 0) LocalFree(output.Data); }
    }
    [StructLayout(LayoutKind.Sequential)] private struct Blob { public int Length; public nint Data; }
    [DllImport("crypt32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    [return: MarshalAs(UnmanagedType.Bool)] private static extern bool CryptProtectData(ref Blob input, string? description, nint entropy, nint reserved, nint prompt, int flags, out Blob output);
    [DllImport("crypt32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)] private static extern bool CryptUnprotectData(ref Blob input, nint description, nint entropy, nint reserved, nint prompt, int flags, out Blob output);
    [DllImport("kernel32.dll")] private static extern nint LocalFree(nint memory);
}
