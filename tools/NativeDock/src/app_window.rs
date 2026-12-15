mod view;
use crate::desktop_clock::layout::{Corner, Grid, Widget, Layout as DesktopLayout};
use crate::workspace::backup::design::{Command as DesignCommand,Design};
pub(crate) use view::lighting_surfaces;

use crate::{
    app_runtime::Feature,
    appearance::{App, Controls, Season, Settings},
    desktop::Window,
    quick_controls::Panel,
    shell::{self, Icon, pin_catalog::PinCatalog},
};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE},
            Gdi::*,
        },
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetCapture, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE,
                TRACKMOUSEEVENT, TrackMouseEvent, VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("PuddingNativeMainWindow");
const UPDATED: u32 = WM_APP + 211;
const SEARCH_CHANGED: u32 = WM_APP + 212;
pub const CLOSED: u32 = WM_APP + 213;
const MIN_WIDTH: f32 = 820.;
const MIN_HEIGHT: f32 = 640.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Modules,
    Tools,
    Appearance,
    Pins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppGroup {
    All,
    Installed,
    System,
}

impl AppGroup {
    fn includes(self, catalog: &PinCatalog, app: &App) -> bool {
        self == Self::All || (self == Self::System) == catalog.is_system(app)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Tool(crate::workspace::Tool),
    Reorder(usize),
    CheckUpdates,
    InstallUpdate,
    Navigate(Feature),
    Section(Section),
    Dock,
    LightingEnabled,
    SelectCard(Widget),
    Place(Widget),
    Design(DesignCommand),
    CancelDesign,
    ToggleCard(Widget),
    LayoutMode(bool),
    Corner(Corner),
    Density(u8),
    Resize(Widget),
    SizeStep(i8),
    Template(u8),
    ResetGrid,
    ToggleLayout,
    Taskbar,
    Bell,
    Startup,
    Theme(u8),
    DockSeason(Season),
    WaveStyle(u8),
    WaveColorFromCover,
    Exit,
    Close,
    Minimize,
    Maximize,
    Slider(usize),
    Reset,
    Pinned(usize),
    QuickRemove(usize),
    Available(usize),
    AppGroup(AppGroup),
    PinScroll,
    Remove,
    Move(isize),
    ClearSearch,
    RefreshLight,
}

#[derive(Clone, Copy)]
struct Area {
    hit: Hit,
    rect: [f32; 4],
    enabled: bool,
}

pub enum Action {
    Tool(crate::workspace::Tool),
    CheckUpdates,
    InstallUpdate,
    WidgetLayout(DesktopLayout),
    Design(DesignCommand),
    Exit,
    Close,
    Dock,
    LightingEnabled,
    Taskbar,
    Bell,
    Startup,
    Theme(u8),
    DockSeason(Season),
    WaveStyle(u8),
    WaveColorFromCover,
    Appearance(Controls, bool),
    Pins(Vec<App>),
}

pub struct Model<'a> {
    pub info:&'a crate::workspace::info::Info,
    pub track:Option<&'a crate::media_control::Track>,
    pub scene:u8,
    pub update: &'a crate::updates::Updater,
    pub settings: &'a Settings,
    pub enabled: bool,
    pub taskbar: bool,
    pub startup: bool,
    pub light: bool,
    pub saved: Option<(&'static str, bool)>,
}

#[derive(Clone, Copy)]
struct WidgetDrag {
    kind: Widget,
    resize: bool,
    gallery: bool,
    start: [f32; 2],
    point: [f32; 2],
    moving: bool,
}
impl WidgetDrag {
    fn update(&mut self,x:f32,y:f32) {
        self.point = [x,y];
        self.moving |= (x-self.start[0]).abs().max((y-self.start[1]).abs()) >= 3.;
    }
    // Paint and commit the same candidate. A rejected candidate never changes preferences.
    fn proposal(self,mut layout:DesktopLayout,display:crate::desktop_clock::layout::Display,
        stage:[f32;4]) -> Option<(DesktopLayout,Grid,bool)> {
        if !self.moving { return None; }
        let corner = Corner::at(stage,self.point)?;
        let scale = (stage[2]-stage[0])/(display.1.right-display.1.left).max(1) as f32;
        let pointer=[(self.point[0]-stage[0])/scale,(self.point[1]-stage[1])/scale];
        if !layout.arrangement.custom {
            layout.drop_fixed(self.kind,corner,pointer,display);
        }
        if self.gallery && !layout.get(self.kind).enabled {
            let mut config=layout.get(self.kind);
            config.enabled=true;
            layout.change(self.kind,config);
        }
        let mut grid=layout.arrange(display);
        if !layout.arrangement.custom { return Some((layout,grid,true)); }
        let [a,b,c,d]=grid.get(self.kind)?;
        let (dx,dy) = if self.gallery {
            (pointer[0]-(a+c)*0.5,pointer[1]-(b+d)*0.5)
        } else {
            ((self.point[0]-self.start[0])/scale,(self.point[1]-self.start[1])/scale)
        };
        let ok=grid.edit(self.kind,dx/grid.space.dpi,dy/grid.space.dpi,self.resize);
        if ok { layout.remember(&grid); }
        Some((layout,grid,ok))
    }
}

struct State {
    recording:bool,
    feature: Feature,
    section: Section,
    hover: Option<Hit>,
    focus: Option<Hit>,
    pressed: Option<Hit>,
    slide: Option<(usize, Controls)>,
    layout_open: bool,
    selected_card:Widget,
    pending:Option<Design>,
    widget_drag: Option<WidgetDrag>,
    widget_tick: Option<u16>,
    preview_x: f32,
    pinned: Option<String>,
    pinned_offset: usize,
    available_offset: usize,
    pin_scroll_drag: Option<f32>,
    scroll: f32,
    query: String,
    group: AppGroup,
    pinned_indices: Vec<usize>,
    match_indices: Vec<usize>,
    catalog: PinCatalog,
}

struct SendIcon(usize);

impl SendIcon {
    fn from_icon(icon: Icon) -> Self {
        let raw = icon.0.0 as usize;
        std::mem::forget(icon);
        Self(raw)
    }

