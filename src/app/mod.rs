//! Shared state and window discovery on the UI thread.
use crate::input::drag;
use crate::input::hotkeys;
use crate::input::jump;
use crate::input::shortcut_policy;
use crate::platform::desktop;
use crate::platform::desktop::{Screen, Undo, Window};
use crate::platform::win::*;
use crate::presentation::audience;
use crate::presentation::direct;
use crate::presentation::engine;
use crate::presentation::policy::{Gate, Output, Ticket};
use crate::presentation::project;
use crate::presentation::resolution;
use crate::presentation::review;
use crate::presentation::smart;
use crate::ui::draw::*;
use crate::ui::overlay::anchor as quick_anchor;
use crate::ui::overlay::quick;
use crate::ui::overlay::shell as quick_shell;
use crate::ui::overlay::view as quick_view;
use crate::ui::panel::geometry as panel_geometry;
use crate::windowing::borrow;
mod commands;
mod events;
mod runtime;

pub(crate) use commands::action;
use events::{video, wnd};
pub(crate) use runtime::start;
use std::cell::RefCell;
use std::ptr::null;
use std::time::Instant;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strategy {
    Mirror,
    Project,
    Crop,
}
impl Strategy {
    pub(crate) const ALL: [Self; 3] = [Self::Mirror, Self::Project, Self::Crop];
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Mirror => "同步整窗",
            Self::Project => "移至大屏",
            Self::Crop => "框选区域",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Mode(u8),
    Simple,
    WindowMenu,
    BorrowLayout(u8),
    BorrowAt(usize),
    ScreenPage,
    Resume,

    StrategyPick(Strategy),
    MatchPrimary,
    ShowController,
    Switch,
    RetryReturn,
    Redraw,
    Select(usize),
    FindBrowser,
    Target(usize),
    Layout(u8),
    Refresh,
    Back,
    Next,
    Go,
    Cast,
    FocusSource,
    Preview,
    Publish,
    Cancel,
    Laser,
    Freeze,
    Black,
    Color,
    Size,
    End,
    Undo,
    Return,
    Keep,
    Pin,
    Expand,
    Hide,
    Follow,
    Recall,
    Drag,
    Quick(quick_view::Cmd),
    QuickMenu,
    Settings,
    EditShortcut(hotkeys::Hotkey),
}
pub(crate) struct Beam {
    pub(crate) session: direct::Session,
    pub(crate) renderer: Option<Box<engine::Engine>>,
    pub(crate) project: Option<project::Stage>,
    pub(crate) strategy: Strategy,
    pub(crate) crop_ready: bool,
    pub(crate) outline: Option<review::Outline>,
    pub(crate) hwnd: H,
    pub(crate) source: Window,
    pub(crate) ticket: Ticket,
    pub(crate) started: Instant,
    pub(crate) ready: bool,
}
impl Drop for Beam {
    fn drop(&mut self) {
        drop(self.project.take());
        drop(self.outline.take());
        hide(self.hwnd);
        drop(self.renderer.take());
        destroy(self.hwnd);
    }
}
impl Beam {
    pub(crate) fn engine(&mut self) -> &mut engine::Engine {
        self.renderer.as_deref_mut().expect("live renderer")
    }
}
pub(crate) struct App {
    pub(crate) quick: quick::Quick,
    pub(crate) picker_open: bool,
    pub(crate) screen_page: usize,
    pub(crate) hwnd: H,
    pub(crate) screens: Vec<Screen>,
    pub(crate) target: usize,
    pub(crate) mode: u8,
    pub(crate) layout: u8,
    pub(crate) strategy: Strategy,
    pub(crate) match_primary: bool,
    pub(crate) smart_size: Option<(i32, i32)>,
    pub(crate) display_lease: Option<resolution::Lease>,
    pub(crate) mode_change: Option<Instant>,
    pub(crate) follow: bool,
    pub(crate) list: Vec<Window>,
    pub(crate) selection: usize,
    pub(crate) page: usize,
    pub(crate) hits: Vec<(R, Action)>,
    pub(crate) over: Option<Action>,
    pub(crate) pressed: Option<Action>,
    pub(crate) gate: Gate,
    pub(crate) live: Option<Beam>,
    pub(crate) prep: Option<Beam>,
    pub(crate) guard: H,
    pub(crate) audience: Option<audience::Audience>,
    pub(crate) project_return: Option<Undo>,
    pub(crate) smart_returns: smart::Returns,
    pub(crate) small: H,
    pub(crate) pen: bool,
    pub(crate) ink: usize,
    pub(crate) large: bool,
    pub(crate) down: bool,
    pub(crate) pinned: bool,
    pub(crate) compact: bool,
    pub(crate) tray: bool,
    pub(crate) taskbar: u32,
    pub(crate) note: String,
    pub(crate) updater: crate::update::Updater,
    pub(crate) preview_failed: bool,
    pub(crate) loan: Option<Undo>,
    pub(crate) borrow: borrow::Borrow,
    pub(crate) undo: Option<Undo>,
    pub(crate) drag: bool,
    pub(crate) last_check: Instant,
}
thread_local! {
    pub(crate) static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static PAINT_AGAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) const CHANGE: u32 = 0x8000 + 62;
