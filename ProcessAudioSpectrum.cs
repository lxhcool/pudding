using System.Runtime.InteropServices;

namespace Pudding;

internal sealed class ProcessAudioSpectrum : IDisposable
{
    private const uint Loopback = 0x00020000;
    private const uint EventCallback = 0x00040000;
    private const uint AutoConvertPcm = 0x80000000;
    private const uint Silent = 0x2;
    private const uint DataDiscontinuity = 0x1;
    private readonly CancellationTokenSource _stop = new();
    private readonly Task _worker;
    private readonly float[] _bands = new float[MusicSpectrum.BandCount];
    private long _audioUntil;
    private bool _disposed;

    internal ProcessAudioSpectrum(uint processId)
    {
        ProcessId = processId;
        var token = _stop.Token;
        _worker = Task.Run(() => RunAsync(processId, token));
    }

    internal uint ProcessId { get; }
    internal void CopyBandsTo(Span<float> destination)
    {
        lock (_bands)
            _bands.AsSpan().CopyTo(destination);
    }
    internal bool HasRecentAudio => Environment.TickCount64 < Volatile.Read(ref _audioUntil);

    private async Task RunAsync(uint processId, CancellationToken cancellation)
    {
        if (!OperatingSystem.IsWindowsVersionAtLeast(10, 0, 20348))
            return;

        while (!cancellation.IsCancellationRequested)
        {
            IAudioClient? client = null;
            try
            {
                client = await ActivateAsync(processId).ConfigureAwait(false);
                if (!cancellation.IsCancellationRequested)
                    Capture(client, cancellation);
            }
            catch (Exception error) when (error is ExternalException or InvalidCastException) { }
            finally
            {
                Release(client);
                ClearBands();
            }
            try { await Task.Delay(2500, cancellation).ConfigureAwait(false); }
            catch (OperationCanceledException) { return; }
        }
    }

    private static async Task<IAudioClient> ActivateAsync(uint processId)
    {
        var completion = new ActivationCallback();
        var parameters = new ActivationParameters { Type = 1, ProcessId = processId, Mode = 0 };
        nint blob = Marshal.AllocHGlobal(Marshal.SizeOf<ActivationParameters>());
        IActivateOperation? operation = null;
        try
        {
            Marshal.StructureToPtr(parameters, blob, false);
            var property = new BlobVariant { Type = 65, Size = (uint)Marshal.SizeOf<ActivationParameters>(), Data = blob };
            Guid audioClient = typeof(IAudioClient).GUID;
            Marshal.ThrowExceptionForHR(ActivateAudioInterfaceAsync(@"VAD\Process_Loopback", in audioClient, in property, completion, out operation));
            return await completion.Result.Task.ConfigureAwait(false);
        }
        finally
        {
            Release(operation);
            Marshal.FreeHGlobal(blob);
            GC.KeepAlive(completion);
        }
    }

    private void Capture(IAudioClient client, CancellationToken cancellation)
    {
        using var ready = new AutoResetEvent(false);
        var format = new WaveFormat
        {
            Tag = 1, Channels = 2, SamplesPerSecond = MusicSpectrum.SampleRate, BitsPerSample = 16,
            BlockAlign = 4, BytesPerSecond = MusicSpectrum.SampleRate * 4
        };
        Marshal.ThrowExceptionForHR(client.Initialize(0, Loopback | EventCallback | AutoConvertPcm, 0, 0, in format, 0));
        Guid captureId = typeof(IAudioCaptureClient).GUID;
        Marshal.ThrowExceptionForHR(client.GetService(in captureId, out var service));
        try
        {
            var capture = (IAudioCaptureClient)service;
            Marshal.ThrowExceptionForHR(client.SetEventHandle(ready.SafeWaitHandle.DangerousGetHandle()));
            Marshal.ThrowExceptionForHR(client.Start());
            try
            {
                var spectrum = new MusicSpectrum();
                Span<float> bands = stackalloc float[MusicSpectrum.BandCount];
                short[] samples = [];
                WaitHandle[] signals = [ready, cancellation.WaitHandle];
                while (!cancellation.IsCancellationRequested)
                {
                    int wake = WaitHandle.WaitAny(signals, 400);
                    if (wake == 1)
                        break;
                    if (wake == WaitHandle.WaitTimeout)
                    {
                        ClearBands();
                        continue;
                    }

                    Marshal.ThrowExceptionForHR(capture.GetNextPacketSize(out uint next));
                    while (next > 0 && !cancellation.IsCancellationRequested)
                    {
                        Marshal.ThrowExceptionForHR(capture.GetBuffer(out nint data, out uint frames, out uint flags, out _, out _));
                        try
                        {
                            if ((flags & DataDiscontinuity) != 0)
                                spectrum.Reset();
                            bool isSilent = (flags & Silent) != 0 || data == 0;
                            int count = checked((int)frames * 2);
                            if (!isSilent)
                            {
                                if (samples.Length < count)
                                    samples = new short[count];
                                Marshal.Copy(data, samples, 0, count);
                                foreach (short sample in samples.AsSpan(0, count))
                                {
                                    if (sample is >= -24 and <= 24)
                                        continue;
                                    Volatile.Write(ref _audioUntil, Environment.TickCount64 + 450);
                                    break;
                                }
                            }
                            if (spectrum.Push(samples, (int)frames, isSilent, bands))
                                lock (_bands)
                                    bands.CopyTo(_bands);
                        }
                        finally { Marshal.ThrowExceptionForHR(capture.ReleaseBuffer(frames)); }
                        Marshal.ThrowExceptionForHR(capture.GetNextPacketSize(out next));
                    }
                }
            }
            finally { client.Stop(); }
        }
        finally { Release(service); }
    }

