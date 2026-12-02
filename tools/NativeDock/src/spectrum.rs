use std::f32::consts::TAU;

pub const RATE: u32 = 44_100;
pub const BANDS: usize = 16;
const FRAME: usize = 2048;
const HOP: usize = 512;

#[derive(Clone, Copy, Default)]
struct Complex {
    real: f32,
    imag: f32,
}

impl Complex {
    fn power(self) -> f32 {
        self.real * self.real + self.imag * self.imag
    }

    fn multiply(self, other: Self) -> Self {
        Self {
            real: self.real * other.real - self.imag * other.imag,
            imag: self.real * other.imag + self.imag * other.real,
        }
    }

    fn scale(self, factor: f32) -> Self {
        Self {
            real: self.real * factor,
            imag: self.imag * factor,
        }
    }
}

pub struct Spectrum {
    frames: [Complex; FRAME],
    transform: [Complex; FRAME],
    hann: [f32; FRAME],
    twiddle: [Complex; FRAME / 2],
    write: usize,
    received: usize,
    pending: usize,
    silent_run: usize,
    agc_peak: f32,
}

impl Spectrum {
    pub fn new() -> Self {
        Self {
            frames: [Complex::default(); FRAME],
            transform: [Complex::default(); FRAME],
            hann: std::array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f32 / (FRAME - 1) as f32).cos()),
            twiddle: std::array::from_fn(|i| {
                let (imag, real) = (-TAU * i as f32 / FRAME as f32).sin_cos();
                Complex { real, imag }
            }),
            write: 0,
            received: 0,
            pending: 0,
            silent_run: 0,
            agc_peak: 0.38,
        }
    }

    pub fn reset(&mut self) {
        self.write = 0;
        self.received = 0;
        self.pending = 0;
        self.silent_run = 0;
        self.agc_peak = 0.38;
    }

    pub fn feed(&mut self, interleaved: Option<&[i16]>, count: usize) -> Option<[f32; BANDS]> {
        let mut result = None;
        for i in 0..count {
            self.frames[self.write] = if let Some(samples) = interleaved {
                self.silent_run = 0;
                Complex {
                    real: samples[2 * i] as f32 / 32768.0,
                    imag: samples[2 * i + 1] as f32 / 32768.0,
                }
            } else {
                self.silent_run = (self.silent_run + 1).min(FRAME);
                Complex::default()
            };
            self.write = (self.write + 1) & (FRAME - 1);
            self.received = (self.received + 1).min(FRAME);
            self.pending += 1;
            if self.received == FRAME && self.pending >= HOP {
                result = Some(if self.silent_run == FRAME {
                    [0.; BANDS]
                } else {
                    self.bands()
                });
                self.pending = 0;
            }
        }
        result
    }

    fn bands(&mut self) -> [f32; BANDS] {
        for (index, weight) in self.hann.iter().enumerate() {
            let flipped = index.reverse_bits() >> (usize::BITS - FRAME.trailing_zeros());
            self.transform[flipped] =
                self.frames[(self.write + index) & (FRAME - 1)].scale(*weight);
        }
        let mut span = 2;
        while span <= FRAME {
            let half = span / 2;
            let stride = FRAME / span;
            for block in self.transform.chunks_exact_mut(span) {
                for i in 0..half {
                    let even = block[i];
                    let odd = block[i + half].multiply(self.twiddle[i * stride]);
                    block[i] = Complex {
                        real: even.real + odd.real,
                        imag: even.imag + odd.imag,
                    };
                    block[i + half] = Complex {
                        real: even.real - odd.real,
                        imag: even.imag - odd.imag,
                    };
                }
            }
            span *= 2;
        }

        const EDGES: [usize; BANDS + 1] = [
            40, 75, 115, 165, 230, 320, 440, 600, 820, 1120, 1550, 2150, 3000, 4200, 6000, 9000,
            14500,
        ];
        let mut raw = [0.0f32; BANDS];
        let mut frame_max = 0.0f32;
        for i in 0..BANDS {
            let first = (EDGES[i] * FRAME / RATE as usize).max(1);
            let end = ((EDGES[i + 1] * FRAME).div_ceil(RATE as usize)).max(first + 1);
            let peak = (first..end)
                .map(|bin| self.transform[bin].power() + self.transform[FRAME - bin].power())
                .fold(0., f32::max);
            let amplitude = (peak * 0.5).sqrt() / (FRAME / 4) as f32;
            let tilt_db = (i as f32 / (BANDS - 1) as f32) * 11.0;
            let db = 20. * amplitude.max(1e-6).log10() + tilt_db;
            let normalized = ((db + 66.) / 58.).clamp(0., 1.);
            raw[i] = normalized;
            if normalized > frame_max {
                frame_max = normalized;
            }
        }
        if frame_max > self.agc_peak {
            self.agc_peak = self.agc_peak * 0.65 + frame_max * 0.35;
        } else {
            self.agc_peak = (self.agc_peak * 0.99).max(0.42);
        }
        let scale = 1.0 / self.agc_peak.max(0.42);
        std::array::from_fn(|i| {
            let v = (raw[i] * scale).clamp(0., 1.);
            if v < 0.08 {
                0.
            } else {
                ((v - 0.08) / 0.92).powf(1.55)
            }
        })
    }
}
