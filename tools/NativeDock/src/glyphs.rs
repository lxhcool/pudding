use crate::graphics::Drawing;
use svgtypes::{PathParser, PathSegment::*};
use windows::{
    Win32::{
        Foundation::E_INVALIDARG,
        Graphics::Direct2D::{Common::*, *},
    },
    core::{Error, Result},
};
use windows_numerics::Vector2;

pub const INPUT_UNAVAILABLE: &str = "M 3,5 H 21 Q 23,5 23,7 V 17 Q 23,19 21,19 H 3 Q 1,19 1,17 V 7 Q 1,5 3,5 Z M 3,6.7 H 21 Q 21.3,6.7 21.3,7 V 17 Q 21.3,17.3 21,17.3 H 3 Q 2.7,17.3 2.7,17 V 7 Q 2.7,6.7 3,6.7 Z M 5,9 H 7 V 11 H 5 Z M 9,9 H 11 V 11 H 9 Z M 13,9 H 15 V 11 H 13 Z M 17,9 H 19 V 11 H 17 Z M 5,13 H 7 V 15 H 5 Z M 9,13 H 19 V 15 H 9 Z";
pub const WIFI: &str =
    "M 2,8 C 7,3 17,3 22,8 M 5,12 C 9,8 15,8 19,12 M 8,16 C 10,14 14,14 16,16 M 11.8,19 H 12.2";
pub const WIRED: &str = "M 14,4 H 4 A 2,2 0 0 0 2,6 V 15 A 2,2 0 0 0 4,17 H 14 M 9,17 V 21 M 5,21 H 13 M 17,4 H 22 V 9 H 17 Z M 19.5,9 V 18 A 3,3 0 0 1 16.5,21";
pub const OFFLINE: &str = "M 12,2 A 10,10 0 1 0 12,22 A 10,10 0 1 0 12,2 Z M 2,12 H 22 M 12,2 C 6,7 6,17 12,22 M 12,2 C 18,7 18,17 12,22";
const SPEAKER: &str = "M 3,9 H 7 L 12,5 V 19 L 7,15 H 3 Z";
pub const SEARCH: &str = "M 10.5,4 A 6.5,6.5 0 1 0 10.5,17 A 6.5,6.5 0 1 0 10.5,4 M 15.3,15.3 L 20,20";
pub const BELL: &str = "M 3,11 C 4,10 4.6,8.6 4.6,6.8 A 3.4,3.4 0 1 1 11.4,6.8 C 11.4,8.6 12,10 13,11 L 3,11 Z M 6.5,13.3 C 6.9,14.6 9.1,14.6 9.5,13.3";
pub const NOTE: &str = "M 9,18 V 6 L 20,3 V 15 M 9,18 C 9,22 3,22 3,19 C 3,16 9,15 9,18 M 20,15 C 20,19 14,19 14,16 C 14,13 20,12 20,15";
pub const PLAY: &str = "M 8,4 L 20,12 L 8,20 Z";
pub const PAUSE: &str = "M 7,4 H 10 V 20 H 7 Z M 14,4 H 17 V 20 H 14 Z";
pub const PREVIOUS: &str = "M 4,5 H 6 V 19 H 4 Z M 19,5 L 8,12 L 19,19 Z";
pub const NEXT: &str = "M 20,5 H 18 V 19 H 20 Z M 5,5 L 16,12 L 5,19 Z";

pub struct Glyph {
    path: ID2D1PathGeometry,
    bounds: D2D_RECT_F,
}

impl Glyph {
    pub fn from_dock_resource(drawing: &Drawing, name: &str) -> Result<Self> {
        let resources = include_str!("../../../DockMenuIcons.cs");
        let marker = format!("Geometry {name} = Parse(");
        let tail = resources
            .split_once(&marker)
            .map(|(_, tail)| tail)
            .ok_or_else(|| Error::new(E_INVALIDARG, format!("Missing Dock glyph {name}")))?;
        let path = if let Some(raw) = tail.strip_prefix("\"\"\"") {
            raw.split_once("\"\"\"").map(|(path, _)| path)
        } else {
            tail.strip_prefix('"')
                .and_then(|text| text.split_once('"').map(|(path, _)| path))
        }
        .ok_or_else(|| Error::new(E_INVALIDARG, format!("Invalid Dock glyph {name}")))?;
        Self::new(drawing, path.trim())
    }

