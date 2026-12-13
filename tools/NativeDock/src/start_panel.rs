pub(crate) mod everything;
mod search_edit;
mod system;

use crate::{
    appearance::App,
    glyphs::Glyph,
    graphics::{self, IconPixels},
    popup::{self, Popup},
    quick_controls::poll_job,
    shell,
};
use search_edit::SearchEdit;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use system::{Catalog, QuickFolder, SessionAction, UserProfile};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::{
            Direct2D::ID2D1Bitmap,
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory,
                IDWriteFactory, IDWriteTextFormat,
            },
        },
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        UI::{
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_PRIOR,
                VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

const WIDTH: f32 = 620.;
const HEIGHT: f32 = 532.;
const PAD: f32 = 26.;
const COLS: usize = 6;
const COMPACT_ROWS: usize = 3;
const FULL_ROWS: usize = 4;
const LIST_PAGE: usize = 8;
const CONTENT_TOP: f32 = 114.;
const SEARCH: [f32; 4] = [PAD, 24., WIDTH - PAD, 62.];
const CLEAR: [f32; 4] = [WIDTH - PAD - 32., 31., WIDTH - PAD - 8., 55.];
const SPOTLIGHT_BAR_HEIGHT: f32 = 64.;
const SPOTLIGHT_LIST_TOP: f32 = 74.;
const SPOTLIGHT_ROW_STEP: f32 = 46.;
const SPOTLIGHT_PAGE: usize = 7;
const SPOTLIGHT_MAX_HEIGHT: f32 = SPOTLIGHT_LIST_TOP + SPOTLIGHT_PAGE as f32 * SPOTLIGHT_ROW_STEP + 14.;
const SPOTLIGHT_SEARCH: [f32; 4] = [0., 0., WIDTH, SPOTLIGHT_BAR_HEIGHT];
const SPOTLIGHT_CLEAR: [f32; 4] = [WIDTH - 46., 20., WIDTH - 22., 44.];
const SPOTLIGHT_FILTER_CHIP: [f32; 4] = [WIDTH - 104., 20., WIDTH - 54., 44.];
const SCOPE: [f32; 4] = [WIDTH - PAD - 90., 78., WIDTH - PAD, 102.];
const FOOTER: f32 = 466.;
const FOOTER_EXPLORER: [f32; 4] = [WIDTH - PAD - 126., FOOTER + 13., WIDTH - PAD - 88., FOOTER + 51.];
const FOOTER_SETTINGS: [f32; 4] = [WIDTH - PAD - 82., FOOTER + 13., WIDTH - PAD - 44., FOOTER + 51.];
const POWER: [f32; 4] = [WIDTH - PAD - 38., FOOTER + 13., WIDTH - PAD, FOOTER + 51.];
const SCROLL_TRACK_TOP: f32 = 116.;
const SCROLL_TRACK_BOTTOM: f32 = 450.;
const DARK_ACCENT: [u8; 4] = [103, 215, 174, 255];
const LIGHT_ACCENT: [u8; 4] = [24, 152, 114, 255];

static CATALOG: Mutex<Option<(Instant, Catalog)>> = Mutex::new(None);
static USER_PROFILE: Mutex<Option<UserProfile>> = Mutex::new(None);

const SETTING_PAGES: &[(&str, &str, &str)] = &[
    ("Windows 设置", "settings 设置 系统", "ms-settings:"),
    ("显示", "display 屏幕 缩放 分辨率 亮度", "ms-settings:display"),
    ("个性化", "personalization 背景 壁纸 主题 颜色", "ms-settings:personalization"),
    ("声音", "sound volume 音频 音量 麦克风 扬声器", "ms-settings:sound"),
    ("网络和 Internet", "network internet 以太网", "ms-settings:network"),
    ("Wi-Fi", "wifi 无线 网络 wlan", "ms-settings:network-wifi"),
    ("蓝牙和设备", "bluetooth 蓝牙 设备 鼠标 键盘", "ms-settings:bluetooth"),
    ("Windows 更新", "windows update 更新", "ms-settings:windowsupdate"),
    ("已安装的应用", "installed apps 应用 卸载 程序", "ms-settings:appsfeatures"),
    ("默认应用", "default apps 默认 浏览器 文件关联", "ms-settings:defaultapps"),
    ("账户", "accounts 用户 帐户 登录", "ms-settings:yourinfo"),
    ("时间和日期", "time date 时区 日期 时间", "ms-settings:dateandtime"),
    ("语言和区域", "language region 输入法 语言 区域", "ms-settings:regionlanguage"),
    ("电源和电池", "power battery 电源 电池 睡眠", "ms-settings:powersleep"),
    ("辅助功能", "accessibility 无障碍 辅助", "ms-settings:easeofaccess"),
    ("存储", "storage 磁盘 硬盘 储存", "ms-settings:storagesense"),
    ("通知", "notifications 通知 勿扰", "ms-settings:notifications"),
    ("隐私和安全性", "privacy security 安全 隐私 权限", "ms-settings:privacy"),
];

const SYSTEM_TOOLS: &[(&str, &str, &str)] = &[
    ("任务管理器", "taskmgr task manager 进程 性能", "taskmgr.exe"),
    ("控制面板", "control panel 控制 面板", "control.exe"),
    ("命令提示符", "cmd command prompt 命令行 终端", "cmd.exe"),
    ("Windows PowerShell", "powershell ps 终端 脚本", "powershell.exe"),
    ("记事本", "notepad 文本 笔记", "notepad.exe"),
    ("计算器", "calc calculator 计算", "calc.exe"),
    ("画图", "mspaint paint 绘图", "mspaint.exe"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
enum SearchFilter {
    All,
    Apps,
    Settings,
    Files,
}

impl SearchFilter {
    const ALL: [Self; 4] = [Self::All, Self::Apps, Self::Settings, Self::Files];

    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Apps => "应用",
            Self::Settings => "设置",
            Self::Files => "文件",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::All => Self::Apps,
            Self::Apps => Self::Settings,
            Self::Settings => Self::Files,
            Self::Files => Self::All,
        }
    }

    fn matches(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Apps => kind == Kind::App,
            Self::Settings => kind == Kind::Setting,
            Self::Files => kind == Kind::File,
        }
    }

    fn bounds(self) -> [f32; 4] {
        let index = match self {
            Self::All => 0,
            Self::Apps => 1,
            Self::Settings => 2,
            Self::Files => 3,
        };
        let x = PAD + index as f32 * 56.;
        [x, 77., x + 50., 103.]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QuickAction {
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Terminal,
    Settings,
}

impl QuickAction {
    const ALL: [Self; 6] = [
        Self::Desktop,
        Self::Documents,
        Self::Downloads,
        Self::Pictures,
        Self::Terminal,
        Self::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Desktop => "桌面",
            Self::Documents => "文档",
            Self::Downloads => "下载",
            Self::Pictures => "图片",
            Self::Terminal => "终端",
            Self::Settings => "设置",
        }
    }

    fn bounds(index: usize) -> [f32; 4] {
        let gap = 5.6;
        let width = 90.;
        let x = PAD + index as f32 * (width + gap);
        [x, 404., x + width, 446.]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlyoutIcon {
    Account,
    Lock,
    SwitchUser,
    SignOut,
    Sleep,
    Power,
    Restart,
    Open,
    Admin,
    Folder,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Query,
    Clear,
    Pinned,
    All,
    Filter(SearchFilter),
    Item(usize),
    Quick(QuickAction),
    Account,
    FooterExplorer,
    FooterSettings,
    Power,
    Session(SessionAction),
    AccountSettings,
    ContextOpen(usize),
    ContextAdmin(usize),
    ContextReveal(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum More {
    Account,
    Power,
    Context { index: usize, x: i32, y: i32 },
}

pub enum Action {
    Close,
    Launch(App),
    LaunchAdmin(App),
    Open(String),
    RevealInExplorer(String),
    Session(SessionAction),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    App,
    Setting,
    File,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::App => "应用",
            Self::Setting => "设置",
            Self::File => "文件",
        }
    }
}

#[derive(Clone)]
struct Row {
    app: App,
    kind: Kind,
    subtitle: Option<String>,
}

struct Icons {
    search: Glyph,
    clear: Glyph,
    chevron_right: Glyph,
    chevron_left: Glyph,
    power: Glyph,
    settings: Glyph,
    folder: Glyph,
    file: Glyph,
    lock: Glyph,
    sleep: Glyph,
    restart: Glyph,
    sign_out: Glyph,
    account_card: Glyph,
    switch_user: Glyph,
    shield: Glyph,
    download: Glyph,
    desktop: Glyph,
    picture: Glyph,
    terminal: Glyph,
}

impl Icons {
    fn new(canvas: &graphics::Drawing) -> Result<Self> {
        Ok(Self {
            search: Glyph::new(
                canvas,
                crate::glyphs::SEARCH,
            )?,
            clear: Glyph::new(canvas, "M 7,7 L 17,17 M 17,7 L 7,17")?,
            chevron_right: Glyph::new(canvas, "M 9,6 L 15,12 L 9,18")?,
            chevron_left: Glyph::new(canvas, "M 15,6 L 9,12 L 15,18")?,
            power: Glyph::new(canvas, "M 12,3 V 11 M 7.2,5.6 A 7.5,7.5 0 1 0 16.8,5.6")?,
            settings: Glyph::new(
                canvas,
                "M 12,8.5 A 3.5,3.5 0 1 0 12,15.5 A 3.5,3.5 0 1 0 12,8.5 M 12,3 V 5.2 M 12,18.8 V 21 M 3,12 H 5.2 M 18.8,12 H 21 M 5.6,5.6 L 7.2,7.2 M 16.8,16.8 L 18.4,18.4 M 18.4,5.6 L 16.8,7.2 M 7.2,16.8 L 5.6,18.4",
            )?,
            folder: Glyph::new(
                canvas,
                "M 3,7 Q 3,5 5,5 H 9.5 L 11.5,7.5 H 19 Q 21,7.5 21,9.5 V 17.5 Q 21,19.5 19,19.5 H 5 Q 3,19.5 3,17.5 Z",
            )?,
            file: Glyph::new(
                canvas,
                "M 6,3 H 14 L 18,7 V 20 Q 18,21 17,21 H 7 Q 6,21 6,20 Z M 14,3 V 7 H 18",
            )?,
            lock: Glyph::new(
                canvas,
                "M 6,11 H 18 Q 19,11 19,12 V 19 Q 19,20 18,20 H 6 Q 5,20 5,19 V 12 Q 5,11 6,11 Z M 8.5,11 V 8 A 3.5,3.5 0 0 1 15.5,8 V 11",
            )?,
            sleep: Glyph::new(
                canvas,
                "M 18.5,14.5 A 7,7 0 1 1 9.5,5.5 A 5.5,5.5 0 0 0 18.5,14.5 Z",
            )?,
            restart: Glyph::new(
                canvas,
                "M 19,12 A 7,7 0 1 1 16.8,6.8 M 17,3.5 V 7.5 H 13",
            )?,
            sign_out: Glyph::new(
                canvas,
                "M 10,4 H 6 Q 5,4 5,5 V 19 Q 5,20 6,20 H 10 M 14,8 L 19,12 L 14,16 M 19,12 H 10",
            )?,
            account_card: Glyph::new(
                canvas,
                "M 3,6 Q 3,4.5 4.5,4.5 H 19.5 Q 21,4.5 21,6 V 18 Q 21,19.5 19.5,19.5 H 4.5 Q 3,19.5 3,18 Z M 8.5,9.5 A 1.8,1.8 0 1 0 8.5,13.1 A 1.8,1.8 0 1 0 8.5,9.5 M 5.8,16.5 C 6.3,14.8 7.3,14.2 8.5,14.2 C 9.7,14.2 10.7,14.8 11.2,16.5 M 13.5,10 H 18 M 13.5,14 H 17",
            )?,
            switch_user: Glyph::new(
                canvas,
                "M 9.5,5.5 A 2.8,2.8 0 1 0 9.5,11.1 A 2.8,2.8 0 1 0 9.5,5.5 M 4.2,18.5 C 4.2,15.3 6.5,13.8 9.5,13.8 C 12.5,13.8 14.8,15.3 14.8,18.5 M 15.6,7.2 A 2.1,2.1 0 1 1 15.6,11.4 M 16,13.9 C 18.1,14.2 19.6,15.6 19.6,18.5",
            )?,
            shield: Glyph::new(
                canvas,
                "M 12,3 L 19,6 V 11.5 C 19,16 16,19.2 12,21 C 8,19.2 5,16 5,11.5 V 6 Z",
            )?,
            download: Glyph::new(
                canvas,
                "M 12,4 V 15 M 7.5,11 L 12,15.5 L 16.5,11 M 5,19 H 19",
            )?,
            desktop: Glyph::new(
                canvas,
                "M 3,5 H 21 V 16 H 3 Z M 9,19 H 15 M 12,16 V 19",
            )?,
            picture: Glyph::new(
                canvas,
                "M 4,5 H 20 V 19 H 4 Z M 4,16 L 9,11 L 13,15 L 16,12 L 20,16",
            )?,
            terminal: Glyph::new(
                canvas,
                "M 4,5 H 20 V 19 H 4 Z M 7.5,9.5 L 11,12 L 7.5,14.5 M 12.5,14.5 H 16.5",
            )?,
        })
    }

    fn flyout(&self, kind: FlyoutIcon) -> &Glyph {
        match kind {
            FlyoutIcon::Account => &self.account_card,
            FlyoutIcon::Lock => &self.lock,
            FlyoutIcon::SwitchUser => &self.switch_user,
            FlyoutIcon::SignOut => &self.sign_out,
            FlyoutIcon::Sleep => &self.sleep,
            FlyoutIcon::Power => &self.power,
            FlyoutIcon::Restart => &self.restart,
            FlyoutIcon::Open => &self.terminal,
            FlyoutIcon::Admin => &self.shield,
            FlyoutIcon::Folder => &self.folder,
        }
    }

    fn quick(&self, action: QuickAction) -> &Glyph {
        match action {
            QuickAction::Desktop => &self.desktop,
            QuickAction::Documents => &self.file,
            QuickAction::Downloads => &self.download,
            QuickAction::Pictures => &self.picture,
            QuickAction::Terminal => &self.terminal,
            QuickAction::Settings => &self.settings,
        }
    }
}

pub struct Panel {
    search_only: bool,
    window: Popup,
    edit: SearchEdit,
    fallback_pins: Vec<App>,
    catalog: Option<Catalog>,
    catalog_job: Option<Receiver<Option<Catalog>>>,
    everything:bool,
    fallback:Option<&'static str>,
    index_job: Option<Receiver<Option<(String, Option<Vec<App>>,Option<&'static str>)>>>,
    index_due: Option<Instant>,
    index_failed: bool,
    documents: Vec<App>,
    results: Vec<Row>,
    icons: HashMap<IconKey, Option<ID2D1Bitmap>>,
    icon_requests: Sender<Vec<IconRequest>>,
    icon_results: Receiver<(IconKey, Option<IconPixels>)>,
    visible_icons: Vec<IconKey>,
    query: String,
    search_filter: SearchFilter,
    all: bool,
    offset: usize,
    selection: Option<usize>,
    hover: Option<Target>,
    down: Option<Target>,
    more: Option<More>,
    scroll_drag: Option<f32>,
    scroll_hover: bool,
    user: String,
    user_account: Option<String>,
    avatar: Option<ID2D1Bitmap>,
    profile_job: Option<Receiver<Option<UserProfile>>>,
    can_sleep: bool,
    glyphs: Icons,
    fonts: [IDWriteTextFormat; 6],
    dwrite: IDWriteFactory,
    spotlight_font: IDWriteTextFormat,
    spotlight_selection_y: Option<f32>,
    last_poll: Instant,
    caret_origin: Instant,
    last_sel: (usize, usize),
    last_caret_alpha: u8,
}

impl Panel {
    pub fn open(
        instance: HINSTANCE,
        anchor: POINT,
        work: RECT,
        dpi: f32,
        settings: &crate::appearance::Settings,
        search_only: bool,
    ) -> Result<Self> {
        let height = if search_only { SPOTLIGHT_BAR_HEIGHT } else { HEIGHT };
        let scale = if search_only {
            dpi.min(((work.bottom - work.top) as f32 * 0.72).max(1.) / SPOTLIGHT_MAX_HEIGHT)
                .min(((work.right - work.left) as f32 * 0.92).max(1.) / WIDTH)
        } else {
            dpi.min((anchor.y - work.top - 5).max(1) as f32 / height)
                .min((work.right - work.left).max(1) as f32 / WIDTH)
        };
        let light = false;
        let tint = if search_only {
            popup::SPOTLIGHT_SURFACE_TINT
        } else {
            popup::DARK_SURFACE_TINT
        };
        let mut window = Popup::new(
            instance,
            if search_only { w!("Pudding Search") } else { w!("Pudding Start") },
            WIDTH,
            height,
            scale,
            Some(tint),
        )?;
        window.light = light;
        if search_only {
            let popup_w = (WIDTH * scale).round() as i32;
            let max_h = (SPOTLIGHT_MAX_HEIGHT * scale).round() as i32;
            let origin = POINT {
                x: (work.left + ((work.right - work.left - popup_w) / 2))
                    .clamp(work.left, (work.right - popup_w).max(work.left)),
                y: (work.top + ((work.bottom - work.top) as f32 * 0.22).round() as i32)
                    .clamp(work.top, (work.bottom - max_h).max(work.top)),
            };
            window.place_spotlight(origin, 18.)?;
        } else {
            window.place_above(anchor, work, false);
        }
        let edit = SearchEdit::new(instance, window.hwnd(), scale, light, search_only)?;
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let spotlight_font = popup::font(21.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let (icon_requests, icon_results) = spawn_icon_loader();
        let center = popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let label = popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let badge = popup::font(10.5, scale, DWRITE_FONT_WEIGHT_MEDIUM)?;
        unsafe {
            center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            label.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            badge.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
        let glyphs = Icons::new(&window.canvas)?;
        let cached = CATALOG.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let catalog_job = cached
            .as_ref()
            .is_none_or(|(stamp, _)| stamp.elapsed() > Duration::from_secs(10))
            .then(|| {
                let snapshot = settings.start_layout_snapshot();
                system_job(move || system::catalog(&snapshot))
            });
        let cached_profile = USER_PROFILE.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let (user, user_account, avatar, profile_job) = if search_only {
            (String::new(), None, None, None)
        } else if let Some(profile) = cached_profile {
            let avatar = profile
                .avatar
                .as_deref()
                .and_then(|bytes| window.canvas.bitmap_from_bytes(bytes).ok());
            (profile.name, profile.account, avatar, None)
        } else {
            (
                system::user_name(),
                None,
                None,
                Some(system_job(system::user_profile)),
            )
        };
        let mut panel = Self {
            search_only,
            window,
            edit,
            fallback_pins: settings
                .pins
                .iter()
                .filter(|app| !app.background && !app.in_tray)
                .cloned()
                .collect(),
            catalog: cached.map(|(_, catalog)| catalog),
            catalog_job,
            everything:settings.preferences.workspace.everything,
            fallback:None,
            index_job: None,
            index_due: None,
            index_failed: false,
            documents: Vec::new(),
            results: Vec::new(),
            icons: HashMap::new(),
            icon_requests,
            icon_results,
            visible_icons: Vec::new(),
            query: String::new(),
            search_filter: SearchFilter::All,
            all: false,
            offset: 0,
            selection: None,
            hover: None,
            down: None,
            more: None,
            scroll_drag: None,
            scroll_hover: false,
            user,
            user_account,
            avatar,
            profile_job,
            can_sleep: system::can_sleep(),
            glyphs,
            fonts: [
                popup::font(13.5, scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                popup::font(12.5, scale, DWRITE_FONT_WEIGHT_MEDIUM)?,
                popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
                center,
                label,
                badge,
            ],
            dwrite,
            spotlight_font,
            spotlight_selection_y: None,
            last_poll: Instant::now(),
            caret_origin: Instant::now(),
            last_sel: (0, 0),
            last_caret_alpha: 255,
        };
        panel.filter(false);
        panel.paint()?;
        panel.edit.cue(true);
        panel.edit.place(panel.window.hwnd(), panel.window.scale, panel.search_only)?;
        panel.edit.focus();
        Ok(panel)
    }

    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }
    pub fn owns(&self, hwnd: HWND) -> bool {
        self.hwnd() == hwnd || self.edit.owns(hwnd)
    }

    pub fn contains(&self, point: POINT) -> bool {
        self.window.local(point).is_some()
    }
    pub fn begin_close(&mut self) {
        if self.scroll_drag.take().is_some() {
            let _ = unsafe { ReleaseCapture() };
        }
        self.edit.hide();
        self.window.begin_close();
    }
    pub fn is_closed(&self) -> bool {
        self.window.is_closed()
    }
    pub fn tick(&mut self, now: Instant) -> Result<bool> {
        self.window.tick(now)
    }

    pub fn poll(&mut self, now: Instant) -> Result<()> {
        let dt = now
            .saturating_duration_since(self.last_poll)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_poll = now;
        let mut repaint = self.sync_query(now);
        if repaint {
            self.caret_origin = now;
        }
        if self.search_only {
            let sel = self.edit.selection();
            if sel != self.last_sel {
                self.last_sel = sel;
                self.caret_origin = now;
                repaint = true;
            }
            if let Some(target_y) = self.spotlight_target_y() {
                let current = self.spotlight_selection_y.unwrap_or(target_y);
                let next = current + (target_y - current) * (1. - (-26. * dt).exp());
                if (target_y - next).abs() < 0.35 {
                    if (current - target_y).abs() >= 0.01 {
                        repaint = true;
                    }
                    self.spotlight_selection_y = Some(target_y);
                } else {
                    self.spotlight_selection_y = Some(next);
                    repaint = true;
                }
            } else {
                self.spotlight_selection_y = None;
            }
            if self.edit.focused() {
                let alpha = self.spotlight_caret_alpha(now);
                if alpha.abs_diff(self.last_caret_alpha) >= 8 {
                    self.last_caret_alpha = alpha;
                    repaint = true;
                }
            }
        }
        for _ in 0..6 {
            let Ok((key, pixels)) = self.icon_results.try_recv() else {
                break;
            };
            let bitmap = pixels
                .as_ref()
                .and_then(|pixels| self.window.canvas.icon_pixels_bitmap(pixels).ok());
            repaint |= self.visible_icons.contains(&key);
            self.icons.insert(key, bitmap);
        }
        if let Some(profile) = poll_job(&mut self.profile_job).flatten() {
            *USER_PROFILE.lock().unwrap_or_else(|p| p.into_inner()) = Some(profile.clone());
            self.user = profile.name;
            self.user_account = profile.account;
            self.avatar = profile
                .avatar
                .as_deref()
                .and_then(|bytes| self.window.canvas.bitmap_from_bytes(bytes).ok());
            repaint = true;
        }
        if let Some(catalog) = poll_job(&mut self.catalog_job) {
            if let Some(catalog) = catalog {
                *CATALOG.lock().unwrap_or_else(|p| p.into_inner()) = Some((now, catalog.clone()));
                self.catalog = Some(catalog);
            }
            self.filter(true);
            repaint = true;
        }
        if self.index_job.is_none() && self.index_due.is_some_and(|due| now >= due) {
            self.index_due = None;
            let query = self.query.trim().to_owned();
            const NONE:Option<&str>=None;
            let use_es=self.everything;
            self.index_job = Some(system_job(move || {
                let why=if use_es {match everything::files(&query){Ok(rows)=>return (query,Some(rows),NONE), Err(e)=>Some(e)}}else{None};
                let result = system::files(&query).ok();
                (query, result,why)
            }));
        }
        if let Some(result) = poll_job(&mut self.index_job) {
            if let Some((query, documents,why)) = result
                && query == self.query.trim()
            {
                self.index_failed = documents.is_none();
                self.fallback=why;
                self.documents = documents.unwrap_or_default();
                self.filter(true);
                repaint = true;
            }
        }
        if repaint {
            self.paint()?;
        }
        self.tick(now)?;
        self.edit.place(self.hwnd(), self.window.scale, self.search_only)?;
        Ok(())
    }

    fn accent(&self) -> [u8; 4] {
        if self.window.light {
            LIGHT_ACCENT
        } else {
            DARK_ACCENT
        }
    }

    pub fn search_only(&self) -> bool { self.search_only }

    fn spotlight_compact(&self) -> bool {
        self.search_only && self.query.trim().is_empty()
    }

    fn spotlight_height(&self) -> f32 {
        if self.spotlight_compact() {
            return SPOTLIGHT_BAR_HEIGHT;
        }
        let extra = if self.index_failed || self.fallback.is_some() { 20. } else { 0. };
        if self.results.is_empty() {
            SPOTLIGHT_LIST_TOP + 54. + extra
        } else {
            let visible = self.results.len().min(SPOTLIGHT_PAGE);
            SPOTLIGHT_LIST_TOP + visible as f32 * SPOTLIGHT_ROW_STEP + 10. + extra
        }
    }

    fn spotlight_target_y(&self) -> Option<f32> {
        if !self.search_only || self.spotlight_compact() {
            return None;
        }
        let sel = self.selection?;
        if sel < self.offset || sel >= self.offset + self.page() || sel >= self.results.len() {
            return None;
        }
        Some(SPOTLIGHT_LIST_TOP + (sel - self.offset) as f32 * SPOTLIGHT_ROW_STEP)
    }

    fn spotlight_caret_alpha(&self, now: Instant) -> u8 {
        let elapsed = now.saturating_duration_since(self.caret_origin).as_secs_f32();
        if elapsed < 0.45 {
            255
        } else {
            let wave = (((elapsed - 0.45) * 5.2).cos() * 0.5 + 0.5).clamp(0., 1.);
            (32. + wave * 218.).round() as u8
        }
    }

    fn search_bounds(&self) -> [f32; 4] {
        if self.search_only { SPOTLIGHT_SEARCH } else { SEARCH }
    }

    fn clear_bounds(&self) -> [f32; 4] {
        if self.search_only { SPOTLIGHT_CLEAR } else { CLEAR }
    }

    fn searching(&self) -> bool {
        self.search_only || !self.query.trim().is_empty()
    }
    fn grid(&self) -> bool {
        !self.all && !self.searching()
    }
    fn show_quick_strip(&self) -> bool {
        self.grid() && self.results.len() <= COLS * COMPACT_ROWS
    }
    fn page(&self) -> usize {
        if self.grid() {
            if self.show_quick_strip() {
                COLS * COMPACT_ROWS
            } else {
                COLS * FULL_ROWS
            }
        } else if self.search_only {
            SPOTLIGHT_PAGE
        } else {
            LIST_PAGE
        }
    }

    fn sync_query(&mut self, now: Instant) -> bool {
        let text = self.edit.text();
        if text == self.query {
            return false;
        }
        let was_empty = self.query.is_empty();
        self.query = text;
        if was_empty != self.query.is_empty() {
            self.edit.cue(self.query.is_empty());
        }
        if !self.search_only && self.query.trim().is_empty() {
            self.search_filter = SearchFilter::All;
        }
        self.more = None;
        let term = self.query.trim();
        self.fallback=None;
        self.index_due = (should_search_files(term) || (self.everything && !term.is_empty())).then_some(now + Duration::from_millis(220));
        self.index_failed = false;
        self.documents.clear();
        self.filter(false);
        true
    }

    fn filter(&mut self, preserve: bool) {
        let previous = preserve
            .then(|| {
                self.selection
                    .and_then(|i| self.results.get(i))
                    .map(|row| row.app.launch_item.clone())
            })
            .flatten();
        let term = self.query.trim().to_lowercase();
        if self.search_only && term.is_empty() {
            self.results.clear();
            self.offset = 0;
            self.selection = None;
            return;
        }
        let all = self
            .catalog
            .as_ref()
            .map_or(self.fallback_pins.as_slice(), |catalog| &catalog.all);
        let pinned = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.pinned.as_deref());
        let mut rows: Vec<Row> = if self.search_only && term.is_empty() && self.search_filter == SearchFilter::Settings {
            SETTING_PAGES.iter().map(|(label, _, uri)| Row {
                app: App::new(uri, label, uri), kind: Kind::Setting, subtitle: Some("Windows 设置".into()),
            }).collect()
        } else if term.is_empty() {
            let apps = if self.search_only && self.search_filter == SearchFilter::Files {
                &[][..]
            } else if self.all || (self.search_only && self.search_filter == SearchFilter::Apps) {
                all
            } else {
                pinned.unwrap_or_else(|| {
                    if self.catalog.is_none() && self.catalog_job.is_some() {
                        &[]
                    } else {
                        &self.fallback_pins
                    }
                })
            };
            apps.iter()
                .cloned()
                .map(|app| Row {
                    app,
                    kind: Kind::App,
                    subtitle: None,
                })
                .collect()
        } else {
            let words: Vec<_> = term.split_whitespace().collect();
            let mut apps: Vec<_> = all
                .iter()
                .filter_map(|app| app_rank(app, &term, &words).map(|rank| (rank, app)))
                .collect();
            apps.sort_by_key(|(rank, _)| *rank);
            apps.truncate(16);
            let mut rows: Vec<_> = apps
                .into_iter()
                .map(|(_, app)| Row {
                    app: app.clone(),
                    kind: Kind::App,
                    subtitle: None,
                })
                .collect();
            let mut used: HashSet<_> = rows
                .iter()
                .map(|row| row.app.name.to_lowercase())
                .collect();
            rows.extend(
                SYSTEM_TOOLS
                    .iter()
                    .filter(|(label, keywords, _)| {
                        matches_words(&format!("{label} {keywords}"), &words)
                    })
                    .filter(|(label, _, _)| used.insert(label.to_lowercase()))
                    .map(|(label, _, exe)| Row {
                        app: App::new(exe, label, exe),
                        kind: Kind::App,
                        subtitle: Some("Windows 系统工具".into()),
                    }),
            );
            let mut used_uris: HashSet<String> = rows
                .iter()
                .map(|row| row.app.launch_item.to_lowercase())
                .collect();
            rows.extend(
                SETTING_PAGES
                    .iter()
                    .filter(|(label, words_for_page, _)| {
                        matches_words(&format!("{label} {words_for_page}"), &words)
                    })
                    .filter(|(_, _, uri)| used_uris.insert(uri.to_lowercase()))
                    .map(|(label, _, uri)| Row {
                        app: App::new(uri, label, uri),
                        kind: Kind::Setting,
                        subtitle: Some("Windows 设置".into()),
                    }),
            );
            rows.extend(self.documents.iter().cloned().map(|app| {
                let subtitle = parent_summary(&app.launch_item);
                Row {
                    app,
                    kind: Kind::File,
                    subtitle,
                }
            }));
            rows.retain(|row| self.search_filter.matches(row.kind));
            rows
        };
        self.results.clear();
        self.results.append(&mut rows);
        if !preserve {
            self.offset = 0;
        }
        self.selection = previous
            .and_then(|path| self.results.iter().position(|r| r.app.launch_item == path))
            .or_else(|| (!term.is_empty() && !self.results.is_empty()).then_some(0));
        self.reveal_selection();
    }

    fn reveal_selection(&mut self) {
        self.offset = reveal_offset(
            self.offset,
            self.selection,
            self.page(),
            self.max_offset(),
            self.grid(),
        );
    }

    fn max_offset(&self) -> usize {
        let length = self.results.len();
        let page = self.page();
        if self.grid() {
            (length.div_ceil(COLS) * COLS).saturating_sub(page)
        } else {
            length.saturating_sub(page)
        }
    }

    fn cell(&self, index: usize) -> [f32; 4] {
        if self.grid() {
            let x = PAD + (index % COLS) as f32 * 95.2;
            let y = CONTENT_TOP + (index / COLS) as f32 * 82.;
            [x, y, x + 92., y + 76.]
        } else if self.search_only {
            let y = SPOTLIGHT_LIST_TOP + index as f32 * SPOTLIGHT_ROW_STEP;
            [12., y, WIDTH - 12., y + 42.]
        } else {
            let y = CONTENT_TOP + index as f32 * 42.;
            [PAD, y, WIDTH - PAD, y + 39.]
        }
    }

    fn scrollbar_thumb(&self) -> Option<[f32; 4]> {
        let max_offset = self.max_offset();
        if max_offset == 0 || self.results.is_empty() {
            return None;
        }
        let ratio = (self.page() as f32 / self.results.len() as f32).clamp(0.08, 1.);
        let top = if self.search_only { SPOTLIGHT_LIST_TOP } else { SCROLL_TRACK_TOP };
        let bottom = if self.search_only {
            (self.window.height - 12.).max(top + 24.)
        } else {
            SCROLL_TRACK_BOTTOM
        };
        let track = bottom - top;
        let thumb = (ratio * track).max(24.);
        let y = top + (track - thumb) * self.offset as f32 / max_offset as f32;
        Some([WIDTH - 10., y, WIDTH - 6.5, y + thumb])
    }

    fn set_scroll_from_y(&mut self, y: f32, grab: f32) {
        let max_offset = self.max_offset();
        let Some(thumb) = self.scrollbar_thumb() else {
            return;
        };
        let thumb_h = thumb[3] - thumb[1];
        let travel = (SCROLL_TRACK_BOTTOM - SCROLL_TRACK_TOP - thumb_h).max(1.);
        let ratio = ((y - grab - SCROLL_TRACK_TOP) / travel).clamp(0., 1.);
        let raw = (ratio * max_offset as f32).round() as usize;
        self.offset = if self.grid() {
            ((raw + COLS / 2) / COLS * COLS).min(max_offset)
        } else {
            raw.min(max_offset)
        };
    }

    fn account_bounds(&self) -> [f32; 4] {
        let text_width: f32 = self
            .user
            .chars()
            .map(|c| if c.is_ascii() { 7.6 } else { 13.5 })
            .sum();
        let width = (48. + text_width + 16.).clamp(112., 240.);
        [PAD, FOOTER + 12., PAD + width, FOOTER + 52.]
    }

    fn more_rows(&self) -> Vec<(Target, &'static str, FlyoutIcon)> {
        match self.more {
            Some(More::Account) => vec![
                (Target::AccountSettings, "账户设置", FlyoutIcon::Account),
                (Target::Session(SessionAction::Lock), "锁定", FlyoutIcon::Lock),
                (Target::Session(SessionAction::SwitchUser), "切换用户", FlyoutIcon::SwitchUser),
                (Target::Session(SessionAction::SignOut), "注销", FlyoutIcon::SignOut),
            ],
            Some(More::Power) => {
                let mut rows = Vec::with_capacity(3);
                if self.can_sleep {
                    rows.push((Target::Session(SessionAction::Sleep), "睡眠", FlyoutIcon::Sleep));
                }
                rows.push((Target::Session(SessionAction::Shutdown), "关机", FlyoutIcon::Power));
                rows.push((Target::Session(SessionAction::Restart), "重启", FlyoutIcon::Restart));
                rows
            }
            Some(More::Context { index, .. }) => {
                let Some(row) = self.results.get(index) else {
                    return Vec::new();
                };
                let mut rows = vec![(Target::ContextOpen(index), "打开", FlyoutIcon::Open)];
                if can_run_as_admin(row) {
                    rows.push((
                        Target::ContextAdmin(index),
                        "以管理员身份运行",
                        FlyoutIcon::Admin,
                    ));
                }
                if reveal_path(row).is_some() {
                    rows.push((
                        Target::ContextReveal(index),
                        "打开文件所在位置",
                        FlyoutIcon::Folder,
                    ));
                }
                rows
            }
            None => Vec::new(),
        }
    }

    fn flyout_header_height(&self) -> f32 {
        if self.more == Some(More::Account) {
            48.
        } else {
            0.
        }
    }

    fn flyout_row_height(&self) -> f32 {
        29.
    }

    fn flyout_row_gap(&self, i: usize) -> f32 {
        if self.more == Some(More::Account) && i >= 2 {
            7.
        } else {
            0.
        }
    }

    fn flyout_origin(&self, count: usize) -> (f32, f32, f32) {
        let width = match self.more {
            Some(More::Account) => 194.,
            Some(More::Context { .. }) => 166.,
            Some(More::Power) => 126.,
            None => 0.,
        };
        let row_h = self.flyout_row_height();
        let extra_gap = if self.more == Some(More::Account) && count > 2 {
            7.
        } else {
            0.
        };
        let total_h = self.flyout_header_height() + count as f32 * row_h + extra_gap;
        match self.more {
            Some(More::Power) => (WIDTH - PAD - width, FOOTER + 3. - total_h, width),
            Some(More::Account) => (PAD, FOOTER + 2. - total_h, width),
            Some(More::Context { x, y, .. }) => {
                let left = (x as f32).clamp(16., WIDTH - width - 16.);
                let top = (y as f32).clamp(16., FOOTER - total_h - 8.);
                (left, top, width)
            }
            None => (0., 0., width),
        }
    }

    fn extra_bounds(&self, i: usize, count: usize) -> [f32; 4] {
        let (x, top, width) = self.flyout_origin(count);
        let row_h = self.flyout_row_height();
        let y = top + self.flyout_header_height() + i as f32 * row_h + self.flyout_row_gap(i);
        [x, y, x + width, y + row_h]
    }

    fn target(&self, point: POINT) -> Option<Target> {
        let (x, y) = self.window.local(point)?;
        let hit = |b: [f32; 4]| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y);
        let more = self.more_rows();
        if let Some((_, (target, _, _))) = more
            .iter()
            .enumerate()
            .find(|(i, _)| hit(self.extra_bounds(*i, more.len())))
        {
            return Some(*target);
        }
        for (target, bounds) in [
            (Target::Account, self.account_bounds()),
            (Target::FooterExplorer, FOOTER_EXPLORER),
            (Target::FooterSettings, FOOTER_SETTINGS),
            (Target::Power, POWER),
        ] {
            if !self.search_only && hit(bounds) {
                return Some(target);
            }
        }
        if self.more.is_some() {
            return None;
        }
        if !self.query.is_empty() && hit(self.clear_bounds()) {
            return Some(Target::Clear);
        }
        if self.search_only && self.search_filter != SearchFilter::All && hit(SPOTLIGHT_FILTER_CHIP) {
            return Some(Target::Filter(self.search_filter.next()));
        }
        if hit(self.search_bounds()) {
            return Some(Target::Query);
        }
        if self.spotlight_compact() {
            return None;
        }
        if !self.search_only && self.searching() {
            for filter in SearchFilter::ALL {
                if hit(filter.bounds()) {
                    return Some(Target::Filter(filter));
                }
            }
        } else if !self.search_only && hit(SCOPE) {
            return Some(if self.all {
                Target::Pinned
            } else {
                Target::All
            });
        }
        if self.show_quick_strip() {
            for (index, action) in QuickAction::ALL.iter().enumerate() {
                if hit(QuickAction::bounds(index)) {
                    return Some(Target::Quick(*action));
                }
            }
        }
        (0..self.page())
            .find(|i| self.offset + i < self.results.len() && hit(self.cell(*i)))
            .map(|i| Target::Item(self.offset + i))
    }

    fn feedback(&self, target: Target, selected: bool) -> [u8; 4] {
        let base = if self.window.light { 0 } else { 255 };
        let alpha = if self.down == Some(target) {
            if self.window.light { 34 } else { 46 }
        } else if self.hover == Some(target) || selected {
            if self.window.light { 18 } else { 24 }
        } else {
            0
        };
        [base, base, base, alpha]
    }

    fn subtle_fill(&self) -> [u8; 4] {
        if self.window.light {
            [0, 0, 0, 12]
        } else {
            [255, 255, 255, 14]
        }
    }

    fn subtle_stroke(&self) -> [u8; 4] {
        if self.window.light {
            [0, 0, 0, 22]
        } else {
            [255, 255, 255, 26]
        }
    }

    fn paint(&mut self) -> Result<()> {
        if self.search_only {
            return self.paint_spotlight();
        }
        self.request_visible_icons();
        self.window.surface()?;
        let p = &self.window;
        let light = p.light;
        let accent = self.accent();
        let [title_font, item_font, small, centered, tile_label, badge_font] = &self.fonts;
        let ink = p.ink();
        let quiet = p.muted();
        let subtle_fill = self.subtle_fill();
        let subtle_stroke = self.subtle_stroke();

        // Search pill
        let search_bg = search_edit::bg(light);
        p.tile(SEARCH, 19., search_bg);
        let search_active = !self.query.is_empty() || self.hover == Some(Target::Query);
        let search_border = if search_active {
            [accent[0], accent[1], accent[2], if light { 96 } else { 78 }]
        } else {
            subtle_stroke
        };
        p.stroke(SEARCH, 19., search_border);
        let search_icon_color = if !self.query.is_empty() {
            accent
        } else {
            [178, 186, 198, 255]
        };
        self.glyphs.search.draw(
            &p.canvas,
            p.point([44., 43.]),
            p.pixel(14.),
            graphics::rgba_color(search_icon_color),
            p.pixel(1.5),
        );
        if !self.query.is_empty() {
            p.tile(CLEAR, 12., subtle_fill);
            p.tile(CLEAR, 12., self.feedback(Target::Clear, false));
            self.glyphs.clear.draw(
                &p.canvas,
                p.point([CLEAR[0] + 12., CLEAR[1] + 12.]),
                p.pixel(10.),
                graphics::rgba_color(quiet),
                p.pixel(1.4),
            );
        }

        // Header / Filter bar
        let searching = self.searching();
        if searching {
            let track = [PAD - 3., 74., PAD + 221., 106.];
            p.tile(
                track,
                16.,
                if light { [0, 0, 0, 10] } else { [0, 0, 0, 38] },
            );
            p.stroke(track, 16., subtle_stroke);
            for filter in SearchFilter::ALL {
                let bounds = filter.bounds();
                let active = self.search_filter == filter;
                if active {
                    p.tile(
                        bounds,
                        13.,
                        if light {
                            [255, 255, 255, 232]
                        } else {
                            [255, 255, 255, 28]
                        },
                    );
                    p.stroke(
                        bounds,
                        13.,
                        if light { [0, 0, 0, 22] } else { [255, 255, 255, 34] },
                    );
                } else {
                    p.tile(bounds, 13., self.feedback(Target::Filter(filter), false));
                }
                p.text(
                    filter.label(),
                    bounds,
                    if active { ink } else { quiet },
                    badge_font,
                );
            }
        } else {
            let label = if self.catalog_job.is_none()
                && self
                    .catalog
                    .as_ref()
                    .and_then(|catalog| catalog.pinned.as_ref())
                    .is_none()
            {
                "Dock 固定"
            } else {
                "已固定"
            };
            let title = if self.all { "全部应用" } else { label };
            let target = if self.all { Target::Pinned } else { Target::All };
            p.text(title, [PAD + 2., 76., 180., 104.], ink, title_font);
            if !self.results.is_empty() {
                let count_x = if self.all || label == "Dock 固定" {
                    PAD + 74.
                } else {
                    PAD + 56.
                };
                let pill = [count_x, 82., count_x + 28., 98.];
                p.tile(pill, 8., subtle_fill);
                p.text(&self.results.len().to_string(), pill, quiet, badge_font);
            }
            p.tile(SCOPE, 12., subtle_fill);
            p.tile(SCOPE, 12., self.feedback(target, false));
            p.stroke(SCOPE, 12., [255, 255, 255, 20]);
            if self.all {
                self.glyphs.chevron_left.draw(
                    &p.canvas,
                    p.point([SCOPE[0] + 15., (SCOPE[1] + SCOPE[3]) * 0.5]),
                    p.pixel(9.5),
                    graphics::rgba_color(quiet),
                    p.pixel(1.45),
                );
                p.text(
                    "返回",
                    [SCOPE[0] + 12., SCOPE[1], SCOPE[2] - 4., SCOPE[3]],
                    ink,
                    centered,
                );
            } else {
                p.text(
                    "全部应用",
                    [SCOPE[0] + 4., SCOPE[1], SCOPE[2] - 18., SCOPE[3]],
                    ink,
                    centered,
                );
                self.glyphs.chevron_right.draw(
                    &p.canvas,
                    p.point([SCOPE[2] - 14., (SCOPE[1] + SCOPE[3]) * 0.5]),
                    p.pixel(9.5),
                    graphics::rgba_color(quiet),
                    p.pixel(1.45),
                );
            }
        }

        // Empty state
        if self.results.is_empty() {
            let label = if self.search_only && self.query.trim().is_empty() {
                if self.search_filter == SearchFilter::Files { "输入文件名开始搜索" }
                else if self.catalog_job.is_some() { "正在读取 Windows 应用…" }
                else { "输入关键词搜索应用、设置和文件" }
            } else if self.catalog_job.is_some() && !searching {
                "正在读取 Windows 应用…"
            } else if self.index_due.is_some() || self.index_job.is_some() {
                if self.everything {"正在搜索 Everything…"} else {"正在搜索 Windows 索引…"}
            } else if self.index_failed {
                self.fallback.unwrap_or("Windows 索引不可用")
            } else if searching {
                "没有匹配的应用、设置或文件"
            } else if self.all {
                "没有可用的应用"
            } else {
                "没有固定项目"
            };
            p.text(
                label,
                [PAD + 2., CONTENT_TOP + 12., WIDTH - PAD, CONTENT_TOP + 54.],
                quiet,
                item_font,
            );
        }

        // Grid or List items
        let grid = self.grid();
        for (i, row) in self
            .results
            .iter()
            .skip(self.offset)
            .take(self.page())
            .enumerate()
        {
            let bounds = self.cell(i);
            let item_index = self.offset + i;
            let target = Target::Item(item_index);
            let selected = self.selection == Some(item_index);
            let hovered = self.hover == Some(target);
            let bg = self.feedback(target, selected);
            if bg[3] > 0 {
                p.tile(bounds, 10., bg);
                if selected || hovered {
                    let border = if selected {
                        if light {
                            [0, 0, 0, 24]
                        } else {
                            [255, 255, 255, 28]
                        }
                    } else {
                        subtle_stroke
                    };
                    p.stroke(bounds, 10., border);
                }
            }
            if !grid && selected {
                p.tile(
                    [bounds[0] + 3., bounds[1] + 9., bounds[0] + 6., bounds[3] - 9.],
                    1.5,
                    accent,
                );
            }

            let [icon_x, icon_y, icon_size] = if grid {
                [bounds[0] + 29., bounds[1] + 10., 34.]
            } else {
                [bounds[0] + 13., bounds[1] + 8.5, 22.]
            };
            let key = (
                row.app.launch_item.clone(),
                p.pixel(icon_size).round().max(1.) as u32,
            );
            if let Some(Some(bitmap)) = self.icons.get(&key) {
                let size = unsafe { bitmap.GetPixelSize() };
                let [x, y] = p.point([icon_x, icon_y]);
                let width = size.width as f32;
                let height = size.height as f32;
                let left = (x + (p.pixel(icon_size) - width) * 0.5).round();
                let top = (y + (p.pixel(icon_size) - height) * 0.5).round();
                p.canvas
                    .bitmap(bitmap, [left, top, left + width, top + height]);
            } else {
                let center_pt = p.point([icon_x + icon_size * 0.5, icon_y + icon_size * 0.5]);
                match row.kind {
                    Kind::Setting => {
                        self.glyphs.settings.draw(
                            &p.canvas,
                            center_pt,
                            p.pixel(16.),
                            graphics::rgba_color(accent),
                            p.pixel(1.35),
                        );
                    }
                    Kind::File => {
                        self.glyphs.file.draw(
                            &p.canvas,
                            center_pt,
                            p.pixel(16.),
                            graphics::rgba_color(quiet),
                            p.pixel(1.35),
                        );
                    }
                    Kind::App => {
                        let letter = row.app.name.chars().next().unwrap_or('•').to_string();
                        p.tile(
                            [icon_x, icon_y, icon_x + icon_size, icon_y + icon_size],
                            if grid { 8. } else { 6. },
                            subtle_fill,
                        );
                        p.text(
                            &letter,
                            [icon_x, icon_y, icon_x + icon_size, icon_y + icon_size],
                            quiet,
                            centered,
                        );
                    }
                }
            }

            if grid {
                p.text(
                    &row.app.name,
                    [bounds[0] + 3., bounds[1] + 48., bounds[2] - 3., bounds[3] - 2.],
                    ink,
                    tile_label,
                );
            } else {
                let right_limit = if searching {
                    bounds[2] - 66.
                } else {
                    bounds[2] - 12.
                };
                if let Some(subtitle) = &row.subtitle {
                    p.text(
                        &row.app.name,
                        [bounds[0] + 46., bounds[1] + 2., right_limit, bounds[1] + 21.],
                        ink,
                        item_font,
                    );
                    p.text(
                        subtitle,
                        [bounds[0] + 46., bounds[1] + 20., right_limit, bounds[3] - 2.],
                        quiet,
                        small,
                    );
                } else {
                    p.text(
                        &row.app.name,
                        [bounds[0] + 46., bounds[1], right_limit, bounds[3]],
                        ink,
                        item_font,
                    );
                }
                if searching {
                    let pill = [bounds[2] - 54., bounds[1] + 9., bounds[2] - 10., bounds[3] - 9.];
                    match row.kind {
                        Kind::App => {
                            let label_color = if selected || hovered { quiet } else { [quiet[0], quiet[1], quiet[2], 165] };
                            p.text(row.kind.label(), pill, label_color, badge_font);
                        }
                        Kind::Setting => {
                            p.tile(pill, 6., [accent[0], accent[1], accent[2], if light { 28 } else { 26 }]);
                            p.text(row.kind.label(), pill, accent, badge_font);
                        }
                        Kind::File => {
                            let sky = if light { [30, 118, 210, 255] } else { [131, 194, 255, 255] };
                            p.tile(pill, 6., [sky[0], sky[1], sky[2], if light { 26 } else { 26 }]);
                            p.text(row.kind.label(), pill, sky, badge_font);
                        }
                    }
                }
            }
        }

        // Quick Access strip when pinned apps fit in <= 3 rows (eliminates empty void)
        if self.show_quick_strip() {
            p.tile([PAD, 368., WIDTH - PAD, 369.], 0., subtle_stroke);
            p.text("快速访问", [PAD + 2., 376., 180., 396.], quiet, small);
            for (index, action) in QuickAction::ALL.iter().enumerate() {
                let bounds = QuickAction::bounds(index);
                let target = Target::Quick(*action);
                p.tile(bounds, 10., subtle_fill);
                let fb = self.feedback(target, false);
                if fb[3] > 0 {
                    p.tile(bounds, 10., fb);
                }
                if self.hover == Some(target) {
                    p.stroke(bounds, 10., subtle_stroke);
                }
                self.glyphs.quick(*action).draw(
                    &p.canvas,
                    p.point([bounds[0] + 20., bounds[1] + 21.]),
                    p.pixel(15.),
                    graphics::rgba_color(if self.hover == Some(target) { accent } else { quiet }),
                    p.pixel(1.35),
                );
                p.text(
                    action.label(),
                    [bounds[0] + 34., bounds[1], bounds[2] - 6., bounds[3]],
                    ink,
                    small,
                );
            }
        }

        // Scrollbar
        if let Some(thumb) = self.scrollbar_thumb() {
            let color = if self.scroll_drag.is_some() || self.scroll_hover {
                [accent[0], accent[1], accent[2], 180]
            } else if light {
                [40, 48, 60, 52]
            } else {
                [222, 229, 235, 56]
            };
            p.tile(thumb, 2., color);
        }

        // Footer divider & index status
        if !self.search_only {
            p.tile([PAD, FOOTER, WIDTH - PAD, FOOTER + 1.], 0., subtle_stroke);
        }
        if searching && (self.index_failed || self.fallback.is_some()) {
            let note = if let Some(reason) = self.fallback {
                format!(
                    "{} · {}",
                    reason,
                    if self.index_failed {
                        "索引也不可用"
                    } else {
                        "已回退到 Windows 索引"
                    }
                )
            } else {
                "文件索引不可用".to_string()
            };
            let note_y = if self.search_only {
                self.window.height - 22.
            } else {
                FOOTER - 17.
            };
            p.text(
                &note,
                [PAD + 2., note_y, WIDTH - PAD, note_y + 15.],
                quiet,
                small,
            );
        }

        if !self.search_only {
            // Account button
            let account = self.account_bounds();
            p.tile(
                account,
                10.,
                self.feedback(Target::Account, self.more == Some(More::Account)),
            );
            let avatar = [account[0] + 6., FOOTER + 16., account[0] + 38., FOOTER + 48.];
            if let Some(bitmap) = &self.avatar {
                p.canvas.rounded_bitmap(bitmap, p.rect(avatar), p.pixel(16.));
                p.stroke(avatar, 16., [255, 255, 255, 36]);
            } else {
                p.tile(avatar, 16., [accent[0], accent[1], accent[2], 42]);
                let initial = self.user.chars().next().unwrap_or('?').to_string();
                p.text(&initial, avatar, accent, centered);
            }
            p.text(
                &self.user,
                [account[0] + 48., FOOTER + 12., account[2] - 10., FOOTER + 52.],
                ink,
                item_font,
            );

            // Footer quick actions: Explorer, Settings, Power
            for (target, bounds, glyph, active) in [
                (Target::FooterExplorer, FOOTER_EXPLORER, &self.glyphs.folder, false),
                (Target::FooterSettings, FOOTER_SETTINGS, &self.glyphs.settings, false),
                (Target::Power, POWER, &self.glyphs.power, self.more == Some(More::Power)),
            ] {
                let fb = self.feedback(target, active);
                if fb[3] > 0 {
                    p.tile(bounds, 9., fb);
                }
                if active || self.hover == Some(target) {
                    p.stroke(bounds, 9., subtle_stroke);
                }
                let cx = (bounds[0] + bounds[2]) * 0.5;
                let cy = (bounds[1] + bounds[3]) * 0.5;
                glyph.draw(
                    &p.canvas,
                    p.point([cx, cy]),
                    p.pixel(16.),
                    graphics::rgba_color(if active { accent } else { ink }),
                    p.pixel(1.4),
                );
            }
        }

        // Flyout menu (Account / Power / Right-click Context)
        let more_rows = self.more_rows();
        if !more_rows.is_empty() {
            let (fx, fy, fw) = self.flyout_origin(more_rows.len());
            let last = self.extra_bounds(more_rows.len() - 1, more_rows.len());
            let bounds = [fx - 4., fy - 4., fx + fw + 4., last[3] + 4.];
            // Soft multi-layer elevation shadow
            p.tile(
                [bounds[0] - 5., bounds[1] - 1., bounds[2] + 5., bounds[3] + 8.],
                14.,
                [0, 0, 0, 42],
            );
            p.tile(
                [bounds[0] - 2.5, bounds[1], bounds[2] + 2.5, bounds[3] + 4.],
                12.5,
                [0, 0, 0, 68],
            );
            p.tile(
                [bounds[0] - 1., bounds[1], bounds[2] + 1., bounds[3] + 1.5],
                11.,
                [0, 0, 0, 92],
            );
            p.tile(bounds, 10., [34, 37, 45, 254]);
            p.stroke(bounds, 10., [255, 255, 255, 36]);

            if self.more == Some(More::Account) {
                let header_avatar = [fx + 6., fy + 6., fx + 36., fy + 36.];
                if let Some(bitmap) = &self.avatar {
                    p.canvas
                        .rounded_bitmap(bitmap, p.rect(header_avatar), p.pixel(15.));
                    p.stroke(header_avatar, 15., [255, 255, 255, 42]);
                } else {
                    p.tile(header_avatar, 15., [accent[0], accent[1], accent[2], 44]);
                    let initial = self.user.chars().next().unwrap_or('?').to_string();
                    p.text(&initial, header_avatar, accent, centered);
                }
                let text_x = fx + 44.;
                let text_r = fx + fw - 4.;
                p.text(&self.user, [text_x, fy + 4., text_r, fy + 22.], ink, item_font);
                let sub = self.user_account.as_deref().unwrap_or("已登录账户");
                p.text(sub, [text_x, fy + 20., text_r, fy + 37.], quiet, small);
                p.tile([fx + 4., fy + 43., fx + fw - 4., fy + 44.], 0., [255, 255, 255, 20]);
            }

            for (index, (target, label, icon)) in more_rows.iter().enumerate() {
                if self.more == Some(More::Account) && index == 2 {
                    let sep_y = self.extra_bounds(index, more_rows.len())[1] - 4.;
                    p.tile([fx + 4., sep_y, fx + fw - 4., sep_y + 1.], 0., [255, 255, 255, 18]);
                }
                let b = self.extra_bounds(index, more_rows.len());
                let hovered = self.hover == Some(*target);
                let danger = matches!(
                    target,
                    Target::Session(SessionAction::SignOut | SessionAction::Shutdown)
                );
                let hover_fill = if danger && hovered {
                    [239, 92, 92, 34]
                } else {
                    self.feedback(*target, false)
                };
                p.tile(b, 7., hover_fill);
                let icon_color = if hovered {
                    if danger {
                        [248, 128, 128, 255]
                    } else {
                        accent
                    }
                } else {
                    quiet
                };
                let label_color = if danger && hovered {
                    [252, 165, 165, 255]
                } else {
                    ink
                };
                self.glyphs.flyout(*icon).draw(
                    &p.canvas,
                    p.point([b[0] + 15., (b[1] + b[3]) * 0.5]),
                    p.pixel(13.),
                    graphics::rgba_color(icon_color),
                    p.pixel(1.35),
                );
                let has_shortcut = *target == Target::Session(SessionAction::Lock);
                let text_right = if has_shortcut { b[2] - 44. } else { b[2] - 6. };
                p.text(label, [b[0] + 31., b[1], text_right, b[3]], label_color, small);
                if has_shortcut {
                    p.text(
                        "Win+L",
                        [b[2] - 44., b[1], b[2] - 4., b[3]],
                        [130, 138, 150, 220],
                        badge_font,
                    );
                }
            }
        }
        p.canvas.finish()?;
        self.window.show()
    }

    fn item(&self, index: usize) -> Option<Action> {
        let row = self.results.get(index)?;
        Some(if row.kind == Kind::App {
            Action::Launch(row.app.clone())
        } else {
            Action::Open(row.app.launch_item.clone())
        })
    }

    fn quick_action(&self, action: QuickAction) -> Option<Action> {
        let path = match action {
            QuickAction::Desktop => system::quick_folder_path(QuickFolder::Desktop)?,
            QuickAction::Documents => system::quick_folder_path(QuickFolder::Documents)?,
            QuickAction::Downloads => system::quick_folder_path(QuickFolder::Downloads)?,
            QuickAction::Pictures => system::quick_folder_path(QuickFolder::Pictures)?,
            QuickAction::Terminal => "wt.exe".into(),
            QuickAction::Settings => "ms-settings:".into(),
        };
        Some(Action::Open(path))
    }

    fn activate(&mut self, target: Target) -> Option<Action> {
        match target {
            Target::Query => {
                self.more = None;
                self.edit.focus();
            }
            Target::Clear => {
                self.edit.clear();
                self.sync_query(Instant::now());
            }
            Target::Pinned | Target::All => {
                self.all = target == Target::All;
                self.more = None;
                self.filter(false);
            }
            Target::Filter(filter) => {
                self.search_filter = filter;
                self.more = None;
                self.filter(false);
            }
            Target::Quick(action) => return self.quick_action(action),
            Target::FooterExplorer => return Some(Action::Open("explorer.exe".into())),
            Target::FooterSettings => return Some(Action::Open("ms-settings:".into())),
            Target::Account | Target::Power => {
                let next = if target == Target::Account {
                    More::Account
                } else {
                    More::Power
                };
                self.more = (self.more != Some(next)).then_some(next);
            }
            Target::AccountSettings => return Some(Action::Open("ms-settings:yourinfo".into())),
            Target::Session(action) => return Some(Action::Session(action)),
            Target::Item(index) | Target::ContextOpen(index) => return self.item(index),
            Target::ContextAdmin(index) => {
                let row = self.results.get(index)?;
                return Some(Action::LaunchAdmin(row.app.clone()));
            }
            Target::ContextReveal(index) => {
                let row = self.results.get(index)?;
                return reveal_path(row).map(Action::RevealInExplorer);
            }
        }
        None
    }

    pub fn input(&mut self, message: &MSG, point: POINT) -> Result<Option<Action>> {
        let mut action = None;
        match message.message {
            WM_MOUSEMOVE => {
                if let Some(grab) = self.scroll_drag {
                    let (_, y) = self.window.client(point);
                    self.set_scroll_from_y(y, grab);
                } else {
                    let next = self.target(point);
                    let scroll_hover = self.scrollbar_thumb().is_some_and(|thumb| {
                        self.window.local(point).is_some_and(|(x, y)| {
                            (thumb[0] - 4. ..= thumb[2] + 4.).contains(&x)
                                && (thumb[1]..=thumb[3]).contains(&y)
                        })
                    });
                    if next == self.hover && scroll_hover == self.scroll_hover {
                        return Ok(None);
                    }
                    self.hover = next;
                    self.scroll_hover = scroll_hover;
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(thumb) = self.scrollbar_thumb()
                    && let Some((x, y)) = self.window.local(point)
                    && (thumb[0] - 4. ..= thumb[2] + 4.).contains(&x)
                    && (SCROLL_TRACK_TOP..=SCROLL_TRACK_BOTTOM).contains(&y)
                {
                    let grab = if (thumb[1]..=thumb[3]).contains(&y) {
                        y - thumb[1]
                    } else {
                        (thumb[3] - thumb[1]) * 0.5
                    };
                    self.scroll_drag = Some(grab);
                    self.set_scroll_from_y(y, grab);
                    unsafe {
                        let _ = SetCapture(self.hwnd());
                    }
                } else {
                    let hit = self.target(point);
                    if self.more.is_some() && hit.is_none() {
                        self.more = None;
                        self.down = None;
                    } else {
                        self.down = hit;
                    }
                }
            }
            WM_LBUTTONUP => {
                if self.scroll_drag.take().is_some() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                } else {
                    let previous = self.down.take();
                    if let Some(target) = self.target(point).filter(|hit| Some(*hit) == previous) {
                        action = self.activate(target);
                    } else {
                        self.more = None;
                    }
                }
            }
            WM_RBUTTONUP => {
                self.down = None;
                self.more = None;
                if let Some(Target::Item(index)) = self.target(point)
                    && let Some((x, y)) = self.window.local(point)
                {
                    self.selection = Some(index);
                    self.more = Some(More::Context {
                        index,
                        x: x.round() as i32,
                        y: y.round() as i32,
                    });
                }
            }
            WM_MOUSEWHEEL if self.more.is_none() => {
                let steps = (message.wParam.0 >> 16) as i16 / 120;
                let row = if self.grid() { COLS } else { 3 };
                self.offset = (self.offset as i32 - i32::from(steps) * row as i32)
                    .clamp(0, self.max_offset() as i32) as usize;
            }
            WM_KEYDOWN => {
                if !self.handles_navigation(message) {
                    return Ok(None);
                }
                self.sync_query(Instant::now());
                let key = message.wParam.0 as u16;
                if key == VK_ESCAPE.0 {
                    if self.more.take().is_some() {
                        // Dismiss flyout first
                    } else if !self.query.is_empty() {
                        self.edit.clear();
                        self.sync_query(Instant::now());
                    } else {
                        return Ok(Some(Action::Close));
                    }
                } else if key == VK_RETURN.0 {
                    let target_index = self
                        .selection
                        .or_else(|| (self.searching() && !self.results.is_empty()).then_some(0));
                    return Ok(target_index.and_then(|index| self.item(index)));
                } else if key == VK_TAB.0 {
                    self.more = None;
                    if self.searching() {
                        self.search_filter = self.search_filter.next();
                    } else {
                        self.all = !self.all;
                    }
                    self.filter(false);
                } else {
                    let columns = if self.grid() { COLS as i32 } else { 1 };
                    let page = self.page() as i32;
                    let delta = match key {
                        k if k == VK_UP.0 => -columns,
                        k if k == VK_DOWN.0 => columns,
                        k if k == VK_LEFT.0 && self.grid() => -1,
                        k if k == VK_RIGHT.0 && self.grid() => 1,
                        k if k == VK_PRIOR.0 => -page,
                        k if k == VK_NEXT.0 => page,
                        _ => return Ok(None),
                    };
                    if !self.results.is_empty() && self.more.is_none() {
                        self.selection = Some(self.selection.map_or(self.offset, |index| {
                            (index as i32 + delta).clamp(0, self.results.len() as i32 - 1) as usize
                        }));
                        self.reveal_selection();
                    }
                }
            }
            _ => return Ok(None),
        }
        if action.is_none() {
            self.paint()?;
        }
        Ok(action)
    }

    pub fn handles_navigation(&self, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN || self.edit.composing() {
            return false;
        }
        let key = message.wParam.0 as u16;
        if [
            VK_ESCAPE.0,
            VK_RETURN.0,
            VK_TAB.0,
            VK_UP.0,
            VK_DOWN.0,
            VK_PRIOR.0,
            VK_NEXT.0,
        ]
        .contains(&key)
        {
            return true;
        }
        self.grid() && self.query.is_empty() && (key == VK_LEFT.0 || key == VK_RIGHT.0)
    }

    fn paint_spotlight(&mut self) -> Result<()> {
        let target_h = self.spotlight_height();
        if (self.window.height - target_h).abs() > 0.5 {
            self.window.resize(target_h)?;
        }
        self.request_visible_icons();
        self.window.surface()?;
        let p = &self.window;
        let accent = [72, 148, 255, 255];
        let [_, item_font, small, centered, _, badge_font] = &self.fonts;
        let ink = [244, 247, 252, 255];
        let quiet = [164, 174, 190, 220];
        let subtle_fill = [255, 255, 255, 16];

        // Subtle glass rim highlight & top sheen
        p.stroke([0.5, 0.5, WIDTH - 0.5, p.height - 0.5], 18., [255, 255, 255, 32]);
        p.tile([18., 0.5, WIDTH - 18., 1.5], 0., [255, 255, 255, 42]);

        // Magnifying glass icon directly on translucent glass
        let icon_color = if !self.query.is_empty() {
            [118, 178, 255, 255]
        } else {
            [208, 216, 228, 225]
        };
        self.glyphs.search.draw(
            &p.canvas,
            p.point([32., 32.]),
            p.pixel(21.),
            graphics::rgba_color(icon_color),
            p.pixel(1.85),
        );

        // Right-side controls: optional filter chip + clear or Esc badge
        let has_chip = self.search_filter != SearchFilter::All;
        let text_right = if has_chip {
            SPOTLIGHT_FILTER_CHIP[0] - 10.
        } else if !self.query.is_empty() {
            SPOTLIGHT_CLEAR[0] - 10.
        } else {
            WIDTH - 64.
        };
        if has_chip {
            let chip = SPOTLIGHT_FILTER_CHIP;
            p.tile(chip, 11., [72, 148, 255, 42]);
            p.stroke(chip, 11., [118, 178, 255, 86]);
            p.text(self.search_filter.label(), chip, [176, 214, 255, 255], badge_font);
        }
        if !self.query.is_empty() {
            let c = SPOTLIGHT_CLEAR;
            p.tile(c, 12., subtle_fill);
            let fb = self.feedback(Target::Clear, false);
            if fb[3] > 0 {
                p.tile(c, 12., fb);
            }
            self.glyphs.clear.draw(
                &p.canvas,
                p.point([c[0] + 12., c[1] + 12.]),
                p.pixel(10.),
                graphics::rgba_color(quiet),
                p.pixel(1.45),
            );
        } else {
            let esc = [WIDTH - 54., 21., WIDTH - 20., 43.];
            p.tile(esc, 6., [255, 255, 255, 14]);
            p.stroke(esc, 6., [255, 255, 255, 26]);
            p.text("Esc", esc, [178, 188, 204, 200], badge_font);
        }

        // Direct2D seamless translucent text, selection highlight & breathing caret
        let text_left = 58.;
        let text_top = 12.;
        let text_w = (text_right - text_left).max(40.);
        let text_h = 40.;
        let mut caret_x = text_left;
        if self.query.is_empty() {
            p.text(
                "Spotlight 搜索",
                [text_left, text_top, text_right, text_top + text_h],
                [186, 196, 212, 138],
                &self.spotlight_font,
            );
        } else {
            let utf16: Vec<u16> = self.query.encode_utf16().collect();
            let layout = unsafe {
                self.dwrite.CreateTextLayout(
                    &utf16,
                    &self.spotlight_font,
                    p.pixel(text_w),
                    p.pixel(text_h),
                )
            };
            if let Ok(layout) = layout {
                let (s0, s1) = self.edit.selection();
                let (sel_start, sel_end) = (s0.min(utf16.len()), s1.min(utf16.len()));
                let measure_x = |pos: usize| -> f32 {
                    let (mut px, mut py) = (0f32, 0f32);
                    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
                    let ok = unsafe {
                        layout.HitTestTextPosition(pos as u32, false, &mut px, &mut py, &mut metrics)
                    };
                    if ok.is_ok() {
                        (px / p.scale).clamp(0., text_w)
                    } else {
                        0.
                    }
                };
                let x0 = measure_x(sel_start);
                let x1 = measure_x(sel_end);
                if sel_start != sel_end {
                    let (lo, hi) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
                    p.tile(
                        [text_left + lo, 17., text_left + hi.max(lo + 2.), 47.],
                        5.,
                        [56, 132, 244, 120],
                    );
                }
                caret_x = text_left + x1;
                p.canvas.text_layout(
                    p.point([text_left, text_top]),
                    &layout,
                    graphics::rgba_color(ink),
                );
            } else {
                p.text(
                    &self.query,
                    [text_left, text_top, text_right, text_top + text_h],
                    ink,
                    &self.spotlight_font,
                );
            }
        }
        if self.edit.focused() {
            let alpha = self.spotlight_caret_alpha(Instant::now());
            self.last_caret_alpha = alpha;
            p.tile(
                [caret_x, 19., caret_x + 2., 45.],
                1.,
                [112, 178, 255, alpha],
            );
        }

        if self.spotlight_compact() {
            self.window.canvas.finish()?;
            self.window.show()?;
            self.edit.place(self.hwnd(), self.window.scale, true)?;
            return Ok(());
        }

        // Hairline divider between search bar and results
        p.tile([16., SPOTLIGHT_BAR_HEIGHT, WIDTH - 16., SPOTLIGHT_BAR_HEIGHT + 1.], 0., [255, 255, 255, 22]);

        // Empty state
        if self.results.is_empty() {
            let label = if self.index_due.is_some() || self.index_job.is_some() {
                if self.everything { "正在搜索 Everything…" } else { "正在搜索…" }
            } else if self.index_failed {
                self.fallback.unwrap_or("文件索引不可用")
            } else {
                "没有匹配的结果"
            };
            p.text(
                label,
                [22., SPOTLIGHT_LIST_TOP + 6., WIDTH - 22., SPOTLIGHT_LIST_TOP + 42.],
                quiet,
                item_font,
            );
        } else {
            // Smoothly sliding macOS-style blue selection pill
            if let Some(hl_y) = self.spotlight_selection_y.or_else(|| self.spotlight_target_y()) {
                let pill = [12., hl_y, WIDTH - 12., hl_y + 42.];
                p.tile(pill, 11., [46, 122, 240, 218]);
                p.stroke(pill, 11., [140, 192, 255, 72]);
                p.tile([24., hl_y + 0.5, WIDTH - 24., hl_y + 1.5], 0., [255, 255, 255, 48]);
            }

            // Result rows
            for (i, row) in self
                .results
                .iter()
                .skip(self.offset)
                .take(self.page())
                .enumerate()
            {
                let bounds = self.cell(i);
                let item_index = self.offset + i;
                let target = Target::Item(item_index);
                let selected = self.selection == Some(item_index);
                let hovered = self.hover == Some(target);
                if !selected && hovered {
                    p.tile(bounds, 11., [255, 255, 255, 16]);
                }

                let icon_x = bounds[0] + 12.;
                let icon_y = bounds[1] + 8.;
                let icon_size = 26.;
                let key = (
                    row.app.launch_item.clone(),
                    p.pixel(icon_size).round().max(1.) as u32,
                );
                if let Some(Some(bitmap)) = self.icons.get(&key) {
                    let size = unsafe { bitmap.GetPixelSize() };
                    let [x, y] = p.point([icon_x, icon_y]);
                    let width = size.width as f32;
                    let height = size.height as f32;
                    let left = (x + (p.pixel(icon_size) - width) * 0.5).round();
                    let top = (y + (p.pixel(icon_size) - height) * 0.5).round();
                    p.canvas.bitmap(bitmap, [left, top, left + width, top + height]);
                } else {
                    let center_pt = p.point([icon_x + icon_size * 0.5, icon_y + icon_size * 0.5]);
                    match row.kind {
                        Kind::Setting => {
                            self.glyphs.settings.draw(
                                &p.canvas,
                                center_pt,
                                p.pixel(18.),
                                graphics::rgba_color(if selected { ink } else { accent }),
                                p.pixel(1.45),
                            );
                        }
                        Kind::File => {
                            self.glyphs.file.draw(
                                &p.canvas,
                                center_pt,
                                p.pixel(18.),
                                graphics::rgba_color(if selected { ink } else { quiet }),
                                p.pixel(1.45),
                            );
                        }
                        Kind::App => {
                            let letter = row.app.name.chars().next().unwrap_or('•').to_string();
                            p.tile(
                                [icon_x, icon_y, icon_x + icon_size, icon_y + icon_size],
                                7.,
                                if selected { [255, 255, 255, 42] } else { subtle_fill },
                            );
                            p.text(
                                &letter,
                                [icon_x, icon_y, icon_x + icon_size, icon_y + icon_size],
                                if selected { ink } else { quiet },
                                centered,
                            );
                        }
                    }
                }

                let title_ink = if selected { [255, 255, 255, 255] } else { ink };
                let sub_ink = if selected { [220, 236, 255, 228] } else { quiet };
                let right_limit = bounds[2] - 74.;
                if let Some(subtitle) = &row.subtitle {
                    p.text(
                        &row.app.name,
                        [bounds[0] + 48., bounds[1] + 3., right_limit, bounds[1] + 22.],
                        title_ink,
                        item_font,
                    );
                    p.text(
                        subtitle,
                        [bounds[0] + 48., bounds[1] + 21., right_limit, bounds[3] - 3.],
                        sub_ink,
                        small,
                    );
                } else {
                    p.text(
                        &row.app.name,
                        [bounds[0] + 48., bounds[1], right_limit, bounds[3]],
                        title_ink,
                        item_font,
                    );
                }

                if selected {
                    p.text(
                        "↵",
                        [bounds[2] - 34., bounds[1], bounds[2] - 12., bounds[3]],
                        [235, 245, 255, 220],
                        centered,
                    );
                } else {
                    p.text(
                        row.kind.label(),
                        [bounds[2] - 58., bounds[1], bounds[2] - 12., bounds[3]],
                        [quiet[0], quiet[1], quiet[2], 175],
                        badge_font,
                    );
                }
            }
        }

        // Minimal scrollbar
        if let Some(thumb) = self.scrollbar_thumb() {
            let color = if self.scroll_drag.is_some() || self.scroll_hover {
                [140, 192, 255, 190]
            } else {
                [222, 229, 238, 64]
            };
            p.tile(thumb, 1.75, color);
        }

        if self.index_failed || self.fallback.is_some() {
            let note = if let Some(reason) = self.fallback {
                format!(
                    "{} · {}",
                    reason,
                    if self.index_failed { "索引不可用" } else { "已回退到 Windows 索引" }
                )
            } else {
                "文件索引不可用".to_string()
            };
            let note_y = self.window.height - 20.;
            p.text(&note, [18., note_y, WIDTH - 18., note_y + 15.], quiet, small);
        }

        self.window.canvas.finish()?;
        self.window.show()?;
        self.edit.place(self.hwnd(), self.window.scale, true)?;
        Ok(())
    }

    fn request_visible_icons(&mut self) {
        let size: f32 = if self.grid() {
            34.
        } else if self.search_only {
            26.
        } else {
            22.
        };
        let size = self.window.pixel(size).round().max(1.) as u32;
        let requests: Vec<_> = self
            .results
            .iter()
            .skip(self.offset)
            .take(self.page())
            .map(|row| IconRequest {
                key: (row.app.launch_item.clone(), size),
                row: row.clone(),
            })
            .collect();
        let visible: Vec<_> = requests.iter().map(|request| request.key.clone()).collect();
        if self.visible_icons != visible {
            self.visible_icons = visible;
            let uncached = requests
                .into_iter()
                .filter(|request| !self.icons.contains_key(&request.key))
                .collect();
            let _ = self.icon_requests.send(uncached);
        }
    }

    pub fn session(action: SessionAction) -> Result<()> {
        system::session(action)
    }

    pub(crate) fn capture(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.window.canvas.preview_bmp(path)
    }

    pub fn verification(&self) -> serde_json::Value {
        serde_json::json!({
            "search_only":self.search_only,
            "input_focused":self.edit.focused(),
            "pinned": self.catalog.as_ref().and_then(|catalog| catalog.pinned.as_ref()).map(Vec::len),
            "app_count": self.catalog.as_ref().map(|catalog| catalog.all.len()),
            "windows_index": !self.index_failed && self.index_job.is_none() && self.index_due.is_none(),
            "results": self.results.iter().take(25).map(|row| {
                serde_json::json!({ "name": row.app.name, "type": row.kind.label() })
            }).collect::<Vec<_>>()
        })
    }
}

fn reveal_offset(
    mut offset: usize,
    selection: Option<usize>,
    page: usize,
    max_offset: usize,
    grid: bool,
) -> usize {
    offset = offset.min(max_offset);
    if let Some(index) = selection {
        if index < offset {
            offset = if grid { (index / COLS) * COLS } else { index };
        } else if index >= offset + page {
            offset = index + 1 - page;
            if grid {
                offset = offset.div_ceil(COLS) * COLS;
            }
        }
        offset = offset.min(max_offset);
    }
    offset
}

fn parent_summary(path: &str) -> Option<String> {
    let parent = Path::new(path).parent()?;
    let text = parent.to_string_lossy();
    if text.is_empty() {
        None
    } else {
        Some(text.into_owned())
    }
}

fn reveal_path(row: &Row) -> Option<String> {
    match row.kind {
        Kind::File => Path::new(&row.app.launch_item)
            .is_absolute()
            .then(|| row.app.launch_item.clone()),
        Kind::App => {
            if let Some(image) = &row.app.image_path
                && Path::new(image).is_absolute()
            {
                return Some(image.clone());
            }
            Path::new(&row.app.launch_item)
                .is_absolute()
                .then(|| row.app.launch_item.clone())
        }
        Kind::Setting => None,
    }
}

fn can_run_as_admin(row: &Row) -> bool {
    row.kind == Kind::App && !row.app.launch_item.starts_with("ms-settings:")
}

type IconKey = (String, u32);

struct IconRequest {
    key: IconKey,
    row: Row,
}

fn spawn_icon_loader() -> (
    Sender<Vec<IconRequest>>,
    Receiver<(IconKey, Option<IconPixels>)>,
) {
    let (request, work) = mpsc::channel::<Vec<IconRequest>>();
    let (results, receive) = mpsc::channel();
    thread::spawn(move || {
        if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
            return;
        }
        'worker: while let Ok(batch) = work.recv() {
            let mut batch = batch.into_iter();
            loop {
                for newer in work.try_iter() {
                    batch = newer.into_iter();
                }
                let Some(request) = batch.next() else { break };
                let icon = match request.row.kind {
                    Kind::App => Some(shell::icon(&shell::Tile::new(request.row.app))),
                    Kind::File => shell::file_icon(&request.key.0),
                    Kind::Setting => None,
                };
                let pixels =
                    icon.and_then(|icon| graphics::icon_pixels(icon.0, request.key.1).ok());
                if results.send((request.key, pixels)).is_err() {
                    break 'worker;
                }
            }
        }
        unsafe {
            RoUninitialize();
        }
    });
    (request, receive)
}

fn should_search_files(term: &str) -> bool {
    term.chars().count() >= 2 && (term.chars().count() >= 3 || term.chars().any(|c| !c.is_ascii()))
}

fn word_prefix(text: &str, query: &str) -> bool {
    text.match_indices(query).any(|(offset, _)| {
        text[..offset]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric())
    })
}

fn app_initials(name: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for ch in name.chars() {
        let is_word_start = match prev {
            None => true,
            Some(p) => {
                (!p.is_alphanumeric() && ch.is_alphanumeric())
                    || (p.is_lowercase() && ch.is_uppercase())
                    || (p.is_ascii_alphabetic() && ch.is_ascii_digit())
            }
        };
        if is_word_start && ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
        prev = Some(ch);
    }
    out
}

fn fuzzy_subsequence_score(haystack: &str, needle: &str) -> Option<u16> {
    let h: Vec<char> = haystack.chars().collect();
    let n: Vec<char> = needle.chars().collect();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    let mut hi = 0usize;
    let mut first = 0usize;
    let mut last = 0usize;
    let mut prev_match: Option<usize> = None;
    let mut consecutive = 0usize;
    let mut boundaries = 0usize;
    for (ni, &nc) in n.iter().enumerate() {
        let mut found = None;
        // Prefer a word-boundary or consecutive match if one exists ahead
        let mut fallback = None;
        for j in hi..h.len() {
            if h[j] == nc {
                let is_boundary = j == 0 || !h[j - 1].is_ascii_alphanumeric();
                let is_consec = prev_match.is_some_and(|p| p + 1 == j);
                if is_consec || is_boundary {
                    found = Some(j);
                    break;
                }
                if fallback.is_none() {
                    fallback = Some(j);
                }
            }
        }
        let pos = found.or(fallback)?;
        if ni == 0 {
            first = pos;
        }
        if prev_match.is_some_and(|p| p + 1 == pos) {
            consecutive += 1;
        }
        if pos == 0 || !h[pos - 1].is_ascii_alphanumeric() {
            boundaries += 1;
        }
        last = pos;
        prev_match = Some(pos);
        hi = pos + 1;
    }
    let span = last - first + 1;
    // Reject overly scattered ASCII noise (e.g. "we" matching "Windows PowerShell")
    if needle.is_ascii() {
        if n.len() <= 2 && boundaries < n.len() && consecutive == 0 {
            return None;
        }
        if span > n.len() * 4 + 4 && boundaries < n.len() {
            return None;
        }
    }
    let gap_penalty = (span - n.len()).min(30) as u16;
    let bonus = (consecutive * 2 + boundaries * 2).min(gap_penalty as usize) as u16;
    Some(gap_penalty.saturating_sub(bonus))
}

fn within_one_edit(a: &str, b: &str) -> bool {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len() < 4 || b.len() < 4 {
        return false;
    }
    let diff = a.len().abs_diff(b.len());
    if diff > 1 {
        return false;
    }
    if a.len() == b.len() {
        let mut diffs = Vec::new();
        for i in 0..a.len() {
            if a[i] != b[i] {
                diffs.push(i);
                if diffs.len() > 2 {
                    return false;
                }
            }
        }
        return match diffs.as_slice() {
            [_] => true,
            [i, j] => *j == *i + 1 && a[*i] == b[*j] && a[*j] == b[*i], // transposition
            _ => false,
        };
    }
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    let (mut i, mut j, mut skipped) = (0, 0, false);
    while i < short.len() && j < long.len() {
        if short[i] == long[j] {
            i += 1;
            j += 1;
        } else if skipped {
            return false;
        } else {
            skipped = true;
            j += 1;
        }
    }
    true
}

fn typo_match(text: &str, query: &str) -> bool {
    if query.chars().count() < 4 || !query.is_ascii() {
        return false;
    }
    text.split(|c: char| !c.is_alphanumeric())
        .any(|token| within_one_edit(token, query))
}

fn app_rank(app: &App, query: &str, words: &[&str]) -> Option<u16> {
    let name = app.name.to_lowercase();
    let initials = app_initials(&app.name);
    let alias = match app.name.as_str() {
        "微信" | "微信电脑版" => "wechat weixin wx",
        "文件资源管理器" => "explorer file explorer zyglq",
        "网易云音乐" => "netease cloudmusic music wyy wangyiyun",
        "设置" => "settings config sz shezhi",
        "计算器" => "calc calculator jsq jisuanqi",
        "记事本" => "notepad note jsb jishiben",
        "任务管理器" => "taskmgr task manager rwglq",
        "控制面板" => "control panel kzmb",
        "截图工具" => "snipping screenshot jt jietu",
        "终端" => "terminal wt powershell cmd zd zhongduan",
        "夸克" | "夸克网盘" => "quark qk kuake",
        "小黑盒" => "heybox xhh xiaoheihe",
        "迅雷游戏助手" => "xunlei xl thunder",
        _ if name.starts_with("visual studio code") => "vs code vscode",
        _ if name.starts_with("microsoft edge") => "edge msedge browser 浏览器",
        _ if name.starts_with("google chrome") => "chrome browser 浏览器",
        _ => "",
    };
    let image = app
        .image_path
        .as_deref()
        .and_then(|path| Path::new(path).file_stem())
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .to_lowercase();

    let compact_query: String = query.chars().filter(|c| !c.is_whitespace()).collect();
    let rank = if name == query {
        0
    } else if name.starts_with(query) {
        10
    } else if !alias.is_empty() && word_prefix(alias, query) {
        20
    } else if words.iter().all(|word| word_prefix(&name, word)) {
        30
    } else if compact_query.chars().count() >= 2 && initials.starts_with(&compact_query) {
        36
    } else if words.iter().all(|word| name.contains(word))
        && (!query.is_ascii() || query.chars().count() >= 3)
    {
        45
    } else if !alias.is_empty() && words.iter().all(|word| alias.contains(word)) {
        50
    } else if !image.is_empty() && words.iter().all(|word| word_prefix(&image, word)) {
        55
    } else if let Some(score) = fuzzy_subsequence_score(&name, &compact_query) {
        60 + score
    } else if !alias.is_empty()
        && let Some(score) = fuzzy_subsequence_score(alias, &compact_query)
    {
        70 + score
    } else if !image.is_empty()
        && compact_query.chars().count() >= 3
        && let Some(score) = fuzzy_subsequence_score(&image, &compact_query)
    {
        80 + score
    } else if typo_match(&name, &compact_query)
        || typo_match(alias, &compact_query)
        || typo_match(&image, &compact_query)
    {
        95
    } else {
        return None;
    };
    let utility = name.contains("卸载") || name.contains("uninstall") || name.contains("帮助");
    Some(rank + if utility { 100 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_queries_match_launcher_names_and_aliases_without_searching_files() {
        let rank = |name, id| app_rank(&App::new(id, name, id), "we", &["we"]);
        assert_eq!(rank("WeGame", "wegame.exe"), Some(10));
        assert_eq!(rank("微信", "Weixin.exe"), Some(20));
        assert_eq!(rank("英雄联盟WeGame版", "league.exe"), Some(30));
        assert_eq!(rank("Windows PowerShell", "powershell.exe"), None);
        assert_eq!(rank("AI 录音笔", "Contoso.Web.App"), None);
        assert!(!matches_words("Power and Battery", &["we"]));
        assert!(!should_search_files("we"));
        assert!(should_search_files("report"));
        assert!(should_search_files("蓝牙"));
    }

    #[test]
    fn fuzzy_search_matches_acronyms_subsequences_chinese_and_typos() {
        let rank = |name, query: &str| {
            let words: Vec<_> = query.split_whitespace().collect();
            app_rank(&App::new(name, name, name), query, &words)
        };
        assert!(rank("WeGame", "wg").is_some());
        assert!(rank("Visual Studio Code", "vsc").is_some());
        assert!(rank("ChatGPT", "cgpt").is_some());
        assert!(rank("DeepSeek", "ds").is_some());
        assert!(rank("Blender 5.2", "bl5").is_some());
        assert!(rank("网易云音乐", "网易音乐").is_some());
        assert!(rank("网易云音乐", "wyy").is_some());
        assert!(rank("文件资源管理器", "资源器").is_some());
        assert!(rank("Google Chrome", "chorme").is_some());
        assert!(rank("Blender 5.2", "blnder").is_some());
        assert!(matches_words("蓝牙和设备 bluetooth", &["蓝牙设备"]));
    }

    #[test]
    fn reveal_offset_scrolls_up_to_row_start_in_grid_mode() {
        assert_eq!(reveal_offset(6, Some(5), 24, 12, true), 0);
        assert_eq!(reveal_offset(12, Some(7), 24, 12, true), 6);
        assert_eq!(reveal_offset(0, Some(25), 24, 12, true), 6);
        assert_eq!(reveal_offset(5, Some(2), 8, 20, false), 2);
    }

    #[test]
    fn search_filter_cycles_and_matches_expected_kinds() {
        assert_eq!(SearchFilter::All.next(), SearchFilter::Apps);
        assert_eq!(SearchFilter::Files.next(), SearchFilter::All);
        assert!(SearchFilter::Apps.matches(Kind::App));
        assert!(!SearchFilter::Apps.matches(Kind::File));
        assert!(SearchFilter::Settings.matches(Kind::Setting));
        assert!(SearchFilter::Files.matches(Kind::File));
    }
}

fn system_job<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Receiver<Option<T>> {
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let result = if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
            let result = job();
            unsafe { RoUninitialize() };
            Some(result)
        } else {
            None
        };
        let _ = send.send(result);
    });
    receive
}

fn matches_words(text: &str, words: &[&str]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|word| {
        if word.is_ascii() && word.len() < 3 {
            word_prefix(&text, word)
        } else {
            text.contains(word) || fuzzy_subsequence_score(&text, word).is_some()
        }
    })
}