    fn into_icon(self) -> Icon {
        let raw = self.0;
        std::mem::forget(self);
        Icon(HICON(raw as *mut _))
    }
}

impl Drop for SendIcon {
    fn drop(&mut self) {
        if self.0 != 0 {
            let _ = unsafe { DestroyIcon(HICON(self.0 as *mut _)) };
        }
    }
}

pub struct AppWindow {
    window: Window,
    _icon: Icon,
    edit: Window,
    edit_font: Option<(f32, HFONT)>,
    instance: HINSTANCE,
    frame: Option<view::Frame>,
    state: State,
    areas: Vec<Area>,
    icons: HashMap<String, Option<Icon>>,
    icon_tx: Option<mpsc::Sender<(String, String, Option<String>)>>,
    icon_rx: Option<mpsc::Receiver<(String, Option<SendIcon>)>>,
    icon_pending: HashSet<String>,
    catalog_job: Option<Receiver<PinCatalog>>,
    lighting: Option<Panel>,
    light_layout: Option<([f32; 4], f32, bool)>,
    light_status: Option<(Option<bool>, Option<u32>, Option<u32>, Option<u32>, String)>,
    paint_pending: bool,
}

impl AppWindow {
    pub fn open(
        instance: HINSTANCE,
        feature: Feature,
        work: RECT,
        scale: f32,
        light: bool,
    ) -> Result<Self> {
        let icon = shell::pudding_icon((32. * scale).round() as i32)?;
        unsafe {
            if RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: icon.0,
                ..Default::default()
            }) == 0
                && windows::Win32::Foundation::GetLastError()
                    != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS
            {
                return Err(Error::from_thread());
            }
        }
        let (width, height) = (
            ((960. * scale).round() as i32).min(work.right - work.left),
            ((720. * scale).round() as i32).min(work.bottom - work.top),
        );
        let window = Window(unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                CLASS,
                w!("Pudding"),
                WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                None,
                None,
                Some(instance),
                None,
            )?
        });
        let edit = Window(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Edit"),
                w!(""),
                WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                20,
                20,
                Some(window.0),
                Some(HMENU(100usize as *mut _)),
                Some(instance),
                None,
            )?
        });
        unsafe {
            let _ = SendMessageW(edit.0, 0x00c5, Some(WPARAM(128)), Some(LPARAM(0)));
            let _ = SendMessageW(
                edit.0,
                0x1501,
                Some(WPARAM(0)),
                Some(LPARAM(w!("搜索可添加的应用…").as_ptr() as isize)),
            );
            let _ = SendMessageW(
                window.0,
                WM_SETICON,
                Some(WPARAM(1)),
                Some(LPARAM(icon.0.0 as isize)),
            );
            let _ = SendMessageW(
                window.0,
                WM_SETICON,
                Some(WPARAM(0)),
                Some(LPARAM(icon.0.0 as isize)),
            );
        }
        crate::desktop::set_u32(window.0, DWMWA_WINDOW_CORNER_PREFERENCE, 2);
        let mut app = Self {
            window,
            _icon: icon,
            edit,
            edit_font: None,
            instance,
            frame: None,
            areas: Vec::new(),
            state: State {
                recording:false,
                feature,
                section: Section::General,
                hover: None,
                focus: None,
                pressed: None,
                slide: None,
                layout_open: false,
                selected_card:Widget::Clock,
                pending:None,
                widget_drag: None,
                widget_tick: None,
                preview_x: f32::INFINITY,
                pinned: None,
                pinned_offset: 0,
                available_offset: 0,
                pin_scroll_drag: None,
                scroll: 0.,
                query: String::new(),
                group: AppGroup::All,
                pinned_indices: Vec::new(),
                match_indices: Vec::new(),
                catalog: PinCatalog::default(),
            },
            icons: HashMap::new(),
            icon_tx: None,
            icon_rx: None,
            icon_pending: HashSet::new(),
            catalog_job: None,
            lighting: None,
            light_layout: None,
            light_status: None,
            paint_pending: false,
        };
        app.set_theme(light);
        app.raise();
        Ok(app)
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }
    pub fn feature(&self) -> Feature {
        self.state.feature
    }
    pub fn section(&self) -> Section {
        self.state.section
    }
    pub fn adjusting_appearance(&self) -> bool {
        self.state.slide.is_some()
    }
    pub fn catalog_count(&self) -> usize {
        self.state.catalog.apps.len()
    }

    pub fn set_theme(&mut self, light: bool) {
        unsafe {
            let _ = SetWindowLongPtrW(self.hwnd(), GWLP_USERDATA, isize::from(light));
        }
        crate::desktop::set_u32(
            self.hwnd(),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            u32::from(!light),
        );
    }

    pub fn raise(&mut self) {
        unsafe {
            let hwnd = self.hwnd();
            let _ = ShowWindow(
                hwnd,
                if IsIconic(hwnd).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            let _ = SetForegroundWindow(hwnd);
        }
        self.invalidate();
    }

    pub fn capture(&mut self,model:&Model<'_>,path:&std::path::Path)->Result<()> {
        self.repaint(model)?;
        if let Some(frame)=&self.frame {frame.canvas.preview_bmp(path).map_err(Error::from)?;}
        Ok(())
    }
    pub fn section_open(&mut self,section:Section){self.navigate(Feature::Dock);self.state.section=section;self.reset_page();}
    pub fn navigate(&mut self, feature: Feature) {
        if self.state.feature == feature {
            return;
        }
        self.state.feature = feature;
        self.state.section = Section::General;
        self.reset_page();
    }

    fn reset_page(&mut self) {
        self.state.recording=false;
        self.state.pending=None;
        self.state.layout_open=false;
        self.state.widget_drag = None;
        self.state.hover = None;
        self.state.pressed = None;
        self.state.focus = None;
        self.state.scroll = 0.;
        self.state.preview_x = f32::INFINITY;
        if self.state.feature != Feature::Lighting {
            self.lighting = None;
            self.light_layout = None;
        }
        self.invalidate();
    }

    pub fn lighting_hwnd(&self) -> Option<HWND> {
        self.lighting.as_ref().map(Panel::hwnd)
    }

    pub fn pending_design(&mut self)->&mut Option<Design>{ &mut self.state.pending }
    pub fn invalidate(&mut self) {
        if !self.paint_pending {
            self.paint_pending =
                unsafe { InvalidateRect(Some(self.hwnd()), None, false).as_bool() };
        }
    }

    fn bounds(&self) -> Result<(RECT, f32)> {
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(self.hwnd(), &mut rect)?;
        }
        Ok((rect, dpi(self.hwnd())))
    }

    pub fn sync(&mut self, model: &Model<'_>) {
        if self.state.feature == Feature::Lighting && !model.settings.preferences.lighting_enabled {
            self.navigate(Feature::Home);
        }
        self.set_theme(model.light);
        if model.enabled && self.state.feature == Feature::Dock && self.state.section == Section::Pins
            && self.state.catalog.apps.is_empty() {
            self.scan_catalog(&model.settings.pins);
        }
        self.filter(model.settings);
        self.invalidate();
    }

    pub fn poll(&mut self, now: Instant, model: &Model<'_>) -> Result<()> {
        if self.state.feature == Feature::Widgets && !unsafe { IsIconic(self.hwnd()).as_bool() } {
            let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let tick = time.wMinute * 60 + time.wSecond;
            if self.state.widget_tick.replace(tick) != Some(tick) {
                self.invalidate();
            }
        }
        if self.state.widget_drag.is_some() && unsafe { GetCapture() } != self.hwnd() {
            self.state.widget_drag = None;
            self.invalidate();
        }
        if self.adjusting_appearance() && unsafe { GetCapture() } != self.hwnd() {
            self.state.slide = None;
            self.invalidate();
        }
        if model.enabled
            && model.settings.preferences.dock_season() != Season::Off
            && self.state.feature == Feature::Dock
            && self.state.section == Section::Appearance
            && !unsafe { IsIconic(self.hwnd()).as_bool() }
        {
            self.invalidate();
        }
        if let Some(lighting) = &mut self.lighting {
            if lighting.poll(now).is_err() {
                self.lighting = None;
                self.light_layout = None;
            }
        }
        let light = self
            .lighting
            .as_ref()
            .and_then(Panel::light_snapshot)
            .map(|snapshot| {
                (
                    snapshot.power(),
                    snapshot.number("brightness"),
                    snapshot.number("color"),
                    snapshot.number("color-temperature"),
                    snapshot.device.name.clone(),
                )
            });
        if self.light_status != light {
            self.light_status = light;
            self.invalidate();
        }
        if let Some(rx) = &self.icon_rx {
            let mut arrived = false;
            while let Ok((id, icon)) = rx.try_recv() {
                self.icon_pending.remove(&id);
                self.icons.insert(id, icon.map(SendIcon::into_icon));
                arrived = true;
            }
            if arrived {
                self.invalidate();
            }
        }
        if self.state.feature == Feature::Dock
            && self.state.section == Section::Pins
            && self.icon_pending.is_empty()
            && !self.state.catalog.apps.is_empty()
        {
            let batch: Vec<_> = self
                .state
                .catalog
                .apps
                .iter()
                .filter(|app| !self.icons.contains_key(self.state.catalog.icon_source(app)))
                .take(8)
                .map(|app| (self.state.catalog.icon_source(app).to_owned(), app.launch_item.clone(), app.image_path.clone()))
                .collect();
            if !batch.is_empty() {
                self.queue_icons(batch);
            }
        }
        if let Some(job) = &self.catalog_job {
            match job.try_recv() {
                Ok(apps) => {
                    self.state.catalog = apps;
                    self.catalog_job = None;
                    self.filter(model.settings);
                    self.invalidate();
                }
                Err(TryRecvError::Disconnected) => self.catalog_job = None,
                Err(TryRecvError::Empty) => (),
            }
        }
        Ok(())
    }

    fn queue_icons(&mut self, items: impl IntoIterator<Item = (String, String, Option<String>)>) {
        let mut to_send = Vec::new();
        for item in items {
            if !self.icons.contains_key(&item.0) && self.icon_pending.insert(item.0.clone()) {
                to_send.push(item);
            }
        }
        if to_send.is_empty() {
            return;
        }
        if self.icon_tx.is_none() {
            let (req_tx, req_rx) = mpsc::channel::<(String, String, Option<String>)>();
            let (res_tx, res_rx) = mpsc::channel::<(String, Option<SendIcon>)>();
            std::thread::spawn(move || {
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                    return;
                }
                while let Ok((source, launch, image)) = req_rx.recv() {
                    let icon = shell::launcher_icon(&source, &launch, image.as_deref())
                        .map(SendIcon::from_icon);
                    if res_tx.send((source, icon)).is_err() {
                        break;
                    }
                }
                unsafe { RoUninitialize() };
            });
            self.icon_tx = Some(req_tx);
            self.icon_rx = Some(res_rx);
        }
        if let Some(tx) = &self.icon_tx {
            for item in to_send {
                let _ = tx.send(item);
            }
        }
    }

    fn scan_catalog(&mut self, pins: &[App]) {
        if self.catalog_job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.catalog_job = Some(rx);
        let pins = pins.to_vec();
        std::thread::spawn(move || {
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                return;
            }
            let _ = tx.send(PinCatalog::read(&pins));
            unsafe { RoUninitialize() };
        });
    }

    fn filter(&mut self, settings: &Settings) {
        if self.state.feature != Feature::Dock || self.state.section != Section::Pins {
            return;
        }
        let catalog = &self.state.catalog;
        let group = self.state.group;
        self.state.pinned_indices = settings.pins.iter().enumerate()
            .filter(|(_, app)| group.includes(catalog, app))
            .map(|(index, _)| index).collect();
        let search = self.state.query.trim().to_lowercase();
        self.state.match_indices = catalog.apps
            .iter()
            .enumerate()
            .filter(|(_, app)| group.includes(catalog, app)
                && (search.is_empty() || app.name.to_lowercase().contains(&search)))
            .map(|(index, _)| index)
            .collect();
        self.state.available_offset = self
            .state
            .available_offset
            .min(self.state.match_indices.len().saturating_sub(1));
        self.state.pinned_offset = self
            .state
            .pinned_offset
            .min(self.state.pinned_indices.len().saturating_sub(1));
    }

    fn repaint(&mut self, model: &Model<'_>) -> Result<()> {
        self.paint_pending = false;
        let (rect, scale) = self.bounds()?;
        if rect.right <= 1 || rect.bottom <= 1 || unsafe { IsIconic(self.hwnd()).as_bool() } {
            // A pending WM_PAINT takes priority over the Dock's hover timer.
            // Resizing or restoring the window requests a fresh paint via UPDATED.
            unsafe {
                let _ = ValidateRect(Some(self.hwnd()), None);
            }
            return Ok(());
        }
        let geometry = (rect.right, rect.bottom, scale);
        if self
            .frame
            .as_ref()
            .is_none_or(|frame| frame.geometry != geometry)
        {
            self.frame = Some(view::Frame::new(geometry)?);
        }
        let stage = self.lighting.as_ref().and_then(Panel::light_preview);
        let light_height = self.lighting.as_ref().map(Panel::light_height);
        let frame = self.frame.as_mut().unwrap();
        let layout = frame.render(
            &self.state,
            model,
            &mut self.areas,
            &mut self.icons,
            self.catalog_job.is_some(),
            stage.as_ref(),
            light_height,
        )?;
        let mut paint = PAINTSTRUCT::default();
        unsafe {
            let dc = BeginPaint(self.window.0, &mut paint);
            let result = if dc.is_invalid() {
                Ok(())
            } else {
                frame.canvas.blit(dc, paint.rcPaint)
            };
            let _ = EndPaint(self.window.0, &paint);
            result?;
        }
        self.queue_icons(layout.missing_icons);
        self.place_edit(layout.search, scale)?;
        self.place_lighting(layout.light, scale, model)?;
        Ok(())
    }

    fn place_edit(&mut self, bounds: Option<[f32; 4]>, scale: f32) -> Result<()> {
        let hwnd = self.edit.0;
        let Some([left, top, right, bottom]) = bounds else {
            if unsafe { IsWindowVisible(hwnd).as_bool() } {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            return Ok(());
        };
        if self.edit_font.is_none_or(|(dpi, _)| dpi != scale) {
            let font = unsafe {
                CreateFontW(
                    -(13. * scale).round() as i32,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Segoe UI"),
                )
            };
            if !font.is_invalid() {
                unsafe {
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        Some(WPARAM(font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
                if let Some((_, previous)) = self.edit_font.replace((scale, font)) {
                    unsafe {
                        let _ = DeleteObject(previous.into());
                    }
                }
            }
        }
        let px = |value: f32| (value * scale).round() as i32;
        if !unsafe { IsWindowVisible(hwnd).as_bool() }
            || self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.edit_pos.get() != Some([left, top, right, bottom]))
        {
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    px(left),
                    px(top),
                    px(right - left).max(1),
                    px(bottom - top).max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )?;
            }
            if let Some(frame) = &self.frame {
                frame.edit_pos.set(Some([left, top, right, bottom]));
            }
        }
        Ok(())
    }

    fn place_lighting(
        &mut self,
        bounds: Option<[f32; 4]>,
        scale: f32,
        model: &Model<'_>,
    ) -> Result<()> {
        let next = bounds.map(|bounds| (bounds, scale, model.light));
        if self.light_layout == next {
            return Ok(());
        }
        self.light_layout = next;
        self.lighting = match next {
            Some((bounds, scale, light)) => Some(Panel::open_embedded(
                self.instance,
                self.hwnd(),
                bounds,
                scale,
                light,
                model.settings,
            )?),
            None => None,
        };
        Ok(())
    }

    pub fn window_message(&mut self, msg: &MSG, model: &Model<'_>) -> Result<Option<Action>> {
        let (x, y) = (
            ((msg.lParam.0 as u16) as i16) as f32 / dpi(self.hwnd()),
            (((msg.lParam.0 >> 16) as u16) as i16) as f32 / dpi(self.hwnd()),
        );
        let mut result = None;
        match msg.message {
            WM_PAINT => self.repaint(model)?,
            UPDATED => self.invalidate(),
            CLOSED | WM_CLOSE => result = Some(Action::Close),
            SEARCH_CHANGED => {
                let mut text = [0u16; 129];
                let length = unsafe { GetWindowTextW(self.edit.0, &mut text) }.max(0) as usize;
                self.state.query = String::from_utf16_lossy(&text[..length]);
                self.state.available_offset = 0;
                self.filter(model.settings);
                self.invalidate();
            }
            WM_LBUTTONDOWN => {
                self.state.recording=false;
                self.state.pressed = self.hit(x, y).map(|area| area.hit);
                if matches!(self.state.pressed,Some(Hit::Reorder(_))) {
                    unsafe {SetCapture(self.hwnd())};
                } else if let Some(Hit::Place(kind) | Hit::Resize(kind) | Hit::SelectCard(kind)) = self.state.pressed {
                    self.state.selected_card = kind;
                    self.state.focus = Some(Hit::Place(kind));
                    let gallery=matches!(self.state.pressed,Some(Hit::SelectCard(_)));
                    if gallery || kind != Widget::Clock || model.settings.preferences.workspace.arrangement.custom {
                        self.state.widget_drag = Some(WidgetDrag {
                            kind, resize: matches!(self.state.pressed, Some(Hit::Resize(_))),
                            start: [x,y], point: [x,y],
                            gallery, moving:false,
                        });
                        unsafe { SetCapture(self.hwnd()) };
                    }
                    self.invalidate();
                } else if self.state.pressed == Some(Hit::PinScroll) {
                    if let Some((_, thumb_y, thumb_h, _, _)) =
                        self.frame.as_ref().and_then(|f| f.pin_scroll.get())
                    {
                        let grab = if y >= thumb_y && y <= thumb_y + thumb_h {
                            y - thumb_y
                        } else {
                            thumb_h * 0.5
                        };
                        self.state.pin_scroll_drag = Some(grab);
                        unsafe { SetCapture(self.hwnd()) };
                        self.drag_pin_scroll(y);
                        self.invalidate();
                    }
                }
                if let Some(area) = self.hit(x, y).filter(|a| matches!(a.hit, Hit::Slider(_))) {
                    let Hit::Slider(index) = area.hit else {
                        unreachable!()
                    };
                    self.state.slide = Some((index, model.settings.appearance.controls));
                    unsafe {
                        SetCapture(self.hwnd());
                    }
                    result = self.adjust(x, false);
                }
            }
            WM_LBUTTONUP => {
                if let Some(Hit::Reorder(i))=self.state.pressed {
                    if let Some(Hit::Reorder(j))=self.hit(x,y).map(|a|a.hit) && i!=j {
                        result=Some(Action::Tool(crate::workspace::Tool::Move(i,j)));
                    }
                    let _=unsafe{ReleaseCapture()};
                } else if let Some(mut drag) = self.state.widget_drag.take() {
                    drag.update(x,y);
                    if !drag.moving && drag.gallery {
                        result=self.action(Hit::SelectCard(drag.kind),model)?;
                    } else if let Some(stage)=self.frame.as_ref().and_then(|f|if drag.gallery {f.gallery_stage.get()} else {f.widget_stage.get()})
                        && let Some((layout,_,true))=drag.proposal(
                            DesktopLayout::current(&model.settings.preferences),
                            crate::appearance_preview::display_info(),stage)
                    {
                        self.state.layout_open=true;
                        result=Some(Action::WidgetLayout(layout));
                    }
                    let _ = unsafe { ReleaseCapture() };
                } else if self.state.pin_scroll_drag.is_some() {
                    self.drag_pin_scroll(y);
                    self.state.pin_scroll_drag = None;
                    let _ = unsafe { ReleaseCapture() };
                } else if self.state.slide.is_some() {
                    result = self.adjust(x, true);
                    self.state.slide = None;
                    let _ = unsafe { ReleaseCapture() };
                } else if let Some(hit) = self.hit(x, y).map(|area| area.hit) {
                    if self.state.pressed.is_none_or(|pressed| pressed == hit) {
                        self.state.focus = None;
                        result = self.action(hit, model)?;
                    }
                }
                self.state.pressed = None;
                self.invalidate();
            }
            WM_CAPTURECHANGED => {
                if matches!(self.state.pressed, Some(Hit::Reorder(_))) {self.state.pressed=None;self.invalidate();}
                if self.state.widget_drag.take().is_some() {
                    self.state.pressed = None;
                    self.invalidate();
                }
                self.state.pin_scroll_drag = None;
                if let Some((_, controls)) = self.state.slide.take() {
                    result = Some(Action::Appearance(controls, true));
                }
            }
            WM_MOUSEMOVE => {
                if let Some(drag) = &mut self.state.widget_drag {
                    drag.update(x,y);
                    if drag.gallery && drag.moving {
                        self.state.layout_open=true;
                        self.state.scroll=0.;
                    }
                    self.invalidate();
                }
                if self.state.pin_scroll_drag.is_some() {
                    self.drag_pin_scroll(y);
                }
                if self.state.slide.is_some() {
                    result = self.adjust(x, false);
                }
                let hover = self.hit(x, y).map(|area| area.hit);
                if self.state.feature == Feature::Widgets {
                    let cursor = match (self.state.widget_drag, hover) {
                        (Some(WidgetDrag{resize:true,..}),_)| (None,Some(Hit::Resize(_)))=>IDC_SIZENWSE,
                        (Some(_),_)=>IDC_SIZEALL,
                        (_,Some(Hit::Place(Widget::Clock))) if !model.settings.preferences.workspace.arrangement.custom=>IDC_ARROW,
                        (_,Some(Hit::Place(_) | Hit::SelectCard(_)))=>IDC_HAND,
                        _=>IDC_ARROW,
                    };
                    if let Ok(icon)=unsafe {LoadCursorW(None,cursor)} {unsafe { SetCursor(Some(icon)); }}
                }
                let preview_x = self
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.stage.get())
                    .filter(|bounds| inside(*bounds, x, y))
                    .map_or(f32::INFINITY, |_| x);
                if self.state.hover != hover || self.state.preview_x != preview_x {
                    self.state.hover = hover;
                    self.state.preview_x = preview_x;
                    self.invalidate();
                }
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd(),
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tracking) };
            }
            WM_MOUSELEAVE => {
                self.state.hover = None;
                self.state.preview_x = f32::INFINITY;
                self.invalidate();
            }
            WM_MOUSEWHEEL if self.state.widget_drag.is_some() => {}
            WM_MOUSEWHEEL => {
                let mut location = POINT {
                    x: (msg.lParam.0 as i16).into(),
                    y: ((msg.lParam.0 >> 16) as i16).into(),
                };
                unsafe {
                    let _ = ScreenToClient(self.hwnd(), &mut location);
                }
                self.scroll(
                    ((msg.wParam.0 >> 16) as i16 / 120) as i32,
                    location.y as f32 / dpi(self.hwnd()),
                );
            }
            WM_SYSKEYDOWN | WM_KEYDOWN if self.state.recording=>{
                use windows::Win32::UI::Input::KeyboardAndMouse::{VK_MENU,VK_CONTROL};
                let vk=msg.wParam.0 as u16;
                let down=|v|unsafe{GetKeyState(v)<0};
                let mods=u16::from(down(VK_MENU.0 as i32)) | (u16::from(down(VK_CONTROL.0 as i32))<<1) | (u16::from(down(VK_SHIFT.0 as i32))<<2);
                let key=if vk==8||vk==46 {0}else{(mods<<8)|vk};
                if vk==27 {self.state.recording=false;}
                else if crate::workspace::key_label(key).is_some(){
                    self.state.recording=false;
                    result=Some(Action::Tool(crate::workspace::Tool::SetKey(key)));
                }
                self.invalidate();
            }
            WM_KILLFOCUS=>{self.state.recording=false;self.invalidate();}
            WM_KEYDOWN => result = self.key(msg.wParam.0 as u32, model)?,
            _ => (),
        }
        Ok(result)
    }

    pub fn light_message(&mut self, msg: &MSG) -> Result<()> {
        let Some(panel) = &mut self.lighting else {
            return Ok(());
        };
        let mut point = POINT {
            x: (msg.lParam.0 as i16).into(),
            y: ((msg.lParam.0 >> 16) as i16).into(),
        };
        if msg.message != WM_MOUSEWHEEL {
            unsafe {
                let _ = ClientToScreen(msg.hwnd, &mut point);
            }
        }
        match msg.message {
            WM_PAINT => panel.repaint()?,
            WM_LBUTTONDOWN => {
                panel.down(point)?;
            }
            WM_LBUTTONUP => {
                panel.up(point)?;
                self.invalidate();
            }
            WM_MOUSEMOVE => {
                panel.hover(point)?;
                panel.drag(point)?;
                if panel.light_adjusting() {
                    self.invalidate();
                }
            }
            WM_MOUSEWHEEL => panel.scroll(((msg.wParam.0 >> 16) as i16 / 120) as i32)?,
            WM_CHAR => {
                panel.input_char(msg.wParam.0 as u16)?;
            }
            _ => (),
        }
        Ok(())
    }

    fn scroll(&mut self, lines: i32, y: f32) {
        if self.state.feature == Feature::Dock && self.state.section == Section::Pins {
            let (dock_bottom, cols) = self.frame.as_ref().map_or((0., 0), |f| f.pin_strip.get());
            if y < dock_bottom && self.state.pinned_indices.len() > cols * 2 {
                let step = (-lines) as isize * cols as isize;
                let max = self.state.pinned_indices.len().saturating_sub(cols * 2);
                self.state.pinned_offset = self
                    .state
                    .pinned_offset
                    .saturating_add_signed(step)
                    .min(max);
            } else {
                let cols = 3usize;
                let max_row = self
                    .frame
                    .as_ref()
                    .and_then(|f| f.pin_scroll.get())
                    .map_or_else(
                        || self.state.match_indices.len().div_ceil(cols).saturating_sub(1),
                        |(_, _, _, _, max_row)| max_row,
                    );
                let cur_row = self.state.available_offset / cols;
                let next_row = cur_row
                    .saturating_add_signed((-lines) as isize)
                    .min(max_row);
                self.state.available_offset = next_row * cols;
            }
        } else {
            let limit = self.frame.as_ref().map_or(0., |frame| frame.scroll_limit.get());
            self.state.scroll = (self.state.scroll.min(limit) - lines as f32 * 36.).clamp(0., limit);
        }
        self.invalidate();
    }

    fn hit(&self, x: f32, y: f32) -> Option<Area> {
        self.areas
            .iter()
            .rev()
            .copied()
            .find(|a| a.enabled && inside(a.rect, x, y))
    }

    fn drag_pin_scroll(&mut self, y: f32) {
        let Some(grab) = self.state.pin_scroll_drag else {
            return;
        };
        let Some((track_top, _, _, travel, max_row)) =
            self.frame.as_ref().and_then(|f| f.pin_scroll.get())
        else {
            return;
        };
        let progress = ((y - grab - track_top) / travel).clamp(0., 1.);
        let row = (progress * max_row as f32).round() as usize;
        let next = row * 3;
        if self.state.available_offset != next {
            self.state.available_offset = next;
            self.invalidate();
        }
    }

    fn adjust(&mut self, x: f32, commit: bool) -> Option<Action> {
        let (index, mut controls) = self.state.slide?;
        let previous = controls;
        let area = self.areas.iter().find(|a| a.hit == Hit::Slider(index))?;
        let t = f64::from(((x - area.rect[0]) / (area.rect[2] - area.rect[0])).clamp(0., 1.));
        match index {
            0 => controls.set_size_percent(50. + t * 100.),
            1 => controls.hover_scale = 1. + (t * 75.).round() / 100.,
            _ => controls.bottom_gap = (t * 48.).round(),
        }
        if previous == controls && !commit {
            return None;
        }
        self.state.slide = Some((index, controls));
        self.invalidate();
        Some(Action::Appearance(controls, commit))
    }

    fn key(&mut self, key: u32, model: &Model<'_>) -> Result<Option<Action>> {
        let result = match key {
            9 => {
                let mut items = self
                    .areas
                    .iter()
                    .filter(|area| area.enabled)
                    .map(|a| a.hit)
                    .collect::<Vec<_>>();
                items.dedup();
                if !items.is_empty() {
                    let backward = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
                    let next = self
                        .state
                        .focus
                        .and_then(|hit| items.iter().position(|item| *item == hit))
                        .map_or(if backward { items.len() - 1 } else { 0 }, |index| {
                            if backward {
                                (index + items.len() - 1) % items.len()
                            } else {
                                (index + 1) % items.len()
                            }
                        });
                    self.state.focus = Some(items[next]);
                }
                None
            }
            13 | 32 => {
                if let Some(hit) = self.state.focus {
                    self.action(hit, model)?
                } else {
                    None
                }
            }
            37..=40 if matches!(self.state.focus,Some(Hit::Place(_))) && self.state.pending.is_none() => {
                let Some(Hit::Place(kind))=self.state.focus else{return Ok(None)};
                let mut layout=DesktopLayout::current(&model.settings.preferences);
                if layout.arrangement.custom {
                    let mut grid = layout.arrange(crate::appearance_preview::display_info());
                    let step = layout.arrangement.step();
                    let (dx,dy) = match key {
                        37 => (-step,0.), 38 => (0.,-step), 39 => (step,0.), _ => (0.,step)
                    };
                    if grid.edit(kind,dx,dy,false) {
                        self.state.selected_card = kind;
                        layout.remember(&grid);
                        self.invalidate();
                        return Ok(Some(Action::WidgetLayout(layout)));
                    }
                    return Ok(None);
                }
                let visible:Vec<_>=layout.order().0.into_iter().filter(|&k|layout.get(k).enabled && layout.arrangement.corner(k)==layout.arrangement.corner(kind)).collect();
                let neighbor=visible.iter().position(|&k|k==kind)
                    .and_then(|i|i.checked_add_signed(if key==37||key==38{-1}else{1}))
                    .and_then(|i|visible.get(i));
                if let Some(&target)=neighbor && layout.swap(kind,target){
                    self.state.selected_card=kind;
                    Some(Action::WidgetLayout(layout))
                }else{None}
            }
            37 | 39 if matches!(self.state.focus, Some(Hit::Slider(_))) => {
                let Some(Hit::Slider(index)) = self.state.focus else {
                    return Ok(None);
                };
                let direction: f64 = if key == 37 { -1. } else { 1. };
                let mut controls = model.settings.appearance.controls;
                match index {
                    0 => controls.set_size_percent(controls.dock_scale * 100. + direction),
                    1 => {
                        controls.hover_scale =
                            (controls.hover_scale + direction / 100.).clamp(1., 1.75)
                    }
                    _ => controls.bottom_gap = (controls.bottom_gap + direction).clamp(0., 48.),
                }
                Some(Action::Appearance(controls, true))
            }
            27 if self.state.widget_drag.take().is_some() => {
                self.state.pressed=None;
                let _=unsafe{ReleaseCapture()};
                None
            }
            27 if self.state.pending.take().is_some()=>{self.state.focus=None;None},
            27 if self.state.layout_open => { self.toggle_layout(model); None }
            27 => Some(Action::Close),
            _ => None,
        };
        self.invalidate();
        Ok(result)
    }

    fn toggle_layout(&mut self, model: &Model<'_>) {
        self.state.layout_open = !self.state.layout_open;
        self.state.scroll = 0.;
        self.state.focus = None;
        let layout = DesktopLayout::current(&model.settings.preferences);
        if self.state.layout_open && !layout.get(self.state.selected_card).enabled
            && let Some(active) = crate::desktop_clock::layout::GALLERY.into_iter().find(|&k| layout.get(k).enabled)
        {
            self.state.selected_card = active;
        }
    }

    fn action(&mut self, hit: Hit, model: &Model<'_>) -> Result<Option<Action>> {
        let result = match hit {
            Hit::Tool(crate::workspace::Tool::Hotkey)=>{unsafe{let _=SetFocus(Some(self.hwnd()));}self.state.recording=true;None}
            Hit::Tool(t) => Some(Action::Tool(t)),
            Hit::Reorder(_) => None,
            Hit::CheckUpdates => Some(Action::CheckUpdates),
            Hit::InstallUpdate => Some(Action::InstallUpdate),
            Hit::Navigate(feature) => {
                self.navigate(feature);
                None
            }
            Hit::Section(section) => {
                if self.state.feature != Feature::Dock {
                    self.navigate(Feature::Dock);
                }
                self.state.section = section;
                self.state.scroll = 0.;
                self.state.focus = None;
                self.state.preview_x = f32::INFINITY;
                if section == Section::Pins && model.enabled {
                    self.filter(model.settings);
                    self.scan_catalog(&model.settings.pins);
                }
                None
            }
            Hit::Dock => Some(Action::Dock),
            Hit::LightingEnabled => Some(Action::LightingEnabled),
            Hit::Design(cmd)=>{self.state.scroll=0.; self.state.focus=None; Some(Action::Design(cmd))}
            Hit::CancelDesign=>{self.state.pending=None;self.state.focus=None;None}
            Hit::ToggleLayout => {
                self.toggle_layout(model);
                None
            }
            Hit::SelectCard(kind) | Hit::Place(kind) => {
                self.state.selected_card = kind;
                self.state.layout_open = true;
                self.state.scroll = 0.;
                None
            }
            Hit::ToggleCard(kind) => {
                self.state.selected_card = kind;
                let mut layout=DesktopLayout::current(&model.settings.preferences);
                let mut config = layout.get(kind);
                config.enabled ^= true;
                layout.change(kind, config);
                if layout.arrangement.custom {
                    layout.remember(&layout.arrange(crate::appearance_preview::display_info()));
                }
                Some(Action::WidgetLayout(layout))
            }
            Hit::Template(size) => {
                let kind=self.state.selected_card;
                let mut layout=DesktopLayout::current(&model.settings.preferences);
                let mut config=layout.get(kind);
                config.size=size;
                layout.change(kind,config);
                Some(Action::WidgetLayout(layout))
            }
            Hit::Resize(_) => None,
            Hit::LayoutMode(_) | Hit::Corner(_) | Hit::Density(_) | Hit::ResetGrid | Hit::SizeStep(_) => {
                let mut layout = DesktopLayout::current(&model.settings.preferences);
                let display = crate::appearance_preview::display_info();
                match hit {
                    Hit::LayoutMode(custom) => {
                        layout.arrangement.custom = custom;
                        if !self.state.layout_open { self.toggle_layout(model); }
                    }
                    Hit::Corner(corner) => layout.arrangement.anchor(self.state.selected_card, corner),
                    Hit::Density(level) => layout.arrangement.density = level,
                    Hit::ResetGrid => layout.arrangement.clear(),
                    Hit::SizeStep(dir) => {
                        let mut grid = layout.arrange(display);
                        if !grid.edit(self.state.selected_card, dir as f32 * layout.arrangement.step(), 0., true) {
                            return Ok(None);
                        }
                        layout.remember(&grid);
                        return Ok(Some(Action::WidgetLayout(layout)));
                    }
                    _ => unreachable!(),
                }
                if layout.arrangement.custom {
                    layout.remember(&layout.arrange(display));
                }
                self.state.scroll = 0.;
                Some(Action::WidgetLayout(layout))
            }
            Hit::Taskbar => Some(Action::Taskbar),
            Hit::Bell => Some(Action::Bell),
            Hit::Startup => Some(Action::Startup),
            Hit::Theme(theme) => Some(Action::Theme(theme)),
            Hit::DockSeason(season) => Some(Action::DockSeason(season)),
            Hit::WaveStyle(style) => Some(Action::WaveStyle(style)),
            Hit::WaveColorFromCover => Some(Action::WaveColorFromCover),
            Hit::Exit => Some(Action::Exit),
            Hit::Close => Some(Action::Close),
            Hit::Minimize | Hit::Maximize => {
                unsafe {
                    let hwnd = self.hwnd();
                    let flag = if hit == Hit::Minimize {
                        SW_MINIMIZE
                    } else if IsZoomed(hwnd).as_bool() {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    };
                    let _ = ShowWindow(hwnd, flag);
                }
                None
            }
            Hit::Reset => Some(Action::Appearance(model.settings.default_controls(), true)),
            Hit::Pinned(index) => {
                let clicked = model.settings.pins.get(index).map(|row| row.id.clone());
                if self.state.pinned == clicked {
                    self.state.pinned = None;
                } else {
                    self.state.pinned = clicked;
                }
                None
            }
            Hit::QuickRemove(index) => {
                let mut next = model.settings.pins.clone();
                if index < next.len() {
                    let removed = next.remove(index);
                    if self.state.pinned.as_deref() == Some(removed.id.as_str()) {
                        self.state.pinned = None;
                    }
                    Some(Action::Pins(next))
                } else {
                    None
                }
            }
            Hit::Available(index) => {
                let Some(app) = self.state.catalog.apps.get(index) else {
                    return Ok(None);
                };
                let mut next = model.settings.pins.clone();
                if let Some(pos) = next
                    .iter()
                    .position(|pin| pin.id.eq_ignore_ascii_case(&app.id))
                {
                    let removed = next.remove(pos);
                    if self.state.pinned.as_deref() == Some(removed.id.as_str()) {
                        self.state.pinned = None;
                    }
                } else {
                    next.push(app.clone());
                    self.state.pinned = Some(app.id.clone());
                }
                Some(Action::Pins(next))
            }
            Hit::Remove | Hit::Move(_) => self.change_pins(hit, model),
            Hit::AppGroup(group) => {
                self.state.group = group;
                self.state.available_offset = 0;
                self.state.pinned_offset = 0;
                self.state.pinned = None;
                self.filter(model.settings);
                None
            }
            Hit::ClearSearch => {
                unsafe {
                    let _ = SetWindowTextW(self.edit.0, w!(""));
                    let _ = SetFocus(Some(self.edit.0));
                }
                self.state.query.clear();
                self.filter(model.settings);
                None
            }
            Hit::RefreshLight => {
                if let Some(panel) = &mut self.lighting {
                    panel.refresh_lights();
                }
                None
            }
            Hit::Slider(_) | Hit::PinScroll => None,
        };
        Ok(result)
    }

    fn change_pins(&mut self, hit: Hit, model: &Model<'_>) -> Option<Action> {
        let mut next = model.settings.pins.clone();
        let id = self.state.pinned.as_deref()?;
        let index = next.iter().position(|app| app.id == id)?;
        match hit {
            Hit::Remove => {
                next.remove(index);
                self.state.pinned = None;
            }
            Hit::Move(step) => {
                let visible = &self.state.pinned_indices;
                let position = visible.iter().position(|i| *i == index)?;
                let &to = visible.get(position.checked_add_signed(step)?)?;
                next.swap(index, to);
            }
            _ => return None,
        }
        Some(Action::Pins(next))
    }
}

