use crate::{
    appearance::Season,
    desktop::Window,
    graphics::{Drawing, LayerBuffer},
};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::Direct2D::ID2D1Bitmap,
        UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TOPMOST, WS_EX_TRANSPARENT},
    },
    core::{Result, w},
};

pub const BAND_HEIGHT: f32 = 38.;
pub const FRAME_INTERVAL: Duration = Duration::from_millis(30);
const DENSITY_MULTIPLIER: f32 = 1.25;
const SIZE_MULTIPLIER: f32 = 1.05;

#[derive(Clone, Copy)]
pub struct SpectrumArea {
    pub left: f32,
    pub top: f32,
    pub right: f32,
}

impl SpectrumArea {
    fn visibility(self, x: f32, y: f32, outer_radius: f32, scale: f32) -> f32 {
        // The protected region runs down to the bottom of the particle layer.
        let clearance = (self.left - x).max(x - self.right).max(self.top - y);
        ((clearance - outer_radius - scale) / (6. * scale)).clamp(0., 1.)
    }
}

pub struct SeasonalOverlay {
    window: Window,
    buffer: LayerBuffer,
    shown: bool,
}

impl SeasonalOverlay {
    pub fn new(instance: HINSTANCE, size: (i32, i32)) -> Result<Self> {
        Ok(Self {
            window: Window::new(
                instance,
                w!("Pudding Dock Seasonal Effects"),
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TRANSPARENT,
            )?,
            buffer: LayerBuffer::new(size)?,
            shown: false,
        })
    }