pub(crate) const COMMAND: u32 = 0x8000 + 63;
pub(crate) const REDRAW_PANEL: u32 = 0x8000 + 64;
pub(crate) fn primary(s: &[Screen]) -> usize {
    s.iter().position(|x| x.primary).unwrap_or_default()
}
pub(crate) fn screen_name(i: usize, s: &Screen) -> String {
    if s.primary {
        "主屏".into()
    } else {
        format!("扩展屏 {}", i + 1)
    }
}
pub(crate) fn center(h: H) -> [i32; 2] {
    let [l, t, r, b] = winrect(h);
    [(l + r) / 2, (t + b) / 2]
}
pub(crate) fn different(a: &[Screen], b: &[Screen]) -> bool {
    a.len() != b.len() || a.iter().zip(b).any(|(x, y)| !x.same_output(y))
}
pub(crate) fn physically_separate(a: R, b: R) -> bool {
    a[2] <= b[0] || a[3] <= b[1] || a[0] >= b[2] || a[1] >= b[3]
}
// GetWindowRect includes invisible resize borders on maximized windows.
pub(crate) fn visible_bounds(h: H) -> R {
    let mut bounds: R = [0; 4];
    let hr = unsafe {
        DwmGetWindowAttribute(
            h,
            9,
            std::ptr::from_mut(&mut bounds).cast(),
            std::mem::size_of::<R>() as u32,
        )
    };
    if hr >= 0 && bounds[0] < bounds[2] && bounds[1] < bounds[3] {
        bounds
    } else {
        winrect(h)
    }
}

