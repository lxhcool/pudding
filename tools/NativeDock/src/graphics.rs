use std::mem::size_of;
use windows::{
    System::{DispatcherQueue, DispatcherQueueController},
    UI::{
        Color,
        Composition::{
            CompositionColorBrush, CompositionRoundedRectangleGeometry, Compositor,
            ContainerVisual, Desktop::DesktopWindowTarget,
        },
    },
    Win32::{
        Foundation::{E_INVALIDARG, HWND, POINT, RECT, SIZE},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dwm::{
                DWMWA_USE_HOSTBACKDROPBRUSH, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
            Imaging::*,
        },
        Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        System::WinRT::{
            Composition::ICompositorDesktopInterop, CreateDispatcherQueueController, DQTAT_COM_STA,
            DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
        },
        UI::{
            Controls::MARGINS,
            Shell::SHCreateMemStream,
            WindowsAndMessaging::{
                DI_NORMAL, DrawIconEx, HICON, ULW_ALPHA, UPDATELAYEREDWINDOWINFO,
                PW_RENDERFULLCONTENT, UpdateLayeredWindowIndirect,
            },
        },
    },
    core::{Interface, Result, w},
};
use windows_numerics::Vector2;

pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    data: Vec<u8>,
}

pub fn icon_pixels(icon: HICON, size: u32) -> Result<IconPixels> {
    let (factory, source) = icon_converter(icon)?;
    unsafe {
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let factor = f64::from(size) / f64::from(width.max(height).max(1));
        let width = (f64::from(width) * factor).round().max(1.) as u32;
        let height = (f64::from(height) * factor).round().max(1.) as u32;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&source, width, height, WICBitmapInterpolationModeFant)?;
        let pitch = width * 4;
        let mut data = vec![0; (pitch * height) as usize];
        scaler.CopyPixels(std::ptr::null(), pitch, &mut data)?;
        Ok(IconPixels { width, height, data })
    }
}

pub struct DockArtwork {
    levels: Vec<(u32, ID2D1Bitmap)>,
}

pub struct CroppedIcon {
    pub bitmap: ID2D1Bitmap,
    pub ink_area: f32,
}

pub struct Glass {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    rounded: CompositionRoundedRectangleGeometry,
    tint: CompositionColorBrush,
}

thread_local! {
    static COMPOSITION: std::cell::RefCell<Option<(Compositor, Option<DispatcherQueueController>)>> = const { std::cell::RefCell::new(None) };
}

fn compositor() -> Result<Compositor> {
    COMPOSITION.with(|state| {
        let mut state = state.borrow_mut();
        if let Some((compositor, _)) = state.as_ref() {
            return Ok(compositor.clone());
        }
        let queue = if DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            Some(unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_STA,
                })?
            })
        };
        let compositor = Compositor::new()?;
        *state = Some((compositor.clone(), queue));
        Ok(compositor)
    })
}

impl Glass {
    pub fn new(hwnd: HWND, width: i32, height: i32) -> Result<Self> {
        Self::styled(hwnd, width, height, 20., [24, 19, 27, 178])
    }

