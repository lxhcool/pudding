using System.Runtime.InteropServices;

namespace Pudding;

internal readonly record struct SystemVolume(float Level, bool Muted);

internal static partial class SystemAudio
{
    internal static SystemVolume? Read() => WithDefaultOutput<SystemVolume>(endpoint =>
    {
        endpoint.GetMasterVolumeLevelScalar(out float level);
        endpoint.GetMute(out bool muted);
        return new SystemVolume(level, muted);
    });

    internal static bool SetVolume(float level) => WithDefaultOutput<bool>(endpoint =>
    {
        endpoint.SetMasterVolumeLevelScalar(Math.Clamp(level, 0, 1), 0);
        return true;
    }) is true;

    internal static bool ToggleMute() => WithDefaultOutput<bool>(endpoint =>
    {
        endpoint.GetMute(out bool muted);
        endpoint.SetMute(!muted, 0);
        return true;
    }) is true;

    private static T? WithDefaultOutput<T>(Func<IAudioEndpointVolume, T> action) where T : struct
    {
        IMMDeviceEnumerator? enumerator = null;
        IMMDevice? output = null;
        object? endpoint = null;
        try
        {
            enumerator = (IMMDeviceEnumerator)new MultimediaDeviceEnumerator();
            enumerator.GetDefaultAudioEndpoint(0, 1, out output); // eRender, eMultimedia
            Guid id = typeof(IAudioEndpointVolume).GUID;
            output.Activate(in id, 23, 0, out endpoint); // CLSCTX_ALL
            return action((IAudioEndpointVolume)endpoint);
        }
        catch (COMException)
        {
            return null;
        }
        finally
        {
            if (endpoint is not null)
                Marshal.ReleaseComObject(endpoint);
            if (output is not null)
                Marshal.ReleaseComObject(output);
            if (enumerator is not null)
                Marshal.ReleaseComObject(enumerator);
        }
    }

    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    private class MultimediaDeviceEnumerator;

    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceEnumerator
    {
        void EnumAudioEndpoints(int flow, uint stateMask, out IAudioDevices devices);
        void GetDefaultAudioEndpoint(int flow, int role, out IMMDevice device);
        void GetDevice([MarshalAs(UnmanagedType.LPWStr)] string id, out IMMDevice device);
    }

    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDevice
    {
        void Activate(in Guid iid, uint context, nint parameters, [MarshalAs(UnmanagedType.IUnknown)] out object result);
        void OpenPropertyStore(uint mode, out IAudioProperties properties);
        void GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        void GetState(out uint state);
    }

    // The method order matches the native COM vtable.
    [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioEndpointVolume
    {
        void RegisterControlChangeNotify(nint callback);
        void UnregisterControlChangeNotify(nint callback);
        void GetChannelCount(out uint channels);
        void SetMasterVolumeLevel(float level, nint context);
        void SetMasterVolumeLevelScalar(float level, nint context);
        void GetMasterVolumeLevel(out float level);
        void GetMasterVolumeLevelScalar(out float level);
        void SetChannelVolumeLevel(uint channel, float level, nint context);
        void SetChannelVolumeLevelScalar(uint channel, float level, nint context);
        void GetChannelVolumeLevel(uint channel, out float level);
        void GetChannelVolumeLevelScalar(uint channel, out float level);
        void SetMute([MarshalAs(UnmanagedType.Bool)] bool muted, nint context);
        void GetMute([MarshalAs(UnmanagedType.Bool)] out bool muted);
    }
}
