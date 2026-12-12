use super::*;

fn expand_symmetric(bands: [f32; BANDS]) -> [f32; 32] {
    // Arrange bands symmetrically from center outward with a smooth sine bell
    // envelope so both ends melt seamlessly into 0 at the Dock rim (no steep cliffs).
    let mut out = [0.0f32; 32];
    for i in 0..32 {
        let t = (i as f32 + 0.5) / 32.0; // 0..1 left to right
        let dist = (t - 0.5).abs() * 2.0; // 0 at center, 1 at edges
        let band_pos = (dist * (BANDS - 1) as f32).clamp(0., (BANDS - 1) as f32);
        let lo = band_pos.floor() as usize;
        let hi = (lo + 1).min(BANDS - 1);
        let frac = band_pos - lo as f32;
        let value = bands[lo] * (1. - frac) + bands[hi] * frac;
        let s = (std::f32::consts::PI * t).sin();
        let envelope = s * s; // Hann window: zero slope at both ends for seamless tangential fusion.
        out[i] = (value * envelope).clamp(0., 1.);
    }
    out
}

pub(super) fn wave_palette(light: bool, accent: Option<[u8; 3]>) -> [u8; 3] {
    // The visualizer floats over the desktop wallpaper (outside the Dock), so it
    // should always read as luminous frosted light rather than dark ink—even in Light Mode.
    let Some([r, g, b]) = accent else {
        return if light {
            [248, 251, 255]
        } else {
            [255, 255, 255]
        };
    };
    let (rf, gf, bf) = (r as f32, g as f32, b as f32);
    let max = rf.max(gf).max(bf).max(1.);
    let boost = (232. / max).max(1.);
    let white_mix = if light { 0.25 } else { 0.35 };
    let mix = |c: f32| {
        ((c * boost).min(255.) * (1. - white_mix) + 255. * white_mix).clamp(0., 255.) as u8
    };
    [mix(rf), mix(gf), mix(bf)]
}