    pub fn styled(hwnd: HWND, width: i32, height: i32, radius: f32, rgba: [u8; 4]) -> Result<Self> {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let enabled = 1u32;
        // The compositor draws the blur behind our alpha-only foreground surface.
        unsafe {
            DwmExtendFrameIntoClientArea(hwnd, &margins)?;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&enabled as *const u32).cast(),
                4,
            )?;
        }
        let compositor = compositor()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };
        let root = compositor.CreateContainerVisual()?;
        let size = Vector2 {
            X: width as f32,
            Y: height as f32,
        };
        root.SetSize(size)?;
        let rounded = compositor.CreateRoundedRectangleGeometry()?;
        rounded.SetSize(size)?;
        rounded.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;
        root.SetClip(&compositor.CreateGeometricClipWithGeometry(&rounded)?)?;
        let glass = compositor.CreateSpriteVisual()?;
        glass.SetRelativeSizeAdjustment(Vector2 { X: 1., Y: 1. })?;
        glass.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
        root.Children()?.InsertAtBottom(&glass)?;
        let tint = compositor.CreateSpriteVisual()?;
        tint.SetRelativeSizeAdjustment(Vector2 { X: 1., Y: 1. })?;
        let [r, g, b, a] = rgba;
        let tint_brush = compositor.CreateColorBrushWithColor(Color {
            A: a,
            R: r,
            G: g,
            B: b,
        })?;
        tint.SetBrush(&tint_brush)?;
        root.Children()?.InsertAtTop(&tint)?;
        target.SetRoot(&root)?;
        Ok(Self {
            _target: target,
            root,
            rounded,
            tint: tint_brush,
        })
    }

    pub fn update(&self, width: i32, height: i32, radius: f32, rgba: [u8; 4]) -> Result<()> {
        let size = Vector2 {
            X: width as f32,
            Y: height as f32,
        };
        self.root.SetSize(size)?;
        self.rounded.SetSize(size)?;
        self.rounded.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;
        let [r, g, b, a] = rgba;
        self.tint.SetColor(Color {
            A: a,
            R: r,
            G: g,
            B: b,
        })
    }

    pub fn set_opacity(&self, opacity: f32) -> Result<()> {
        self.root.SetOpacity(opacity.clamp(0., 1.))
    }
}

fn image_converter(bytes: &[u8]) -> Result<(IWICImagingFactory, IWICFormatConverter)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::from_thread)?;
        let image = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?
            .GetFrame(0)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &image,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        Ok((factory, converter))
    }
}

fn icon_converter(icon: HICON) -> Result<(IWICImagingFactory, IWICFormatConverter)> {
    if icon.is_invalid() {
        return Err(E_INVALIDARG.into());
    }
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let image = factory.CreateBitmapFromHICON(icon)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &image,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        Ok((factory, converter))
    }
}

pub(crate) fn has_icon_artwork(icon: HICON) -> bool {
    icon_converter(icon).and_then(|(_, image)| icon_bounds(&image)).is_ok()
}

fn icon_bounds(converter: &IWICFormatConverter) -> Result<(WICRect, f32)> {
    let (mut width, mut height) = (0, 0);
    unsafe { converter.GetSize(&mut width, &mut height)? };
    let stride = width.checked_mul(4).ok_or(E_INVALIDARG)?;
    let len = stride.checked_mul(height).ok_or(E_INVALIDARG)?;
    let mut pixels = vec![0; len as usize];
    unsafe { converter.CopyPixels(std::ptr::null(), stride, &mut pixels)? };
    icon_ink(&pixels, width, height).ok_or(E_INVALIDARG.into())
}

fn icon_ink(pixels: &[u8], width: u32, height: u32) -> Option<(WICRect, f32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    let mut opacity = 0u64;
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let alpha = pixel[3];
        if alpha >= 24 {
            let x = (index % width as usize) as u32;
            let y = (index / width as usize) as u32;
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
            opacity += u64::from(alpha);
        }
    }
    if opacity == 0 {
        return None;
    }

    // Keep a source pixel around the artwork for its antialiased edges.
    let left = left.saturating_sub(1);
    let top = top.saturating_sub(1);
    let right = (right + 1).min(width);
    let bottom = (bottom + 1).min(height);
    Some((
        WICRect {
            X: left as i32,
            Y: top as i32,
            Width: (right - left) as i32,
            Height: (bottom - top) as i32,
        },
        opacity as f32 / 255.,
    ))
}

#[cfg(test)]
mod icon_tests {
    use super::icon_ink;

    #[test]
    fn icon_bounds_trim_invisible_margins_and_keep_antialiasing_room() {
        let mut pixels = [0; 8 * 8 * 4];
        pixels[3] = 8;
        assert!(icon_ink(&pixels, 8, 8).is_none());

        for y in 2..5 {
            for x in 3..6 {
                pixels[(y * 8 + x) * 4 + 3] = 255;
            }
        }
        let (bounds, area) = icon_ink(&pixels, 8, 8).unwrap();
        assert_eq!((bounds.X, bounds.Y, bounds.Width, bounds.Height), (2, 1, 5, 5));
        assert_eq!(area, 9.);
    }
}

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
}