    pub fn new(drawing: &Drawing, data: &str) -> Result<Self> {
        let path = drawing.geometry()?;
        let sink = unsafe { path.Open()? };
        let mut open = false;
        let mut position = (0., 0.);
        for segment in PathParser::from(data) {
            let segment = segment.map_err(|e| Error::new(E_INVALIDARG, e.to_string()))?;
            unsafe {
                match segment {
                    MoveTo { abs: true, x, y } => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        position = (x, y);
                        sink.BeginFigure(point(x, y), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    LineTo { abs: true, x, y } => {
                        position = (x, y);
                        sink.AddLine(point(x, y));
                    }
                    HorizontalLineTo { abs: true, x } => {
                        position.0 = x;
                        sink.AddLine(point(position.0, position.1));
                    }
                    VerticalLineTo { abs: true, y } => {
                        position.1 = y;
                        sink.AddLine(point(position.0, position.1));
                    }
                    CurveTo {
                        abs: true,
                        x1,
                        y1,
                        x2,
                        y2,
                        x,
                        y,
                    } => {
                        position = (x, y);
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: point(x1, y1),
                            point2: point(x2, y2),
                            point3: point(x, y),
                        });
                    }
                    Quadratic {
                        abs: true,
                        x1,
                        y1,
                        x,
                        y,
                    } => {
                        position = (x, y);
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: point(x1, y1),
                            point2: point(x, y),
                        });
                    }
                    EllipticalArc {
                        abs: true,
                        rx,
                        ry,
                        x_axis_rotation,
                        large_arc,
                        sweep,
                        x,
                        y,
                    } => {
                        position = (x, y);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: point(x, y),
                            size: D2D_SIZE_F {
                                width: rx as f32,
                                height: ry as f32,
                            },
                            rotationAngle: x_axis_rotation as f32,
                            sweepDirection: if sweep {
                                D2D1_SWEEP_DIRECTION_CLOCKWISE
                            } else {
                                D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                            },
                            arcSize: if large_arc {
                                D2D1_ARC_SIZE_LARGE
                            } else {
                                D2D1_ARC_SIZE_SMALL
                            },
                        });
                    }
                    ClosePath { .. } => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                    _ => {
                        return Err(Error::new(
                            E_INVALIDARG,
                            "Unsupported Dock glyph path command",
                        ));
                    }
                }
            }
        }
        if open {
            unsafe { sink.EndFigure(D2D1_FIGURE_END_OPEN) };
        }
        unsafe { sink.Close()? };
        let bounds = unsafe { path.GetBounds(None)? };
        Ok(Self { path, bounds })
    }

    pub fn volume(drawing: &Drawing, muted: bool) -> Result<Self> {
        let waves = if muted {
            " M 16,9 L 22,15 M 22,9 L 16,15"
        } else {
            " M 15,8 C 17,10 17,14 15,16 M 18,5 C 22,9 22,15 18,19"
        };
        Self::new(drawing, &format!("{SPEAKER}{waves}"))
    }

    pub fn draw(
        &self,
        drawing: &Drawing,
        center: [f32; 2],
        size: f32,
        color: D2D1_COLOR_F,
        stroke: f32,
    ) {
        let bounds = self.bounds;
        let scale = size / (bounds.right - bounds.left).max(bounds.bottom - bounds.top);
        let offset = [
            center[0] - scale * (bounds.left + bounds.right) / 2.,
            center[1] - scale * (bounds.top + bounds.bottom) / 2.,
        ];
        drawing.draw_geometry(&self.path, color, stroke, offset, scale);
    }
}

fn point(x: f64, y: f64) -> Vector2 {
    Vector2 {
        X: x as f32,
        Y: y as f32,
    }
}