pub(super) fn draw_wave(
    canvas: &Drawing,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    levels: [f32; BANDS],
    peaks: [f32; BANDS],
    phase: f32,
    style: u8,
    light: bool,
    accent: Option<[u8; 3]>,
) -> Result<()> {
    let active = levels.iter().any(|&v| v > 0.) || peaks.iter().any(|&v| v > 0.);
    if !active {
        return Ok(());
    }
    let scale = (height / MUSIC_WAVE_HEIGHT as f32).max(0.5);
    let bars = expand_symmetric(levels);
    let peak_bars = expand_symmetric(peaks);
    let bottom = y + height;
    let rgb = wave_palette(light, accent);
    let tint = |alpha: u8| [rgb[0], rgb[1], rgb[2], alpha];
    match style {
        // Style 0: 频谱柱 — 32 slender frosted-glass bars rising cleanly above the Dock rim
        0 => {
            let pad = 6. * scale;
            let inner_w = (width - 2. * pad).max(32.);
            let count = bars.len() as f32;
            let slot = inner_w / count;
            let gap = (slot * 0.44).max(2. * scale);
            let bar_w = (slot - gap).clamp(2.2 * scale, 5.2 * scale);
            let radius = bar_w * 0.5;
            let stops = if light {
                [
                    (0., tint(168)),
                    (0.55, tint(96)),
                    (0.88, tint(22)),
                    (1., tint(0)),
                ]
            } else {
                [
                    (0., tint(205)),
                    (0.55, tint(118)),
                    (0.88, tint(26)),
                    (1., tint(0)),
                ]
            };
            let brush = canvas.gradient(y, bottom, &stops)?;
            let max_h = (height - 2. * scale).max(2.);
            canvas.clip([x, y, x + width, bottom]);
            for (i, &level) in bars.iter().enumerate() {
                if level <= 0.01 {
                    continue;
                }
                let bar_h = (level * max_h).max(2. * scale);
                let left = x + pad + i as f32 * slot + (slot - bar_w) * 0.5;
                let top = bottom - bar_h;
                canvas.fill_gradient([left, top, left + bar_w, bottom + radius], radius, &brush);
            }
            canvas.unclip();
        }
        // Style 1: 双层波浪 — Live frosted wave + lagging echo mist wave
        1 => {
            let max_h = (bottom - y - 2.5 * scale).max(2.);
            let smooth = |src: &[f32; 32]| -> [f32; 32] {
                let mut dst = [0.0f32; 32];
                for i in 0..32usize {
                    let prev = src[i.saturating_sub(1)];
                    let curr = src[i];
                    let next = src[(i + 1).min(31)];
                    dst[i] = (prev * 0.25 + curr * 0.5 + next * 0.25).clamp(0., 1.);
                }
                dst
            };
            let build_wave =
                |samples: &[f32; 32]| -> Result<(ID2D1PathGeometry, ID2D1PathGeometry)> {
                    let mut pts = Vec::with_capacity(samples.len() + 2);
                    pts.push(Vector2 { X: x, Y: bottom });
                    for (i, &level) in samples.iter().enumerate() {
                        let t = (i as f32 + 0.5) / samples.len() as f32;
                        pts.push(Vector2 {
                            X: x + t * width,
                            Y: bottom - level * max_h,
                        });
                    }
                    pts.push(Vector2 {
                        X: x + width,
                        Y: bottom,
                    });
                    let fill_shape = canvas.geometry()?;
                    let stroke_shape = canvas.geometry()?;
                    unsafe {
                        let fill_sink = fill_shape.Open()?;
                        let stroke_sink = stroke_shape.Open()?;
                        fill_sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                        stroke_sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                        for pair in pts.windows(2) {
                            let [from, to] = [pair[0], pair[1]];
                            let tangent = (to.X - from.X) * 0.48;
                            let seg = D2D1_BEZIER_SEGMENT {
                                point1: Vector2 {
                                    X: from.X + tangent,
                                    Y: from.Y,
                                },
                                point2: Vector2 {
                                    X: to.X - tangent,
                                    Y: to.Y,
                                },
                                point3: to,
                            };
                            fill_sink.AddBezier(&seg);
                            stroke_sink.AddBezier(&seg);
                        }
                        fill_sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        stroke_sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        fill_sink.Close()?;
                        stroke_sink.Close()?;
                    }
                    Ok((fill_shape, stroke_shape))
                };
            canvas.clip([x, y, x + width, bottom]);
            let live = smooth(&bars);
            let echo = smooth(&smooth(&peak_bars));
            let (back_fill, back_stroke) = build_wave(&echo)?;
            let back_stops = [
                (0., tint(84)),
                (0.55, tint(36)),
                (0.85, tint(10)),
                (1., tint(0)),
            ];
            let back_brush = canvas.gradient(y, bottom, &back_stops)?;
            canvas.fill_geometry(&back_fill, &back_brush);
            let back_stroke_brush = canvas.gradient_between(
                [x, 0.],
                [x + width, 0.],
                &[
                    (0., tint(0)),
                    (0.24, tint(42)),
                    (0.76, tint(42)),
                    (1., tint(0)),
                ],
            )?;
            canvas.stroke_geometry(&back_stroke, &back_stroke_brush, 1.0);
            let (fill_shape, stroke_shape) = build_wave(&live)?;
            let stops = [
                (0., tint(152)),
                (0.5, tint(72)),
                (0.84, tint(18)),
                (1., tint(0)),
            ];
            let brush = canvas.gradient(y, bottom, &stops)?;
            canvas.fill_geometry(&fill_shape, &brush);
            let stroke_brush = canvas.gradient_between(
                [x, 0.],
                [x + width, 0.],
                &[
                    (0., tint(0)),
                    (0.24, tint(76)),
                    (0.76, tint(76)),
                    (1., tint(0)),
                ],
            )?;
            canvas.stroke_geometry(&stroke_shape, &stroke_brush, 1.0);
            canvas.unclip();
        }
        // Style 2: 极光光晕 — 5 soft breathing radial ambient glows clipped strictly above the Dock rim
        2 => {
            canvas.clip([x, y, x + width, bottom]);
            let avg = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
            let bass = avg(&levels[0..4]);
            let mid_lo = avg(&levels[4..8]);
            let mid_hi = avg(&levels[8..12]);
            let treble = avg(&levels[12..BANDS]);
            let orbs = [
                (
                    0.18 + 0.03 * (phase * 0.7).sin(),
                    treble * 0.85 + mid_hi * 0.35,
                    0.20,
                ),
                (
                    0.35 + 0.035 * (phase * 0.9 + 1.2).cos(),
                    mid_lo * 0.8 + bass * 0.3,
                    0.24,
                ),
                (
                    0.50 + 0.025 * (phase * 0.6 + 2.4).sin(),
                    bass * 0.95 + mid_lo * 0.2,
                    0.28,
                ),
                (
                    0.66 + 0.035 * (phase * 0.85 + 3.6).cos(),
                    mid_hi * 0.8 + bass * 0.3,
                    0.24,
                ),
                (
                    0.82 + 0.03 * (phase * 0.75 + 4.8).sin(),
                    treble * 0.85 + mid_hi * 0.35,
                    0.20,
                ),
            ];
            let max_alpha = 152.0f32;
            for (pos, energy, rx_ratio) in orbs {
                let e = energy.clamp(0., 1.);
                if e <= 0.015 {
                    continue;
                }
                let cx = x + pos * width;
                let rx = width * rx_ratio * (0.78 + 0.38 * e);
                let ry = height * (0.42 + 0.68 * e);
                let a0 = (max_alpha * e).round().clamp(0., 255.) as u8;
                let a1 = (a0 as f32 * 0.42).round() as u8;
                canvas.radial_glow(
                    [cx, bottom],
                    rx,
                    ry,
                    &[(0., tint(a0)), (0.52, tint(a1)), (1., tint(0))],
                )?;
            }
            canvas.unclip();
        }
        // Style 3: 点阵星光 — 32-column Hi-Fi dot matrix with gentle peak dot
        3 => {
            canvas.clip([x, y, x + width, bottom]);
            let pad = 6. * scale;
            let inner_w = (width - 2. * pad).max(32.);
            let count = bars.len() as f32;
            let slot = inner_w / count;
            let rows = 5usize;
            let row_step = (height - 3. * scale) / rows as f32;
            let dot_r = (slot * 0.24).clamp(1.2 * scale, 2.0 * scale);
            let max_alpha = 215.0f32;
            for (i, (&level, &peak)) in bars.iter().zip(peak_bars.iter()).enumerate() {
                let cx = x + pad + (i as f32 + 0.5) * slot;
                let lit = level * rows as f32;
                for row in 0..rows {
                    let frac = (lit - row as f32).clamp(0., 1.);
                    if frac <= 0.04 {
                        continue;
                    }
                    let cy = bottom - (row as f32 + 0.55) * row_step;
                    let height_fade = 0.45 + 0.55 * ((row + 1) as f32 / rows as f32);
                    let alpha = (max_alpha * frac * height_fade).round().clamp(0., 255.) as u8;
                    canvas.tile(
                        [cx - dot_r, cy - dot_r, cx + dot_r, cy + dot_r],
                        dot_r,
                        rgba_color(tint(alpha)),
                    );
                }
                let peak_row = ((peak * rows as f32).floor() as usize).min(rows - 1);
                if peak > 0.08 && (peak_row as f32) >= lit {
                    let cy = bottom - (peak_row as f32 + 0.55) * row_step;
                    let r = dot_r * 0.82;
                    canvas.tile([cx - r, cy - r, cx + r, cy + r], r, rgba_color(tint(155)));
                }
            }
            canvas.unclip();
        }
        // Style 4: 声波光丝 — 3 interlaced silk harmonic threads
        4 => {
            canvas.clip([x, y, x + width, bottom]);
            let avg = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
            let bass = avg(&levels[0..4]);
            let mid = avg(&levels[4..10]);
            let treble = avg(&levels[10..BANDS]);
            let threads = [
                (bass, 2.2f32, 0.0f32, 205u8, 1.45 * scale),
                (mid, 3.6f32, 1.9f32, 158u8, 1.15 * scale),
                (treble, 5.2f32, 3.8f32, 120u8, 0.95 * scale),
            ];
            let max_h = (height - 3. * scale).max(2.);
            let steps = 40usize;
            for (energy, freq, offset, alpha, stroke_w) in threads {
                if energy <= 0.01 {
                    continue;
                }
                let shape = canvas.geometry()?;
                unsafe {
                    let sink = shape.Open()?;
                    let mut pts = Vec::with_capacity(steps + 1);
                    for s in 0..=steps {
                        let t = s as f32 / steps as f32;
                        let env = (std::f32::consts::PI * t).sin();
                        let env = env * env;
                        let carrier =
                            (t * freq * std::f32::consts::TAU + phase * 1.4 + offset).sin() * 0.5
                                + 0.5;
                        let h = env * energy * (0.35 + 0.65 * carrier) * max_h;
                        pts.push(Vector2 {
                            X: x + t * width,
                            Y: bottom - h - 0.5,
                        });
                    }
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    for pair in pts.windows(2) {
                        let [from, to] = [pair[0], pair[1]];
                        let tangent = (to.X - from.X) * 0.45;
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: Vector2 {
                                X: from.X + tangent,
                                Y: from.Y,
                            },
                            point2: Vector2 {
                                X: to.X - tangent,
                                Y: to.Y,
                            },
                            point3: to,
                        });
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                }
                let brush = canvas.gradient_between(
                    [x, 0.],
                    [x + width, 0.],
                    &[
                        (0., tint(0)),
                        (0.18, tint(alpha)),
                        (0.82, tint(alpha)),
                        (1., tint(0)),
                    ],
                )?;
                canvas.stroke_geometry(&shape, &brush, stroke_w);
            }
            canvas.unclip();
        }
        // Style 5: 悬浮音符 — 32 slender floating capsules levitating above the Dock rim
        5 => {
            canvas.clip([x, y, x + width, bottom]);
            let pad = 6. * scale;
            let inner_w = (width - 2. * pad).max(32.);
            let count = bars.len() as f32;
            let slot = inner_w / count;
            let gap = (slot * 0.46).max(2. * scale);
            let bar_w = (slot - gap).clamp(2.0 * scale, 4.6 * scale);
            let radius = bar_w * 0.5;
            let lift_base = 2.5 * scale;
            let travel = (height - lift_base - bar_w - 2. * scale).max(2.);
            for (i, &level) in bars.iter().enumerate() {
                if level <= 0.015 {
                    continue;
                }
                let cap_h = (bar_w + level * 6.5 * scale).min(height - lift_base - 1. * scale);
                let cy = bottom - lift_base - cap_h * 0.5 - level * travel * 0.62;
                let left = x + pad + i as f32 * slot + (slot - bar_w) * 0.5;
                let top = (cy - cap_h * 0.5).max(y + 1. * scale);
                let bot = (top + cap_h).min(bottom - 1.5 * scale);
                if bot <= top {
                    continue;
                }
                let alpha = (210. * (0.35 + 0.65 * level)).round().clamp(0., 255.) as u8;
                canvas.tile(
                    [left, top, left + bar_w, bot],
                    radius,
                    rgba_color(tint(alpha)),
                );
            }
            canvas.unclip();
        }
        // Style 6: 光轨流萤 — 14 luminous drifting firefly particles dancing with music energy
        6 => {
            canvas.clip([x, y, x + width, bottom]);
            let count = 14usize;
            for i in 0..count {
                let seed = i as f32;
                // Smooth continuous horizontal drift with edge fade-in/out.
                let speed = 0.08 + (i % 4) as f32 * 0.025;
                let dir = if i % 2 == 0 { 1. } else { -1. };
                let u = ((seed / count as f32) + dir * phase * speed / std::f32::consts::TAU)
                    .rem_euclid(1.);
                let edge = (std::f32::consts::PI * u).sin();
                let band = levels[(i * 3) % BANDS];
                let peak = peaks[(i * 3) % BANDS];
                let energy = (band * 0.7 + peak * 0.3).clamp(0., 1.);
                if energy <= 0.02 || edge <= 0.05 {
                    continue;
                }
                let halo_r = (3.4 + 4.4 * energy) * scale;
                let core_r = (1.1 + 1.1 * energy) * scale;
                let bob =
                    ((phase * (1.2 + (i % 3) as f32 * 0.35) + seed * 1.7).sin() * 0.5 + 0.5) * 0.35;
                let lift = (0.15 + energy * 0.65 + bob * energy).min(0.95);
                let cx = x + u * width;
                let min_cy = y + halo_r + 1. * scale;
                let max_cy = (bottom - core_r - 1.5 * scale).max(min_cy);
                let cy = (max_cy - lift * (max_cy - min_cy)).clamp(min_cy, max_cy);
                let halo_a = (125. * energy * edge).round().clamp(0., 255.) as u8;
                let core_a = (235. * (0.35 + 0.65 * energy) * edge)
                    .round()
                    .clamp(0., 255.) as u8;
                canvas.radial_glow(
                    [cx, cy],
                    halo_r * 1.35,
                    halo_r,
                    &[(0., tint(halo_a)), (0.5, tint(halo_a / 3)), (1., tint(0))],
                )?;
                canvas.tile(
                    [cx - core_r, cy - core_r, cx + core_r, cy + core_r],
                    core_r,
                    rgba_color(tint(core_a)),
                );
            }
            canvas.unclip();
        }
        // Style 7: 星环脉冲 — Concentric luminous ripple arcs radiating from center on the beat
        _ => {
            canvas.clip([x, y, x + width, bottom]);
            let avg = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
            let bass = avg(&levels[0..4]);
            let mid = avg(&levels[4..10]);
            let treble = avg(&levels[10..BANDS]);
            let total = (bass * 0.5 + mid * 0.35 + treble * 0.15).clamp(0., 1.);
            let cx = x + width * 0.5;
            if total > 0.02 {
                // Soft core glow at the center of the ripple.
                let core_a = (135. * total).round().clamp(0., 255.) as u8;
                canvas.radial_glow(
                    [cx, bottom],
                    width * (0.12 + 0.14 * bass),
                    (height * (0.42 + 0.48 * total)).min(height - 2. * scale),
                    &[(0., tint(core_a)), (0.55, tint(core_a / 3)), (1., tint(0))],
                )?;
            }
            let rings = 4usize;
            let segments = 32usize;
            for r in 0..rings {
                let progress = ((phase / std::f32::consts::TAU) * 1.15 + r as f32 / rings as f32)
                    .rem_euclid(1.);
                let band_e = match r {
                    0 => bass,
                    1 => mid,
                    2 => treble,
                    _ => total,
                };
                let energy = (band_e * 0.65 + total * 0.35).clamp(0., 1.);
                if energy <= 0.02 {
                    continue;
                }
                let rx = width * (0.08 + 0.42 * progress);
                let ry = (height * (0.28 + 0.72 * progress) * (0.55 + 0.55 * energy))
                    .min(height - 2. * scale);
                let fade = (1. - progress).powf(0.85) * (progress * 5.).min(1.);
                let alpha = (210. * fade * (0.35 + 0.65 * energy))
                    .round()
                    .clamp(0., 255.) as u8;
                if alpha < 4 {
                    continue;
                }
                let shape = canvas.geometry()?;
                unsafe {
                    let sink = shape.Open()?;
                    for s in 0..=segments {
                        let angle = std::f32::consts::PI * (s as f32 / segments as f32);
                        let px = cx - rx * angle.cos();
                        let py = bottom - ry * angle.sin();
                        let pt = Vector2 { X: px, Y: py };
                        if s == 0 {
                            sink.BeginFigure(pt, D2D1_FIGURE_BEGIN_HOLLOW);
                        } else {
                            sink.AddLine(pt);
                        }
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                }
                let brush = canvas.gradient_between(
                    [cx - rx, 0.],
                    [cx + rx, 0.],
                    &[
                        (0., tint(0)),
                        (0.2, tint(alpha)),
                        (0.8, tint(alpha)),
                        (1., tint(0)),
                    ],
                )?;
                let stroke_w = (1.6 - 0.7 * progress).max(0.8) * scale;
                canvas.stroke_geometry(&shape, &brush, stroke_w);
            }
            canvas.unclip();
        }
    }
    Ok(())
}