    pub fn paint(
        &mut self,
        dock: HWND,
        bounds: RECT,
        scale: f32,
        season: Season,
        spectrum: Option<SpectrumArea>,
    ) -> Result<()> {
        let size = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        if self.buffer.size() != size {
            self.buffer = LayerBuffer::new(size)?;
        }
        render(&mut self.buffer, scale, season, spectrum, elapsed());
        let origin = POINT {
            x: bounds.left,
            y: bounds.top,
        };
        self.buffer.show(self.window.0, origin)?;
        if !self.shown {
            // Keep lifted Dock icons and controls above the click-through effects.
            self.window.place(origin, size.0, size.1, dock)?;
            self.shown = true;
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Preview {
    surface: Option<(LayerBuffer, ID2D1Bitmap)>,
}

impl Preview {
    pub fn clear(&mut self) {
        self.surface = None;
    }

    pub fn draw(
        &mut self,
        canvas: &Drawing,
        bounds: [f32; 4],
        scale: f32,
        season: Season,
    ) -> Result<()> {
        let [left, top, right, bottom] = bounds;
        let size = ((right - left).round() as i32, (bottom - top).round() as i32);
        if size.0 < 1 || size.1 < 1 {
            return Ok(());
        }
        if self
            .surface
            .as_ref()
            .is_none_or(|(buffer, _)| buffer.size() != size)
        {
            self.surface = Some((LayerBuffer::new(size)?, canvas.empty_alpha_bitmap(size)?));
        }
        if let Some((buffer, bitmap)) = &mut self.surface {
            render(buffer, scale, season, None, elapsed());
            buffer.copy_to(bitmap)?;
            canvas.bitmap(bitmap, bounds);
        }
        Ok(())
    }
}

fn elapsed() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn render(
    buffer: &mut LayerBuffer,
    scale: f32,
    season: Season,
    spectrum: Option<SpectrumArea>,
    seconds: f64,
) {
    let (width, height) = buffer.size();
    let pixels = buffer.pixels_mut();
    pixels.fill(0);
    let mut canvas = Raster {
        pixels,
        width,
        height,
    };
    match season.effective() {
        Season::Auto | Season::Off => (),
        Season::Winter => draw_snow(&mut canvas, scale, seconds, spectrum),
        season => draw_drifting_particles(&mut canvas, scale, seconds, season, spectrum),
    }
}

fn draw_snow(canvas: &mut Raster<'_>, scale: f32, seconds: f64, spectrum: Option<SpectrumArea>) {
    let width = canvas.width as f32;
    let height = canvas.height as f32;
    let base_count = (width / (32. * scale)).round().clamp(4., 52.);
    let count = (base_count * (4. / 3.) * DENSITY_MULTIPLIER).round() as u32;
    let pitch = width / count as f32;
    for index in 0..count {
        let seed = index * 5;
        let depth = noise(seed);
        let speed = 0.115 + 0.19 * depth;
        let travel = seconds * f64::from(speed) + f64::from(noise(seed + 1));
        let progress = travel.fract() as f32;
        let cycle = travel.floor() as u32;
        let variation = seed.wrapping_add(cycle.wrapping_mul(3719));
        let size = (0.4 + 1.25 * depth * depth) * (0.85 + 0.3 * noise(variation ^ 2));
        let drift = (progress * 4.6 + noise(seed + 3) * 6.).sin() * (2. + 3. * depth) * scale;
        let x = (index as f32 + 0.2 + 0.6 * noise(variation ^ 4)) * pitch + drift;
        let y = 2. * scale + progress * (height - 6. * scale);
        let fade = (progress / 0.23).min((1. - progress) / 0.28).min(1.);
        let fade = fade * fade * (3. - 2. * fade);
        let particle_scale = scale * SIZE_MULTIPLIER;
        let radius = size * particle_scale;
        let halo = radius
            + if depth > 0.65 {
                0.8 * particle_scale
            } else {
                0.
            };
        let edge = snow_edge_visibility(x, width, halo, scale);
        let visibility = spectrum.map_or(1., |area| area.visibility(x, y, halo, scale));
        let alpha = (fade * edge * visibility * (95. + 145. * depth)) as u8;
        if alpha == 0 {
            continue;
        }
        if halo > radius {
            canvas.circle([x, y], halo, [97, 127, 155, alpha / 5]);
        }
        canvas.circle([x, y], radius, [239, 248, 255, alpha]);
    }
}

fn snow_edge_visibility(x: f32, width: f32, halo: f32, scale: f32) -> f32 {
    // Fade the whole flake before its halo touches either edge of the raster.
    ((x.min(width - x) - halo) / (6. * scale)).clamp(0., 1.)
}

fn draw_drifting_particles(
    canvas: &mut Raster<'_>,
    scale: f32,
    seconds: f64,
    season: Season,
    spectrum: Option<SpectrumArea>,
) {
    let (spacing, speed, sway, base_size) = match season {
        Season::Spring => (57., 0.155, 10., 2.3),
        Season::Summer => (64., 0.095, 9., 1.22),
        Season::Autumn => (64., 0.135, 13., 2.7),
        _ => return,
    };
    let width = canvas.width as f32;
    let height = canvas.height as f32;
    let base_count = (width / (spacing * scale)).round().clamp(3., 30.);
    let count = (base_count * DENSITY_MULTIPLIER).round() as u32;
    let pitch = width / count as f32;
    let inset = (6. * scale).min(width * 0.25).min(height * 0.25);
    for index in 0..count {
        let seed = index * 13 + 173;
        let depth = noise(seed);
        let travel =
            seconds * f64::from(speed * (0.68 + 0.64 * depth)) + f64::from(noise(seed + 1));
        let progress = travel.fract() as f32;
        let cycle = seed.wrapping_add((travel.floor() as u32).wrapping_mul(1733));
        let phase = noise(seed + 2) * std::f32::consts::TAU;
        let drift = (progress * 5.7 + phase).sin() * sway * (0.45 + 0.55 * depth) * scale;
        let x = (index as f32 + 0.18 + 0.64 * noise(cycle ^ 3)) * pitch + drift;
        let x = x.clamp(inset, width - inset);
        let travel_y = if season == Season::Summer {
            1. - progress
        } else {
            progress
        };
        let y = inset + travel_y * (height - 2. * inset);
        let size = base_size * (0.73 + 0.5 * depth) * scale * SIZE_MULTIPLIER;
        let envelope = (progress / 0.23).min((1. - progress) / 0.27).min(1.);
        let strength = envelope * envelope * (3. - 2. * envelope);
        let visibility = spectrum.map_or(1., |area| area.visibility(x, y, size * 2.5, scale));
        let alpha = (strength * visibility * (150. + 92. * depth)) as u8;
        if alpha == 0 {
            continue;
        }
        let angle = phase + progress * (3.4 + 2.4 * depth) + 0.4 * (phase + progress * 9.).sin();
        match season {
            Season::Spring => {
                let mask = PETAL_MASK.get_or_init(|| make_mask(PETAL));
                canvas.silhouette([x, y], size, angle, mask, [249, 177, 202, alpha]);
            }
            Season::Summer => {
                let pulse = 0.62 + 0.38 * (progress * 10. + phase).sin().powi(2);
                let alpha = (f32::from(alpha) * pulse) as u8;
                let halo = size * 2.5;
                canvas.circle([x, y], halo, [174, 205, 114, alpha / 7]);
                let glow = size * 1.65;
                canvas.circle([x, y], glow, [211, 225, 125, alpha / 4]);
                canvas.circle([x, y], size, [250, 244, 169, alpha]);
            }
            Season::Autumn => {
                let amber = if depth > 0.5 {
                    [249, 170, 63, alpha]
                } else {
                    [224, 103, 49, alpha]
                };
                let mask = MAPLE_MASK.get_or_init(|| make_mask(MAPLE));
                canvas.silhouette([x, y], size, angle, mask, amber);
            }
            _ => (),
        }
    }
}

const MASK_SIDE: usize = 32;
type Mask = [u8; MASK_SIDE * MASK_SIDE];
static PETAL_MASK: OnceLock<Mask> = OnceLock::new();
static MAPLE_MASK: OnceLock<Mask> = OnceLock::new();

// A round cherry petal with a cleft opposite its tapered base.
const PETAL: &[[f32; 2]] = &[
    [0., -0.48],
    [0.14, -0.82],
    [0.28, -0.94],
    [0.44, -0.88],
    [0.55, -0.70],
    [0.58, -0.43],
    [0.54, -0.18],
    [0.43, 0.10],
    [0.31, 0.36],
    [0.15, 0.62],
    [0., 0.90],
    [-0.15, 0.62],
    [-0.31, 0.36],
    [-0.43, 0.10],
    [-0.54, -0.18],
    [-0.58, -0.43],
    [-0.55, -0.70],
    [-0.44, -0.88],
    [-0.28, -0.94],
    [-0.14, -0.82],
];

// Five pointed lobes above the narrow maple stem.
const MAPLE: &[[f32; 2]] = &[
    [0., -0.98],
    [0.23, -0.43],
    [0.56, -0.74],
    [0.46, -0.16],
    [0.96, -0.35],
    [0.79, 0.04],
    [0.91, 0.23],
    [0.43, 0.52],
    [0.09, 0.48],
    [0.13, 0.94],
    [-0.08, 0.98],
    [-0.11, 0.48],
    [-0.43, 0.53],
    [-0.92, 0.24],
    [-0.79, 0.03],
    [-0.97, -0.34],
    [-0.46, -0.16],
    [-0.57, -0.73],
    [-0.24, -0.43],
];

fn make_mask(outline: &[[f32; 2]]) -> Mask {
    let inside = |x: f32, y: f32| {
        let mut hit = false;
        let mut previous = outline[outline.len() - 1];
        for &[px, py] in outline {
            let [qx, qy] = previous;
            if (py > y) != (qy > y) && x < px + (qx - px) * (y - py) / (qy - py) {
                hit = !hit;
            }
            previous = [px, py];
        }
        hit
    };
    let mut mask = [0; MASK_SIDE * MASK_SIDE];
    for y in 0..MASK_SIDE {
        for x in 0..MASK_SIDE {
            let mut covered = 0u16;
            for sy in [0.25, 0.75] {
                for sx in [0.25, 0.75] {
                    let u = (x as f32 + sx) * (2. / MASK_SIDE as f32) - 1.;
                    let v = (y as f32 + sy) * (2. / MASK_SIDE as f32) - 1.;
                    covered += u16::from(inside(u, v));
                }
            }
            mask[y * MASK_SIDE + x] = (covered * 255 / 4) as u8;
        }
    }
    mask
}

struct Raster<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
}

impl Raster<'_> {
    fn circle(&mut self, center: [f32; 2], radius: f32, color: [u8; 4]) {
        self.paint(center, radius + 0.5, color, |x, y| {
            (radius + 0.5 - (x * x + y * y).sqrt()).clamp(0., 1.)
        });
    }

    fn silhouette(&mut self, center: [f32; 2], size: f32, angle: f32, mask: &Mask, color: [u8; 4]) {
        let (sin, cos) = angle.sin_cos();
        let sample_scale = MASK_SIDE as f32 / (2. * size);
        let midpoint = MASK_SIDE as f32 * 0.5 - 0.5;
        self.paint(
            center,
            size * std::f32::consts::SQRT_2 + 0.5,
            color,
            |x, y| {
                let u = (x * cos + y * sin) * sample_scale + midpoint;
                let v = (y * cos - x * sin) * sample_scale + midpoint;
                let x0 = u.floor() as i32;
                let y0 = v.floor() as i32;
                let fx = u - x0 as f32;
                let fy = v - y0 as f32;
                let sample = |dx, dy| {
                    let x = x0 + dx;
                    let y = y0 + dy;
                    if (0..MASK_SIDE as i32).contains(&x) && (0..MASK_SIDE as i32).contains(&y) {
                        f32::from(mask[y as usize * MASK_SIDE + x as usize])
                    } else {
                        0.
                    }
                };
                let top = sample(0, 0) * (1. - fx) + sample(1, 0) * fx;
                let bottom = sample(0, 1) * (1. - fx) + sample(1, 1) * fx;
                (top * (1. - fy) + bottom * fy) / 255.
            },
        );
    }

    fn paint(
        &mut self,
        [cx, cy]: [f32; 2],
        extent: f32,
        [r, g, b, alpha]: [u8; 4],
        coverage: impl Fn(f32, f32) -> f32,
    ) {
        let x0 = ((cx - extent).floor() as i32).max(0);
        let x1 = ((cx + extent).ceil() as i32).min(self.width);
        let y0 = ((cy - extent).floor() as i32).max(0);
        let y1 = ((cy + extent).ceil() as i32).min(self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let opacity = (f32::from(alpha)
                    * coverage(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy))
                .round() as u32;
                if opacity == 0 {
                    continue;
                }
                let pixel = &mut self.pixels[(y * self.width + x) as usize];
                let previous = *pixel;
                let inverse = 255 - opacity;
                let channel = |shift: u32, tint: u8| {
                    ((u32::from(tint) * opacity + ((previous >> shift) & 255u32) * inverse + 127)
                        / 255)
                        << shift
                };
                *pixel = channel(24, 255) | channel(16, r) | channel(8, g) | channel(0, b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LayerBuffer, MAPLE, MASK_SIDE, PETAL, Season, SpectrumArea, make_mask, render, snow_edge_visibility};

    #[test]
    fn snow_halos_fade_before_both_horizontal_edges() {
        for scale in [0.5, 1., 1.5, 2.25] {
            let width = 300. * scale;
            let halo = 2. * scale;
            assert_eq!(snow_edge_visibility(halo, width, halo, scale), 0.);
            assert_eq!(snow_edge_visibility(width - halo, width, halo, scale), 0.);
            assert_eq!(snow_edge_visibility(5. * scale, width, halo, scale), 0.5);
            assert_eq!(snow_edge_visibility(width * 0.5, width, halo, scale), 1.);
        }
    }

    #[test]
    fn flakes_and_halos_fade_before_the_spectrum() {
        let spectrum = SpectrumArea {
            left: 80.,
            top: 20.,
            right: 160.,
        };
        assert_eq!(spectrum.visibility(120., 24., 3., 2.), 0.);
        assert_eq!(spectrum.visibility(120., 18., 3., 2.), 0.);
        assert_eq!(spectrum.visibility(162., 25., 3., 2.), 0.);
        assert_eq!(spectrum.visibility(120., 9., 3., 2.), 0.5);
        assert_eq!(spectrum.visibility(60., 25., 3., 2.), 1.);
    }

    #[test]
    fn petal_has_a_cleft_where_the_maple_leaf_has_a_point() {
        let petal = make_mask(PETAL);
        let maple = make_mask(MAPLE);
        let tip = 4 * MASK_SIDE + MASK_SIDE / 2;
        assert_eq!(petal[tip], 0);
        assert!(maple[tip] > 0);
        assert_ne!(petal, maple);
    }

    #[test]
    fn every_season_clears_and_refills_the_spectrum_area() {
        let mut buffer = LayerBuffer::new((640, 57)).unwrap();
        let protected = SpectrumArea {
            left: 320.,
            top: 20.,
            right: 610.,
        };
        for season in [
            Season::Spring,
            Season::Summer,
            Season::Autumn,
            Season::Winter,
        ] {
            for playing in [true, false] {
                render(&mut buffer, 1.5, season, playing.then_some(protected), 0.75);
                let pixels = buffer.pixels_mut();
                let pixel = |x: usize, y: usize| pixels[y * 640 + x];
                let inside = (20..57).any(|y| (320..610).any(|x| pixel(x, y) != 0));
                assert!(
                    (0..57).any(|y| (0..320).any(|x| pixel(x, y) != 0)),
                    "{season:?}"
                );
                assert_eq!(
                    inside, !playing,
                    "{season:?} spectrum pixels, playing={playing}"
                );
            }
        }
    }
}

fn noise(seed: u32) -> f32 {
    let bits = seed.wrapping_add(0x9e37_79b9);
    let bits = (bits ^ (bits >> 16)).wrapping_mul(0x85eb_ca6b);
    let bits = (bits ^ (bits >> 13)).wrapping_mul(0xc2b2_ae35);
    ((bits ^ (bits >> 16)) >> 8) as f32 / 16_777_216.
}