impl App {
    fn new(hwnd: H) -> Self {
        let screens = desktop::screens();
        let target = screens.iter().position(|s| !s.primary).unwrap_or(0);
        let mut a = Self {
            quick: quick::Quick::default(),
            picker_open: false,
            screen_page: 0,
            hwnd,
            screens,
            target,
            mode: 0,
            layout: 0,
            strategy: Strategy::Mirror,
            match_primary: false,
            smart_size: None,
            display_lease: None,
            mode_change: None,
            follow: false,
            list: vec![],
            selection: 0,
            page: 0,
            hits: vec![],
            over: None,
            pressed: None,
            gate: Gate::default(),
            live: None,
            prep: None,
            guard: 0,
            audience: None,
            project_return: None,
            smart_returns: smart::Returns::default(),
            small: 0,
            pen: true,
            ink: 0,
            large: false,
            down: false,
            pinned: false,
            compact: false,
            tray: false,
            taskbar: 0,
            preview_failed: false,
            note: "选择窗口，点目标屏直接送出。".into(),
            updater: crate::update::Updater::default(),
            loan: None,
            borrow: borrow::Borrow::default(),
            undo: None,
            drag: false,
            last_check: Instant::now(),
        };
        a.update_smart_size();
        a.refresh_list(unsafe { GetForegroundWindow() });
        a
    }
    pub(crate) fn local(&self) -> usize {
        let [x, y] = center(self.hwnd);
        self.screens
            .iter()
            .position(|s| contains(s.area, x, y))
            .unwrap_or_else(|| primary(&self.screens))
    }
    pub(crate) fn entry(&self) -> Option<&Window> {
        self.list.get(self.selection)
    }
    pub(crate) fn holding(&self) -> bool {
        self.audience.is_some() && matches!(self.gate.output, Output::Frozen(_))
    }
    pub(crate) fn binding(&self) -> bool {
        self.audience.as_ref().is_some_and(|a| a.pending())
    }
    pub(crate) fn label(&self, w: &Window) -> String {
        desktop::source_name(w).to_owned()
    }
    pub(crate) fn active(&self) -> bool {
        self.guard != 0
    }
    pub(crate) fn tell(&mut self, s: impl Into<String>) {
        self.preview_failed = false;
        self.note = s.into();
        invalidate(self.hwnd)
    }
    pub(crate) fn candidates(&self) -> Vec<Window> {
        self.window_list(self.mode == 3)
    }
    pub(crate) fn window_list(&self, presenting: bool) -> Vec<Window> {
        if presenting {
            desktop::presentation_windows()
        } else {
            desktop::windows()
        }
    }
    pub(crate) fn refresh_list(&mut self, prefer: H) {
        let previous = self.entry().filter(|w| w.hwnd == prefer).cloned();
        self.list = self.candidates();
        self.selection = self
            .list
            .iter()
            .position(|w| {
                w.hwnd == prefer
                    && previous
                        .as_ref()
                        .is_none_or(|old| desktop::same_window(w, old))
            })
            .unwrap_or(usize::MAX);
        self.page = if self.entry().is_some() {
            self.selection / 3
        } else {
            0
        };
    }
    pub(crate) fn refresh(&mut self) {
        let screens = desktop::screens();
        if different(&self.screens, &screens) {
            self.borrow_close();
            self.quick_close(false);
            self.toast_hide();
            drag::cancel();
            // A layout change must not release a still-connected audience screen.
            let remaining = self.screens.get(self.target).and_then(|old| {
                let mut ids = screens
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !old.id.is_empty() && s.id == old.id);
                let (idx, _) = ids.next()?;
                ids.next().is_none().then_some(idx)
            });
            self.screens = screens;
            if self.active()
                && let Some(idx) = remaining
            {
                self.target = idx;
                let panel_on_target =
                    !physically_separate(visible_bounds(self.hwnd), self.screens[idx].area);
                if panel_on_target
                    && let Some(other) = self
                        .screens
                        .iter()
                        .enumerate()
                        .find(|(i, s)| {
                            *i != idx && physically_separate(s.area, self.screens[idx].area)
                        })
                        .map(|(_, s)| s.work)
                {
                    let old = winrect(self.hwnd);
                    let w = (old[2] - old[0]).min(other[2] - other[0]);
                    let h = (old[3] - old[1]).min(other[3] - other[1]);
                    place(
                        self.hwnd,
                        [other[2] - w, other[1], other[2], other[1] + h],
                        0,
                        false,
                    );
                }
                if self.target_area().is_ok() {
                    if self.protect() {
                        self.tell("显示布局变化，会议屏已遮屏，请重新投屏。");
                    }
                } else {
                    self.abort_display();
                    self.tell("已失去独立扩展屏，无法继续遮挡。请先断开投影。");
                }
            } else {
                self.abort_display();
                self.target = self
                    .screens
                    .iter()
                    .position(|s| !s.primary)
                    .unwrap_or_default();
                self.tell("显示连接已变化，已停止投屏。请重新选择会议屏。");
            }
        } else {
            self.screens = screens;
        }
        self.update_smart_size();
        self.refresh_list(self.entry().map_or(0, |w| w.hwnd));
        invalidate(self.hwnd);
    }
    pub(crate) fn slot(&self) -> R {
        let mut r = px(
            client(self.hwnd)[2] as f32 / WIDTH as f32,
            if self.reviewing() {
                review::FRAME
            } else {
                SLOT
            },
        );
        let origin = pos(self.hwnd);
        r[0] += origin.x;
        r[1] += origin.y;
        r[2] += origin.x;
        r[3] += origin.y;
        r
    }
    pub(crate) fn fit_panel(&mut self) {
        if let Some(screen) = self.screens.get(self.local()) {
            let rect = panel_geometry::shell(
                screen.work,
                unsafe { GetDpiForWindow(self.hwnd) },
                self.compact,
            );
            if self.permits_panel(rect) {
                place(self.hwnd, rect, 0, false);
            }
        }
    }
    pub(crate) fn mini(&mut self, enabled: bool) {
        let Some(screen) = self.screens.get(self.local()) else {
            return;
        };
        let rect =
            panel_geometry::shell(screen.work, unsafe { GetDpiForWindow(self.hwnd) }, enabled);
        if !self.permits_panel(rect) {
            self.tell("请先将面板移到操作屏。");
            return;
        }
        self.picker_open = false;
        self.compact = enabled;
        let top = if enabled || self.pinned { -1 } else { -2 };
        place(self.hwnd, rect, top, enabled);
        self.mirror();
        invalidate(self.hwnd);
    }
    pub(crate) fn permits_panel(&self, r: R) -> bool {
        (!self.active() && self.prep.is_none())
            || self
                .screens
                .get(self.target)
                .is_some_and(|s| physically_separate(r, s.area))
    }
    pub(crate) fn panel_position(&mut self) {
        if self.direct_pending() {
            return;
        }
        if let Some(p) = &self.prep {
            let area = self.slot();
            if !self.permits_panel(area) || !place(p.hwnd, area, 0, true) || winrect(p.hwnd) != area
            {
                hide(p.hwnd);
                self.cancel();
                self.tell("无法安全放置预览，请在操作屏重新预览。");
            }
        }
    }
    pub(crate) fn remove_small(&mut self) {
        if self.small != 0 {
            unsafe {
                DwmUnregisterThumbnail(self.small);
            }
            self.small = 0
        }
    }
}
