using System.Numerics;

namespace Pudding;

internal sealed class MusicSpectrum
{
    internal const int SampleRate = 44100;
    internal const int BandCount = 8;
    private const int FrameSize = 2048;
    private const int HopSize = 882;
    private static readonly int[] Edges = [45, 115, 250, 480, 900, 1900, 4000, 8200, 15000];
    private static readonly Complex[] Twiddles = Enumerable.Range(0, FrameSize / 2)
        .Select(i => Complex.FromPolarCoordinates(1, -2 * Math.PI * i / FrameSize)).ToArray();
    private static readonly double[] Hann = Enumerable.Range(0, FrameSize)
        .Select(i => 0.5 - 0.5 * Math.Cos(2 * Math.PI * i / (FrameSize - 1))).ToArray();
    private static readonly int[] BitReversed = Enumerable.Range(0, FrameSize).Select(ReverseIndex).ToArray();

    private readonly Complex[] _samples = new Complex[FrameSize];
    private readonly Complex[] _transform = new Complex[FrameSize];
    private int _write;
    private int _available;
    private int _sinceAnalysis;
    private int _silentSamples;

    internal void Reset()
    {
        _write = _available = _sinceAnalysis = _silentSamples = 0;
    }

    internal bool Push(short[] samples, int frames, bool silent, Span<float> bands)
    {
        int precedingSilence = _silentSamples;
        _silentSamples = silent ? Math.Min(FrameSize, _silentSamples + frames) : 0;
        bool analyzed = false;
        for (int i = 0; i < frames; i++)
        {
            // One complex FFT packs two stereo channels without cancelling antiphase audio.
            _samples[_write] = silent ? Complex.Zero : new(samples[2 * i] / 32768.0, samples[2 * i + 1] / 32768.0);
            _write = (_write + 1) & (FrameSize - 1);
            _available = Math.Min(_available + 1, FrameSize);
            _sinceAnalysis++;
            if (_available == FrameSize && _sinceAnalysis >= HopSize)
            {
                if (silent && precedingSilence + i + 1 >= FrameSize)
                    bands.Clear();
                else
                    Analyze(bands);
                analyzed = true;
                _sinceAnalysis = 0;
            }
        }
        return analyzed;
    }

    private void Analyze(Span<float> bands)
    {
        for (int i = 0; i < FrameSize; i++)
            _transform[BitReversed[i]] = _samples[(_write + i) & (FrameSize - 1)] * Hann[i];

        for (int size = 2; size <= FrameSize; size *= 2)
        {
            int half = size / 2;
            int stride = FrameSize / size;
            for (int block = 0; block < FrameSize; block += size)
                for (int i = 0; i < half; i++)
                {
                    Complex even = _transform[block + i];
                    Complex odd = _transform[block + i + half] * Twiddles[i * stride];
                    _transform[block + i] = even + odd;
                    _transform[block + i + half] = even - odd;
                }
        }

        for (int band = 0; band < BandCount; band++)
        {
            int first = (Edges[band] * FrameSize + SampleRate - 1) / SampleRate;
            int end = (Edges[band + 1] * FrameSize + SampleRate - 1) / SampleRate;
            double peak = 0;
            for (int bin = first; bin < end; bin++)
            {
                // The positive/negative bin pair gives the combined left and right energy.
                double power = Power(_transform[bin]) + Power(_transform[FrameSize - bin]);
                peak = Math.Max(peak, power);
            }
            double amplitude = Math.Sqrt(peak / 2) / (FrameSize / 4);
            double decibels = 20 * Math.Log10(Math.Max(amplitude, 1e-6));
            bands[band] = (float)Math.Clamp((decibels + 58) / 46, 0, 1);
        }
    }

    private static double Power(Complex value) => value.Real * value.Real + value.Imaginary * value.Imaginary;

    private static int ReverseIndex(int index)
    {
        int reversed = 0;
        for (int bit = FrameSize; bit > 1; bit >>= 1)
        {
            reversed = (reversed << 1) | (index & 1);
            index >>= 1;
        }
        return reversed;
    }
}
