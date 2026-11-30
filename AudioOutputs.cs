using System.Runtime.InteropServices;

namespace Pudding;

internal sealed record AudioOutput(string Id, string Name, bool IsDefault);

internal static partial class SystemAudio
{
    private static readonly AudioProperty FriendlyName = new(new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0"), 14);

    internal static IReadOnlyList<AudioOutput> ReadOutputs()
    {
        var enumerator = (IMMDeviceEnumerator)new MultimediaDeviceEnumerator();
        try
        {
            string? current = DefaultOutputId(enumerator);
            enumerator.EnumAudioEndpoints(0, 1, out var devices); // eRender, DEVICE_STATE_ACTIVE
            try
            {
                var outputs = new List<AudioOutput>();
                devices.GetCount(out uint count);
                for (uint i = 0; i < count; i++)
                {
                    devices.Item(i, out var device);
                    try
                    {
                        device.GetId(out string id);
                        outputs.Add(new AudioOutput(id, ReadOutputName(device) ?? "音频设备", id == current));
                    }
                    catch (COMException) { /* The device may have disappeared during enumeration. */ }
                    finally { Marshal.ReleaseComObject(device); }
                }
                return outputs.OrderBy(output => output.Name, StringComparer.CurrentCultureIgnoreCase).ToArray();
            }
            finally { Marshal.ReleaseComObject(devices); }
        }
        finally { Marshal.ReleaseComObject(enumerator); }
    }

    internal static bool SelectOutput(string id)
    {
        var enumerator = (IMMDeviceEnumerator)new MultimediaDeviceEnumerator();
        try
        {
            enumerator.GetDevice(id, out var device);
            try
            {
                device.GetState(out uint state);
                if ((state & 1) == 0)
                    return false;
            }
            finally { Marshal.ReleaseComObject(device); }

            if (DefaultOutputId(enumerator) == id)
                return true;

            var policy = (IPolicyConfig)new PolicyConfigClient();
            try
            {
                if (policy.SetDefaultEndpoint(id, 1) < 0)
                    return false;
                for (int attempt = 0; attempt < 8; attempt++)
                {
                    if (DefaultOutputId(enumerator) == id)
                        return true;
                    Thread.Sleep(40);
                }
                return false;
            }
            finally { Marshal.ReleaseComObject(policy); }
        }
        finally { Marshal.ReleaseComObject(enumerator); }
    }

    private static string? DefaultOutputId(IMMDeviceEnumerator enumerator)
    {
        try
        {
            enumerator.GetDefaultAudioEndpoint(0, 1, out var device); // eRender, eMultimedia
            try { device.GetId(out string id); return id; }
            finally { Marshal.ReleaseComObject(device); }
        }
        catch (COMException) { return null; }
    }

    private static string? ReadOutputName(IMMDevice device)
    {
        device.OpenPropertyStore(0, out var properties);
        try
        {
            properties.GetValue(in FriendlyName, out var value);
            try { return value.Type == 31 ? Marshal.PtrToStringUni(value.Pointer) : null; }
            finally { PropVariantClear(ref value); }
        }
        finally { Marshal.ReleaseComObject(properties); }
    }

    [ComImport, Guid("870AF99C-171D-4F9E-AF0D-E63DF40C2BC9")]
    private class PolicyConfigClient;

    // Core Audio documents endpoint enumeration. Windows' policy interface selects the system default.
    [ComImport, Guid("F8679F50-850A-41CF-9C72-430F290290C8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPolicyConfig
    {
        void GetMixFormat();
        void GetDeviceFormat();
        void ResetDeviceFormat();
        void SetDeviceFormat();
        void GetProcessingPeriod();
        void SetProcessingPeriod();
        void GetShareMode();
        void SetShareMode();
        void GetPropertyValue();
        void SetPropertyValue();
        [PreserveSig] int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string id, int role);
    }
}