    private void ClearBands()
    {
        lock (_bands)
            Array.Clear(_bands);
    }

    public void Dispose()
    {
        if (_disposed)
            return;
        _disposed = true;
        _stop.Cancel();
        _ = _worker.ContinueWith(_ => _stop.Dispose(), CancellationToken.None,
            TaskContinuationOptions.ExecuteSynchronously, TaskScheduler.Default);
    }

    private static void Release(object? instance)
    {
        if (instance is not null && Marshal.IsComObject(instance))
            Marshal.ReleaseComObject(instance);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ActivationParameters { public uint Type, ProcessId, Mode; }

    [StructLayout(LayoutKind.Sequential)]
    private struct BlobVariant
    {
        public ushort Type, Reserved1, Reserved2, Reserved3;
        public uint Size;
        public nint Data;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 2)]
    private struct WaveFormat
    {
        public ushort Tag, Channels;
        public uint SamplesPerSecond, BytesPerSecond;
        public ushort BlockAlign, BitsPerSample, ExtraSize;
    }

    [ComVisible(true), ClassInterface(ClassInterfaceType.None)]
    private sealed class ActivationCallback : IActivateCallback, IAgileObject
    {
        internal TaskCompletionSource<IAudioClient> Result { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public int ActivateCompleted(IActivateOperation operation)
        {
            object? instance = null;
            try
            {
                Marshal.ThrowExceptionForHR(operation.GetActivateResult(out int result, out instance));
                Marshal.ThrowExceptionForHR(result);
                if (instance is not IAudioClient client)
                    throw new InvalidCastException("WASAPI did not return an audio client.");
                Result.TrySetResult(client);
            }
            catch (Exception error)
            {
                Release(instance);
                Result.TrySetException(error);
            }
            return 0;
        }
    }

    [ComImport, Guid("94EA2B94-E9CC-49E0-C0FF-EE64CA8F5B90"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAgileObject;

    [ComImport, Guid("41D949AB-9862-444A-80F6-C261334DA5EB"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IActivateCallback
    {
        [PreserveSig] int ActivateCompleted(IActivateOperation operation);
    }

    [ComImport, Guid("72A22D78-CDE4-431D-B8CC-843A71199B6D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IActivateOperation
    {
        [PreserveSig] int GetActivateResult(out int result, [MarshalAs(UnmanagedType.IUnknown)] out object? audioInterface);
    }

    [ComImport, Guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioClient
    {
        [PreserveSig] int Initialize(int shareMode, uint flags, long duration, long period, in WaveFormat format, nint session);
        [PreserveSig] int GetBufferSize(out uint frames);
        [PreserveSig] int GetStreamLatency(out long latency);
        [PreserveSig] int GetCurrentPadding(out uint frames);
        [PreserveSig] int IsFormatSupported(int mode, in WaveFormat format, out nint match);
        [PreserveSig] int GetMixFormat(out nint format);
        [PreserveSig] int GetDevicePeriod(out long defaultPeriod, out long minPeriod);
        [PreserveSig] int Start();
        [PreserveSig] int Stop();
        [PreserveSig] int Reset();
        [PreserveSig] int SetEventHandle(nint ready);
        [PreserveSig] int GetService(in Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object instance);
    }

    [ComImport, Guid("C8ADBD64-E71E-48A0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioCaptureClient
    {
        [PreserveSig] int GetBuffer(out nint data, out uint frames, out uint flags, out ulong devicePosition, out ulong qpc);
        [PreserveSig] int ReleaseBuffer(uint frames);
        [PreserveSig] int GetNextPacketSize(out uint frames);
    }

    [DllImport("mmdevapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int ActivateAudioInterfaceAsync(string path, in Guid iid, in BlobVariant property,
        IActivateCallback completion, out IActivateOperation operation);
}
