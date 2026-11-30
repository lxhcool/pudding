use std::f32::consts::TAU;

pub const RATE: u32 = 44_100;
const FRAME: usize = 2048;
const HOP: usize = 882;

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
        }
    }

    pub fn reset(&mut self) {
        self.write = 0;
        self.received = 0;
        self.pending = 0;
        self.silent_run = 0;
    }

    pub fn feed(&mut self, interleaved: Option<&[i16]>, count: usize) -> Option<[f32; 3]> {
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
                    [0.; 3]
                } else {
                    self.bands()
                });
                self.pending = 0;
            }
        }
        result
    }

    fn bands(&mut self) -> [f32; 3] {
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

        const EDGES: [usize; 9] = [45, 115, 250, 480, 900, 1900, 4000, 8200, 15000];
        let levels: [f32; 8] = std::array::from_fn(|i| {
            let first = (EDGES[i] * FRAME).div_ceil(RATE as usize);
            let end = (EDGES[i + 1] * FRAME).div_ceil(RATE as usize);
            let peak = (first..end)
                .map(|bin| self.transform[bin].power() + self.transform[FRAME - bin].power())
                .fold(0., f32::max);
            let amplitude = (peak * 0.5).sqrt() / (FRAME / 4) as f32;
            ((20. * amplitude.max(1e-6).log10() + 58.) / 46.).clamp(0., 1.)
        });
        let groups = [&levels[0..2], &levels[2..4], &levels[4..8]];
        groups.map(|range| (range.iter().map(|n| n * n).sum::<f32>() / range.len() as f32).sqrt())
    }
}