impl Dib {
    fn new(width: i32, height: i32) -> Result<Self> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0) {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(dc);
                    return Err(error);
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            if previous.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                return Err(windows::core::Error::from_thread());
            }
            Ok(Self {
                dc,
                bitmap,
                previous,
                pixels: pixels.cast(),
            })
        }
    }

    fn show(
        &self,
        hwnd: HWND,
        origin: POINT,
        size: &SIZE,
        region: Option<&RECT>,
        alpha: u8,
    ) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let source = POINT::default();
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            pptDst: &origin,
            psize: size,
            hdcSrc: self.dc,
            pptSrc: &source,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: region.map_or(std::ptr::null(), std::ptr::from_ref),
            ..Default::default()
        };
        unsafe { UpdateLayeredWindowIndirect(hwnd, &info).ok() }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct LayerBuffer {
    dib: Dib,
    size: SIZE,
}

impl LayerBuffer {
    pub fn new((width, height): (i32, i32)) -> Result<Self> {
        Ok(Self {
            dib: Dib::new(width, height)?,
            size: SIZE {
                cx: width,
                cy: height,
            },
        })
    }

    pub fn size(&self) -> (i32, i32) {
        (self.size.cx, self.size.cy)
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        let len = self.size.cx as usize * self.size.cy as usize;
        // The top-down 32-bit DIB is owned exclusively by this buffer.
        unsafe { std::slice::from_raw_parts_mut(self.dib.pixels, len) }
    }

    pub fn copy_to(&self, bitmap: &ID2D1Bitmap) -> Result<()> {
        unsafe { bitmap.CopyFromMemory(None, self.dib.pixels.cast(), self.size.cx as u32 * 4) }
    }

    pub fn capture_client_corner(&mut self, hwnd: HWND) -> bool {
        self.pixels_mut().fill(0);
        let flags = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
        unsafe {
            let captured = PrintWindow(hwnd, self.dib.dc, flags).as_bool();
            let _ = GdiFlush();
            captured
        }
    }

    pub fn show(&self, hwnd: HWND, origin: POINT) -> Result<()> {
        self.dib.show(hwnd, origin, &self.size, None, 255)
    }
}

pub struct Drawing {
    factory: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round_stroke: ID2D1StrokeStyle,
    title: IDWriteTextFormat,
    label: IDWriteTextFormat,
    dib: Dib,
    size: SIZE,
    bounds: RECT,
}

pub fn draw_attention_dot(canvas: &Drawing, [x, y]: [f32; 2], radius: f32, rim: f32, light: bool) {
    let outline = if light {
        color(255, 241, 242, 248)
    } else {
        color(32, 20, 29, 245)
    };
    let outer = radius + rim;
    canvas.tile([x - outer, y - outer, x + outer, y + outer], outer, outline);
    canvas.tile(
        [x - radius, y - radius, x + radius, y + radius],
        radius,
        color(249, 75, 93, 255),
    );
}