impl Drop for AppWindow {
    fn drop(&mut self) {
        self.lighting = None;
        if let Some((_, font)) = self.edit_font.take() {
            unsafe {
                let _ = SendMessageW(self.edit.0, WM_SETFONT, Some(WPARAM(0)), Some(LPARAM(0)));
                let _ = DeleteObject(font.into());
            }
        }
    }
}

fn inside([l, t, r, b]: [f32; 4], x: f32, y: f32) -> bool {
    x >= l && x < r && y >= t && y < b
}

fn dpi(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_NCCALCSIZE => return LRESULT(0),
            WM_ERASEBKGND => return LRESULT(1),
            WM_CLOSE => {
                let _ = PostMessageW(Some(hwnd), CLOSED, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            WM_SIZE => {
                let _ = PostMessageW(Some(hwnd), UPDATED, WPARAM(0), LPARAM(0));
            }
            WM_DPICHANGED if lparam.0 != 0 => {
                let rect = *(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                return LRESULT(0);
            }
            WM_GETMINMAXINFO if lparam.0 != 0 => {
                let data = &mut *(lparam.0 as *mut MINMAXINFO);
                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(monitor, &mut info).as_bool() {
                    let work = info.rcWork;
                    data.ptMaxPosition = POINT {
                        x: work.left - info.rcMonitor.left,
                        y: work.top - info.rcMonitor.top,
                    };
                    data.ptMaxSize = POINT {
                        x: work.right - work.left,
                        y: work.bottom - work.top,
                    };
                    data.ptMinTrackSize = POINT {
                        x: ((MIN_WIDTH * dpi(hwnd)).round() as i32).min(data.ptMaxSize.x),
                        y: ((MIN_HEIGHT * dpi(hwnd)).round() as i32).min(data.ptMaxSize.y),
                    };
                    return LRESULT(0);
                }
            }
            WM_NCHITTEST => {
                let point = POINT {
                    x: (lparam.0 as i16).into(),
                    y: ((lparam.0 >> 16) as i16).into(),
                };
                let mut window = RECT::default();
                if GetWindowRect(hwnd, &mut window).is_ok() {
                    let scale = dpi(hwnd);
                    let x = (point.x - window.left) as f32 / scale;
                    let y = (point.y - window.top) as f32 / scale;
                    let width = (window.right - window.left) as f32 / scale;
                    let height = (window.bottom - window.top) as f32 / scale;
                    if !IsZoomed(hwnd).as_bool() {
                        let edge = 6.;
                        let hit = match (x < edge, x >= width - edge, y < edge, y >= height - edge)
                        {
                            (true, _, true, _) => HTTOPLEFT,
                            (_, true, true, _) => HTTOPRIGHT,
                            (true, _, _, true) => HTBOTTOMLEFT,
                            (_, true, _, true) => HTBOTTOMRIGHT,
                            (true, _, _, _) => HTLEFT,
                            (_, true, _, _) => HTRIGHT,
                            (_, _, true, _) => HTTOP,
                            (_, _, _, true) => HTBOTTOM,
                            _ => HTCLIENT,
                        };
                        if hit != HTCLIENT {
                            return LRESULT(hit as isize);
                        }
                    }
                    return LRESULT(if y < 48. && x < width - 140. {
                        HTCAPTION as isize
                    } else {
                        HTCLIENT as isize
                    });
                }
            }
            WM_COMMAND if (wparam.0 & 0xffff) == 100 && (wparam.0 >> 16) == EN_CHANGE as usize => {
                let _ = PostMessageW(Some(hwnd), SEARCH_CHANGED, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            WM_CTLCOLOREDIT => {
                let light = GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0;
                let (text, bg) = if light {
                    (0x1f1a18, 0xffffff)
                } else {
                    (0xf6f4f4, 0x2e2727)
                };
                let dc = HDC(wparam.0 as *mut _);
                SetTextColor(dc, COLORREF(text));
                SetBkColor(dc, COLORREF(bg));
                use std::sync::OnceLock;
                static LIGHT: OnceLock<usize> = OnceLock::new();
                static DARK: OnceLock<usize> = OnceLock::new();
                let brush = if light { &LIGHT } else { &DARK };
                return LRESULT(
                    *brush.get_or_init(|| CreateSolidBrush(COLORREF(bg)).0 as usize) as isize,
                );
            }
            _ => (),
        }
        // WM_PAINT is normally received by the app's message loop; a synchronous child
        // redraw still asks that loop to repaint the newly exposed client area.
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}