impl Drawing {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        Self::with_alpha(width, height, true)
    }

    pub fn opaque(width: i32, height: i32) -> Result<Self> {
        Self::with_alpha(width, height, false)
    }

    fn with_alpha(width: i32, height: i32, alpha: bool) -> Result<Self> {
        let dib = Dib::new(width, height)?;
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: if alpha {
                        D2D1_ALPHA_MODE_PREMULTIPLIED
                    } else {
                        D2D1_ALPHA_MODE_IGNORE
                    },
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            let bounds = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            target.BindDC(dib.dc, &bounds)?;
            target.SetTextAntialiasMode(if alpha {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE
            });
            let brush = target.CreateSolidColorBrush(&color(255, 255, 255, 255), None)?;
            let round_stroke = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.,
                },
                None,
            )?;
            let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |size, weight| -> Result<IDWriteTextFormat> {
                let result = fonts.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                result.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(result)
            };
            let title = format(16., DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let label = format(12., DWRITE_FONT_WEIGHT_NORMAL)?;
            Ok(Self {
                factory,
                target,
                brush,
                round_stroke,
                title,
                label,
                dib,
                size: SIZE {
                    cx: width,
                    cy: height,
                },
                bounds,
            })
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) -> Result<()> {
        let dib = Dib::new(width, height)?;
        let bounds = RECT { left: 0, top: 0, right: width, bottom: height };
        unsafe { self.target.BindDC(dib.dc, &bounds)? };
        self.dib = dib;
        self.bounds = bounds;
        self.size = SIZE { cx: width, cy: height };
        Ok(())
    }

    pub fn begin(&mut self, region: Option<RECT>, fill: D2D1_COLOR_F) -> Result<()> {
        let bounds = region.unwrap_or(RECT {
            left: 0,
            top: 0,
            right: self.size.cx,
            bottom: self.size.cy,
        });
        unsafe {
            if self.bounds != bounds {
                self.target.BindDC(self.dib.dc, &bounds)?;
                self.bounds = bounds;
            }
            self.target.BeginDraw();
            self.target.Clear(Some(&fill));
        }
        Ok(())
    }

    pub fn tile(&self, bounds: [f32; 4], radius: f32, fill: D2D1_COLOR_F) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect(bounds),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&fill);
            self.target.FillRoundedRectangle(&rounded, &self.brush);
        }
    }

    pub fn line(&self, a: [f32; 2], b: [f32; 2], width: f32, stroke: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&stroke);
            self.target.DrawLine(
                Vector2 { X: a[0], Y: a[1] },
                Vector2 { X: b[0], Y: b[1] },
                &self.brush,
                width,
                Some(&self.round_stroke),
            );
        }
    }

    pub fn gradient(
        &self,
        top: f32,
        bottom: f32,
        stops: &[(f32, [u8; 4])],
    ) -> Result<ID2D1LinearGradientBrush> {
        self.gradient_between([0., top], [0., bottom], stops)
    }

    pub fn gradient_between(
        &self,
        start: [f32; 2],
        end: [f32; 2],
        stops: &[(f32, [u8; 4])],
    ) -> Result<ID2D1LinearGradientBrush> {
        let stops: Vec<_> = stops
            .iter()
            .map(|&(position, rgba)| D2D1_GRADIENT_STOP {
                position,
                color: rgba_color(rgba),
            })
            .collect();
        unsafe {
            let set = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            self.target.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 {
                        X: start[0],
                        Y: start[1],
                    },
                    endPoint: Vector2 {
                        X: end[0],
                        Y: end[1],
                    },
                },
                None,
                &set,
            )
        }
    }

    pub fn fill_gradient(&self, bounds: [f32; 4], radius: f32, brush: &ID2D1LinearGradientBrush) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect(bounds),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.target.FillRoundedRectangle(&rounded, brush);
        }
    }

    pub fn outline(
        &self,
        bounds: [f32; 4],
        radius: f32,
        width: f32,
        brush: &ID2D1LinearGradientBrush,
    ) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect(bounds),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.target
                .DrawRoundedRectangle(&rounded, brush, width, None)
        };
    }

    pub fn stroke(&self, bounds: [f32; 4], radius: f32, width: f32, color: D2D1_COLOR_F) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect(bounds),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&color);
            self.target
                .DrawRoundedRectangle(&rounded, &self.brush, width, None);
        }
    }

    pub fn geometry(&self) -> Result<ID2D1PathGeometry> {
        unsafe { self.factory.CreatePathGeometry() }
    }

    pub fn draw_geometry(
        &self,
        shape: &ID2D1PathGeometry,
        color: D2D1_COLOR_F,
        stroke: f32,
        offset: [f32; 2],
        scale: f32,
    ) {
        use windows_numerics::Matrix3x2;
        unsafe {
            self.brush.SetColor(&color);
            let transform = Matrix3x2 {
                M11: scale,
                M22: scale,
                M31: offset[0],
                M32: offset[1],
                ..Default::default()
            };
            self.target.SetTransform(&transform);
            if stroke == 0. {
                self.target.FillGeometry(shape, &self.brush, None);
            } else {
                self.target
                    .DrawGeometry(shape, &self.brush, stroke / scale, &self.round_stroke);
            }
            self.target.SetTransform(&Matrix3x2 {
                M11: 1.,
                M22: 1.,
                ..Default::default()
            });
        }
    }

    pub fn fill_geometry(&self, shape: &ID2D1PathGeometry, brush: &ID2D1LinearGradientBrush) {
        unsafe { self.target.FillGeometry(shape, brush, None) };
    }

    pub fn stroke_geometry(
        &self,
        shape: &ID2D1PathGeometry,
        brush: &ID2D1LinearGradientBrush,
        width: f32,
    ) {
        unsafe {
            self.target
                .DrawGeometry(shape, brush, width, &self.round_stroke);
        }
    }

    pub fn radial_glow(
        &self,
        center: [f32; 2],
        rx: f32,
        ry: f32,
        stops: &[(f32, [u8; 4])],
    ) -> Result<()> {
        let stops: Vec<_> = stops
            .iter()
            .map(|&(position, rgba)| D2D1_GRADIENT_STOP {
                position,
                color: rgba_color(rgba),
            })
            .collect();
        unsafe {
            let set = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.target.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: Vector2 {
                        X: center[0],
                        Y: center[1],
                    },
                    gradientOriginOffset: Vector2 { X: 0., Y: 0. },
                    radiusX: rx,
                    radiusY: ry,
                },
                None,
                &set,
            )?;
            self.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 {
                        X: center[0],
                        Y: center[1],
                    },
                    radiusX: rx,
                    radiusY: ry,
                },
                &brush,
            );
        }
        Ok(())
    }

    pub fn formatted_text(
        &self,
        text: &[u16],
        bounds: [f32; 4],
        fill: D2D1_COLOR_F,
        font: &IDWriteTextFormat,
    ) {
        unsafe {
            self.brush.SetColor(&fill);
            self.target.DrawText(
                text,
                font,
                &rect(bounds),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn text_layout(&self, point: [f32; 2], layout: &IDWriteTextLayout, fill: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&fill);
            self.target.DrawTextLayout(
                Vector2 {
                    X: point[0],
                    Y: point[1],
                },
                layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    pub fn pudding_bitmap(&self) -> Result<ID2D1Bitmap> {
        self.bitmap_from_bytes(include_bytes!("../../../assets/Pudding.png"))
    }

    pub fn bitmap_from_bytes(&self, bytes: &[u8]) -> Result<ID2D1Bitmap> {
        self.bitmap_and_accent(bytes).map(|(bmp, _)| bmp)
    }

    pub fn bitmap_and_accent(&self, bytes: &[u8]) -> Result<(ID2D1Bitmap, Option<[u8; 3]>)> {
        unsafe {
            let (factory, converter) = image_converter(bytes)?;
            let bmp = self.target.CreateBitmapFromWicBitmap(&converter, None)?;
            let accent = (|| -> Result<Option<[u8; 3]>> {
                let scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(&converter, 16, 16, WICBitmapInterpolationModeLinear)?;
                let mut buf = [0u8; 16 * 16 * 4];
                scaler.CopyPixels(std::ptr::null(), 16 * 4, &mut buf)?;
                let (mut sr, mut sg, mut sb, mut sw) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for px in buf.chunks_exact(4) {
                    let (b, g, r, a) = (px[0] as f32, px[1] as f32, px[2] as f32, px[3] as f32);
                    if a < 128. {
                        continue;
                    }
                    let max = r.max(g).max(b);
                    let min = r.min(g).min(b);
                    let sat = if max > 1. { (max - min) / max } else { 0. };
                    let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.;
                    let lum_w = (1. - (lum - 0.55).abs() * 1.4).max(0.15);
                    let weight = (sat * sat + 0.08) * lum_w;
                    sr += r * weight;
                    sg += g * weight;
                    sb += b * weight;
                    sw += weight;
                }
                if sw <= 0.01 {
                    return Ok(None);
                }
                Ok(Some([
                    (sr / sw).clamp(0., 255.) as u8,
                    (sg / sw).clamp(0., 255.) as u8,
                    (sb / sw).clamp(0., 255.) as u8,
                ]))
            })()
            .ok()
            .flatten();
            Ok((bmp, accent))
        }
    }

    pub fn cropped_icon_bitmap(&self, icon: HICON) -> Result<CroppedIcon> {
        let (factory, converter) = icon_converter(icon)?;
        let (bounds, ink_area) = icon_bounds(&converter)?;
        let bitmap = unsafe {
            let clipper = factory.CreateBitmapClipper()?;
            clipper.Initialize(&converter, &bounds)?;
            self.target.CreateBitmapFromWicBitmap(&clipper, None)?
        };
        Ok(CroppedIcon { bitmap, ink_area })
    }

    pub fn icon_pixels_bitmap(&self, pixels: &IconPixels) -> Result<ID2D1Bitmap> {
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
        };
        unsafe {
            self.target.CreateBitmap(
                D2D_SIZE_U { width: pixels.width, height: pixels.height },
                Some(pixels.data.as_ptr().cast()), pixels.width * 4, &properties,
            )
        }
    }

    pub fn bitmap_from_icon(&self, icon: HICON) -> Result<ID2D1Bitmap> {
        let (_, converter) = icon_converter(icon)?;
        unsafe { self.target.CreateBitmapFromWicBitmap(&converter, None) }
    }

    pub fn dock_artwork(&self, icon: HICON) -> Result<DockArtwork> {
        let (factory, source) = icon_converter(icon)?;
        self.filtered_artwork(&factory, &source)
    }

    pub fn dock_brand(&self) -> Result<DockArtwork> {
        let (factory, source) = image_converter(include_bytes!("../../../assets/Pudding.png"))?;
        self.filtered_artwork(&factory, &source)
    }

    fn filtered_artwork(&self, factory: &IWICImagingFactory, source: &IWICFormatConverter) -> Result<DockArtwork> {
        unsafe {
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height)?;
            let longest = width.max(height);
            let original = self.target.CreateBitmapFromWicBitmap(source, None)?;
            let mut levels = Vec::new();
            // Cache area-filtered sizes once. During hover and resizing, use the closest
            // larger bitmap to stay near 1:1 sampling without doing WIC work on each frame.
            for size in [12, 16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 84, 96, 112, 128, 160, 192] {
                if size >= longest {
                    break;
                }
                let factor = f64::from(size) / f64::from(longest);
                let dimension = |pixels| (f64::from(pixels) * factor).round().max(1.) as u32;
                let filtered = factory.CreateBitmapScaler().and_then(|scaler| {
                    scaler.Initialize(source, dimension(width), dimension(height), WICBitmapInterpolationModeFant)?;
                    self.target.CreateBitmapFromWicBitmap(&scaler, None)
                });
                if let Ok(bitmap) = filtered {
                    levels.push((size, bitmap));
                }
            }
            levels.push((longest, original));
            Ok(DockArtwork { levels })
        }
    }

    pub fn draw_dock_artwork(&self, artwork: &DockArtwork, x: f32, y: f32, size: f32) {
        let index = artwork.levels.partition_point(|(pixels, _)| *pixels < size.round() as u32);
        let (_, bitmap) = &artwork.levels[index.min(artwork.levels.len() - 1)];
        let source = unsafe { bitmap.GetPixelSize() };
        let scale = size.round() / source.width.max(source.height) as f32;
        let width = (source.width as f32 * scale).round();
        let height = (source.height as f32 * scale).round();
        let left = (x + (size - width) / 2.).round();
        let top = (y + (size - height) / 2.).round();
        self.bitmap(bitmap, [left, top, left + width, top + height]);
    }

    pub fn bitmap(&self, bitmap: &ID2D1Bitmap, bounds: [f32; 4]) {
        unsafe {
            self.target.DrawBitmap(
                bitmap,
                Some(&rect(bounds)),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub fn empty_alpha_bitmap(&self, (width, height): (i32, i32)) -> Result<ID2D1Bitmap> {
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
        };
        unsafe {
            self.target.CreateBitmap(
                D2D_SIZE_U {
                    width: width as u32,
                    height: height as u32,
                },
                None,
                0,
                &properties,
            )
        }
    }

    pub fn rounded_bitmap(&self, bitmap: &ID2D1Bitmap, bounds: [f32; 4], radius: f32) {
        use windows_numerics::Matrix3x2;
        let size = unsafe { bitmap.GetSize() };
        let sx = (bounds[2] - bounds[0]) / size.width.max(1.);
        let sy = (bounds[3] - bounds[1]) / size.height.max(1.);
        let props = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let brush_props = D2D1_BRUSH_PROPERTIES {
            opacity: 1.,
            transform: Matrix3x2 {
                M11: sx,
                M22: sy,
                M31: bounds[0],
                M32: bounds[1],
                ..Default::default()
            },
        };
        if let Ok(brush) = unsafe {
            self.target
                .CreateBitmapBrush(Some(bitmap), Some(&props), Some(&brush_props))
        } {
            let rounded = D2D1_ROUNDED_RECT {
                rect: rect(bounds),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                self.target.FillRoundedRectangle(&rounded, &brush);
            }
        } else {
            self.bitmap(bitmap, bounds);
        }
    }

    pub fn text(&self, text: &[u16], bounds: [f32; 4], fill: D2D1_COLOR_F, small: bool) {
        self.formatted_text(
            text,
            bounds,
            fill,
            if small { &self.label } else { &self.title },
        );
    }

    pub fn finish(&self) -> Result<()> {
        unsafe { self.target.EndDraw(None, None) }
    }

    pub fn clip(&self, bounds: [f32; 4]) {
        unsafe {
            self.target
                .PushAxisAlignedClip(&rect(bounds), D2D1_ANTIALIAS_MODE_ALIASED)
        };
    }

    pub fn unclip(&self) {
        unsafe { self.target.PopAxisAlignedClip() };
    }

    pub fn icon(&self, icon: HICON, left: i32, top: i32, size: i32) {
        if !icon.is_invalid() {
            let _ =
                unsafe { DrawIconEx(self.dib.dc, left, top, icon, size, size, 0, None, DI_NORMAL) };
        }
    }

    // Test previews read the application-owned top-down DIB, never the desktop.
    pub fn preview_bmp(&self,path:&std::path::Path)->std::io::Result<()> {
        use std::io::Write;
        let mut f=std::fs::File::create(path)?;
        let (w,h)=(self.size.cx,self.size.cy);
        let bytes=(w as usize)*(h as usize)*4;
        f.write_all(b"BM")?;
        for n in [54+bytes as i32,0,54,40,w,-h,0x00200001,0,bytes as i32,0,0,0,0] {f.write_all(&n.to_le_bytes())?;}
        unsafe {let _=GdiFlush();f.write_all(std::slice::from_raw_parts(self.dib.pixels.cast(),bytes))}
    }

    pub fn blit(&self, target: HDC, area: RECT) -> Result<()> {
        unsafe {
            BitBlt(
                target,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                Some(self.dib.dc),
                area.left,
                area.top,
                SRCCOPY,
            )
        }
    }

    pub fn radial(
        &self,
        center: [f32; 2],
        radius: [f32; 2],
        offset: [f32; 2],
        stops: &[(f32, [u8; 4])],
    ) -> Result<()> {
        let stops: Vec<_> = stops
            .iter()
            .map(|&(position, rgba)| D2D1_GRADIENT_STOP {
                position,
                color: rgba_color(rgba),
            })
            .collect();
        unsafe {
            let set = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let center = Vector2 {
                X: center[0],
                Y: center[1],
            };
            let brush = self.target.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center,
                    gradientOriginOffset: Vector2 {
                        X: offset[0],
                        Y: offset[1],
                    },
                    radiusX: radius[0],
                    radiusY: radius[1],
                },
                None,
                &set,
            )?;
            self.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: radius[0],
                    radiusY: radius[1],
                },
                &brush,
            );
        }
        Ok(())
    }

    pub fn show(&self, hwnd: HWND, origin: POINT, region: Option<&RECT>) -> Result<()> {
        self.show_alpha(hwnd, origin, region, 255)
    }

    pub fn show_alpha(
        &self,
        hwnd: HWND,
        origin: POINT,
        region: Option<&RECT>,
        alpha: u8,
    ) -> Result<()> {
        self.dib.show(hwnd, origin, &self.size, region, alpha)
    }
}

pub fn color(r: u8, g: u8, b: u8, a: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: a as f32 / 255.,
    }
}

pub fn rgba_color([r, g, b, a]: [u8; 4]) -> D2D1_COLOR_F {
    color(r, g, b, a)
}

fn rect([left, top, right, bottom]: [f32; 4]) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
