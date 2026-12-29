//! One UI-thread borrow session. Only a deliberate press on our grip captures
//! the pointer. Other windows retain normal mouse, keyboard and drag behavior.
use crate::app::*;
use crate::config as preference;
use crate::input::drag;
use crate::input::hotkeys::{Hotkey, Keys};
use crate::platform::desktop;
use crate::platform::desktop::{Screen, Undo, Window};
use crate::platform::win::*;
use crate::ui::draw::*;
use crate::ui::overlay::anchor as quick_anchor;
use crate::ui::overlay::policy as quick_policy;
use crate::ui::overlay::shell as quick_shell;
use crate::ui::settings;
use crate::windowing::borrow_policy::{self as policy, Pull, Release, scale};
use preference::{Section, Setting};
use std::time::{Duration, Instant};
mod ui;
pub(crate) use ui::Hit;
const CLASS: &str = "MoniHop.Rust.Borrow.1";
const TOOL: u32 = 0x80;
const PASSIVE: u32 = TOOL | 0x08000000;
const TIMER: usize = 89;
const PULL_TIMER: usize = 90;
const DISMISS: u32 = 0x8095;
const REPAINT: u32 = 0x8096;
#[link(name = "user32")]
unsafe extern "system" {
    fn SetCapture(h: H) -> H;
    fn ReleaseCapture() -> i32;
    fn GetCapture() -> H;
    fn SetCursor(h: H) -> H;
    fn TrackMouseEvent(request: *mut LeaveTrack) -> i32;
    fn SetWindowRgn(hwnd: H, rgn: H, redraw: i32) -> i32;
}
#[repr(C)]
struct LeaveTrack {
    size: u32,
    flags: u32,
    hwnd: H,
    time: u32,
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateRoundRectRgn(
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        width: i32,
        height: i32,
    ) -> H;
}
struct Row {
    win: Window,
    source: String,
    app: String,
    hint: String,
}
struct Gesture {
    start: Pt,
    pull: Pull,
    dpi: u32,
    screen_id: String,
    work: R,
    grab_y: i32,
}

fn grip_rect(s: &Screen, right: bool, at: u16, pin: Option<R>) -> R {
    quick_anchor::avoid(
        policy::grip(s.work, right, s.dpi(), at),
        pin,
        s.work,
        scale(8, s.dpi()),
    )
}

#[derive(Default)]
pub(crate) struct Borrow {
    pub(crate) keys: Keys,
    pub(crate) prefs: preference::Prefs,
    pub(crate) grip: H,
    pub(crate) menu: H,
    pub(crate) bar: H,
    pub(crate) peek: H,
    pub(crate) thumb: H,
    pub(crate) right: bool,
    peek_name: String,
    origin: String,
    destination: String,
    list: Vec<Row>,
    offset: usize,
    target: usize,
    target_id: String,
    original_front: H,
    pulling: Option<Gesture>,
    pub(crate) hot: Option<Hit>,
    pressed: Option<Hit>,
    hover_since: Option<Instant>,
    settings: bool,
    resume_quick: Option<(Option<Window>, Option<Window>)>,
    pub(crate) binding: Option<Hotkey>,
    pub(crate) keyboard: Option<Hit>,
    pub(crate) warning: bool,
    pub(crate) message: String,
    pub(crate) open: bool,
    pub(crate) ready: bool,
}
pub(crate) fn register_class() -> bool {
    register(CLASS, procedure)
}
fn ensure(h: &mut H, flags: u32) -> Result<(), String> {
    if *h == 0 {
        *h = quick_shell::window(CLASS, flags)
    }
    if *h == 0 {
        Err("无法创建借窗入口，请从托盘重试。".into())
    } else {
        Ok(())
    }
}
fn display(h: H, r: R) -> Result<(), String> {
    if !viewable(h) || winrect(h) != r {
        if !place(h, r, -1, true) {
            hide(h);
            return Err("无法定位借窗入口，请检查显示器。".into());
        }
        invalidate(h);
    }
    Ok(())
}
fn safe_area(s: &Screen, r: R) -> bool {
    contains(s.work, r[0], r[1])
        && contains(s.work, r[2] - 1, r[3] - 1)
        && r[2] > r[0]
        && r[3] > r[1]
}
fn row_of(hit: Option<Hit>) -> Option<usize> {
    if let Some(Hit::Item(i)) = hit {
        Some(i)
    } else {
        None
    }
}
fn at(h: H, lp: isize) -> Pt {
    let left = pos(h);
    Pt {
        x: left.x + lp as i16 as i32,
        y: left.y + (lp >> 16) as i16 as i32,
    }
}
impl Borrow {
    fn unpeek(&mut self) {
        if self.thumb != 0 {
            unsafe {
                DwmUnregisterThumbnail(self.thumb);
            }
            self.thumb = 0
        }
        hide(self.peek);
        self.hover_since = None;
    }
    fn highlight(&mut self, hit: Option<Hit>) {
        if self.hot == hit {
            return;
        }
        self.unpeek();
        self.hot = hit;
        if row_of(hit).is_some() {
            self.hover_since = Some(Instant::now())
        }
        if self.open {
            invalidate(self.menu)
        } else if viewable(self.bar) {
            invalidate(self.bar)
        }
    }
    fn row_at(&self, pt: Pt) -> Option<usize> {
        if !self.open {
            return None;
        }
        let p = pos(self.menu);
        row_of(ui::hit(self, false, pt.x - p.x, pt.y - p.y))
    }
    fn release(&mut self) {
        unsafe {
            if self.pulling.take().is_some() && self.grip != 0 {
                KillTimer(self.grip, PULL_TIMER);
                invalidate(self.grip);
            }
            if self.grip != 0 && GetCapture() == self.grip {
                ReleaseCapture();
            }
        }
    }
    fn clear(&mut self) {
        self.release();
        self.open = false;
        self.unpeek();
        self.list.clear();
        self.binding = None;
        self.warning = false;
        self.keyboard = None;
        self.settings = false;
        self.resume_quick = None;
        self.pressed = None;
        self.hot = None;
        self.message.clear();
        self.offset = 0;
        if self.menu != 0 {
            unsafe {
                KillTimer(self.menu, TIMER);
            }
            hide(self.menu)
        }
    }
    fn page(&mut self, next: bool) {
        let offset = if next {
            (self.offset + ui::PER).min(self.list.len().saturating_sub(1) / ui::PER * ui::PER)
        } else {
            self.offset.saturating_sub(ui::PER)
        };
        if self.offset != offset {
            self.highlight(None);
            self.pressed = None;
            self.offset = offset;
            invalidate(self.menu)
        }
    }
    fn stop(&mut self) {
        self.ready = false;
        self.clear();
        self.keys.shutdown();
        for h in [
            &mut self.menu,
            &mut self.grip,
            &mut self.peek,
            &mut self.bar,
        ] {
            destroy(std::mem::take(h))
        }
    }
}
impl App {
    pub(crate) fn borrow_overlay_open(&self) -> bool {
        self.borrow.open || self.borrow.pulling.is_some()
    }
    pub(crate) fn borrow_init(&mut self) {
        self.borrow.ready = true;
        if let Err(e) = self.borrow.keys.start(self.hwnd) {
            self.borrow_error(e)
        }
        self.borrow_refresh()
    }
    pub(crate) fn borrow_shutdown(&mut self) {
        self.borrow.stop()
    }
    pub(crate) fn borrow_close(&mut self) {
        if self.borrow_overlay_open() {
            self.borrow.clear()
        }
    }
    fn borrow_error(&mut self, s: String) {
        self.tell(s.clone());
        if !self.active() && self.prep.is_none() {
            self.toast_show(primary(&self.screens), &s, None)
        }
    }
    fn borrow_allowed(&self) -> bool {
        !self.active()
            && self.prep.is_none()
            && self.project_return.is_none()
            && !self.smart_returns.pending()
    }
    pub(crate) fn borrow_refresh(&mut self) {
        self.restore_pins();
        if !self.borrow.ready {
            return;
        }
        if !self.borrow_allowed() {
            self.borrow_close();
            hide(self.borrow.grip);
            hide(self.borrow.bar);
            return;
        }
        if let Some(u) = self.loan.as_ref() {
            let h = u.borrowed_window().hwnd;
            if unsafe { IsWindow(h) } == 0
                || desktop::inspect_presentable(h)
                    .is_some_and(|w| !desktop::same_window(&w, u.borrowed_window()))
            {
                self.finish_loan();
                self.tell("借入窗口已关闭。");
            }
        }
        if self.quick.open() {
            hide(self.borrow.grip);
            hide(self.borrow.bar);
            return;
        }
        if self.borrow_overlay_open() {
            return;
        }
        if let Err(e) = self.borrow_sync() {
            self.tell(e)
        }
    }
    fn borrow_sync(&mut self) -> Result<(), String> {
        let b = &mut self.borrow;
        let fg = unsafe { GetForegroundWindow() };
        if let Some(u) = self.loan.as_ref() {
            hide(b.grip);
            let Some((i, s)) = self
                .screens
                .iter()
                .enumerate()
                .find(|(_, s)| s.id == b.target_id)
                .or_else(|| self.screens.iter().enumerate().find(|(_, s)| s.primary))
            else {
                hide(b.bar);
                return Ok(());
            };
            if quick_shell::fullscreen(fg, s) && fg != u.borrowed_window().hwnd {
                hide(b.bar);
                return Ok(());
            }
            b.target = i;
            let dpi = s.dpi();
            let [l, _, r, d] = s.work;
            let w = scale(ui::BAR, dpi);
            let y = d - scale(66, dpi);
            let x = l + (r - l - w) / 2;
            let rect = quick_anchor::avoid(
                [x, y, x + w, y + scale(50, dpi)],
                self.quick.pin_rect(s),
                s.work,
                scale(8, dpi),
            );
            if !safe_area(s, rect) {
                hide(b.bar);
                return Err("请从托盘送回借窗。".into());
            }
            ensure(&mut b.bar, PASSIVE)?;
            return display(b.bar, rect);
        }
        hide(b.bar);
        if !b.keys.grip() || self.screens.len() < 2 {
            hide(b.grip);
            return Ok(());
        }
        let index = primary(&self.screens);
        let Some(s) = self.screens.get(index) else {
            return Ok(());
        };
        if quick_shell::fullscreen(fg, s)
            || s.id.is_empty()
            || self.screens.iter().filter(|v| v.id == s.id).count() != 1
        {
            hide(b.grip);
            return Ok(());
        }
        let [l, _, r, _] = s.area;
        b.right = self.screens.iter().any(|v| v.area[0] >= r)
            && !self.screens.iter().any(|v| v.area[2] <= l);
        let rect = grip_rect(
            s,
            b.right,
            self.grip_fraction(&s.id),
            self.quick.pin_rect(s),
        );
        let b = &mut self.borrow;
        if !safe_area(s, rect) {
            hide(b.grip);
            return Ok(());
        }
        ensure(&mut b.grip, PASSIVE)?;
        let changed = winrect(b.grip) != rect;
        display(b.grip, rect)?;
        if changed {
            let [_, _, w, h] = client(b.grip);
            // Windows owns the region on success. Failure only removes the rounded ends.
            unsafe {
                let shape = CreateRoundRectRgn(0, 0, w + 1, h + 1, w, w);
                if shape != 0 && SetWindowRgn(b.grip, shape, 1) == 0 {
                    DeleteObject(shape);
                }
            }
            invalidate(b.grip);
        }
        Ok(())
    }
    fn borrow_choices(&self, index: usize) -> Vec<Row> {
        let windows = self.window_list(false);
        let mut rows = vec![];
        for win in windows {
            let Some(i) = desktop::monitor(&win, &self.screens) else {
                continue;
            };
            if i == index {
                continue;
            }
            let source = &self.screens[i];
            if source.id.is_empty()
                || self.screens.iter().filter(|v| v.id == source.id).count() != 1
            {
                continue;
            }
            let [_, top, _, bottom] = source.work;
            let dy = win.rect[1] + win.rect[3] - top - bottom;
            let pos = if win.drag_maximized() {
                "最大化"
            } else if dy.abs() < (bottom - top) / 6 {
                "居中"
            } else if dy < 0 {
                "上方"
            } else {
                "下方"
            };
            let hint = format!(
                "{} · {}  {:02}",
                screen_name(i, source),
                pos,
                rows.len() + 1
            );
            rows.push(Row {
                app: self.label(&win),
                win,
                hint,
                source: source.id.clone(),
            });
        }
        rows
    }
    fn open_borrow(&mut self, p: Pt, edge: bool, settings: bool) -> Result<(), String> {
        if !self.borrow_allowed() {
            return Err("请先结束演示并取回窗口。".into());
        }
        if self.loan.is_some() && !settings {
            self.borrow_refresh();
            return Err("已借入窗口，请先送回或留在这里。".into());
        }
        self.recheck()?;
        let target =
            quick_anchor::at(&self.screens, p).ok_or("无法确认操作屏，请检查扩展模式。")?;
        self.quick_close(false);
        self.toast_hide();
        drag::cancel();
        self.quick.dark = self.pref_dark();
        if settings {
            self.setup_settings(target)
        }
        let list = if settings {
            vec![]
        } else {
            self.borrow_choices(target)
        };
        let s = &self.screens[target];
        let b = &mut self.borrow;
        if !edge {
            b.original_front = unsafe { GetForegroundWindow() }
        }
        b.settings = settings;
        b.list = list;
        b.offset = 0;
        // Preferences may be opened while a loan is outstanding. Never
        // retarget its return bar to the screen that opened settings.
        if !settings {
            b.target = target;
            b.target_id = s.id.clone();
            b.destination = screen_name(target, s);
        } else {
            hide(b.bar)
        }
        b.hot = None;
        b.pressed = None;
        let tall = ui::height(b);
        let rect = if settings {
            crate::input::shortcut_policy::panel(s.work, [p.x, p.y], s.dpi())
        } else if edge {
            policy::menu(s.work, winrect(b.grip), b.right, s.dpi(), tall)
        } else {
            quick_anchor::popup(s, p, policy::WIDTH, tall)
        };
        if !safe_area(s, rect) {
            return Err("操作屏可用空间不足，请从托盘选择借窗口。".into());
        }
        ensure(&mut b.menu, TOOL)?;
        if !edge {
            hide(b.grip)
        }
        b.open = true;
        display(b.menu, rect)?;
        invalidate(b.menu);
        if unsafe { SetTimer(b.menu, TIMER, 55, 0) } == 0 {
            return Err("借窗预览计时器不可用。".into());
        }
        if b.pulling.is_none() {
            unsafe {
                SetForegroundWindow(b.menu);
            }
        }
        Ok(())
    }
    pub(crate) fn shortcut_settings(&mut self) -> Result<(), String> {
        let here = self.quick.here;
        let resume = (self.quick.page != crate::ui::overlay::view::Page::More)
            .then(|| (self.quick.current().cloned(), self.quick.source.clone()));
        let jump = self.quick.mode == 2 && self.quick.page != crate::ui::overlay::view::Page::More;
        let p = self.quick.pointer;
        self.quick_close(true);
        let Some(s) = self.screens.get(here) else {
            return Err("操作屏已改变。".into());
        };
        let point = if contains(s.area, p.x, p.y) {
            p
        } else {
            Pt {
                x: s.work[0] + 32,
                y: s.work[1] + 32,
            }
        };
        self.shortcuts_at(point)?;
        self.borrow.resume_quick = resume;
        self.borrow.prefs.section = if jump { Section::Keys } else { Section::Entry };
        invalidate(self.borrow.menu);
        Ok(())
    }
    pub(crate) fn shortcuts_at(&mut self, p: Pt) -> Result<(), String> {
        let source = if self.borrow.open {
            Some(self.borrow.original_front)
        } else {
            None
        };
        self.borrow.clear();
        self.borrow.prefs.section = if self.mode == 2 {
            Section::Keys
        } else {
            Section::Entry
        };
        if let Err(e) = self.open_borrow(p, false, true) {
            self.borrow.clear();
            self.borrow_refresh();
            return Err(e);
        }
        if let Some(hwnd) = source {
            self.borrow.original_front = hwnd;
        }
        Ok(())
    }
    pub(crate) fn shortcut_open(&self) -> bool {
        self.borrow.open && self.borrow.settings
    }
    pub(crate) fn recording(&self) -> Option<Hotkey> {
        self.borrow.binding
    }

    // System hotkeys arrive as WM_HOTKEY instead of WM_KEYDOWN. In edit mode
    // they only report a duplicate, even when they normally jump the cursor.
    pub(crate) fn shortcut_duplicate(&mut self, received: Hotkey) {
        let b = &mut self.borrow;
        let Some(editing) = b.binding else { return };
        if editing == received {
            b.binding = None;
            b.message = "已保留当前快捷键。".into();
            b.warning = false;
        } else {
            b.warning = true;
            b.message = format!(
                "这个组合键已用于「{}」，请换一个。",
                settings::name(received)
            )
        }
        invalidate(b.menu)
    }
    pub(crate) fn edit_shortcut(&mut self, key: Hotkey) {
        if self.shortcut_open() {
            self.borrow.prefs.section = Section::Keys;
            self.shortcut_click(Hit::Bind(key))
        }
    }
    fn shortcut_click(&mut self, hit: Hit) {
        if hit == Hit::Panel {
            self.close_picker(false);
            self.show_full();
            return;
        }
        if let Hit::Pref(cmd) = hit {
            self.borrow.binding = None;
            let result = self.set_pref(cmd);
            self.borrow.warning = result.is_err();
            self.borrow.message = result.unwrap_or_else(|e| e);
            invalidate(self.borrow.menu);
            return;
        }
        let b = &mut self.borrow;
        b.warning = false;
        b.message.clear();
        let editing = b.binding.take();
        let mut feedback = "设置已保存。";
        let result = match hit {
            Hit::Bind(key) => {
                if editing != Some(key) {
                    b.binding = Some(key);
                    // Ask the foreground window for key events only after an
                    // explicit click. Never poll or hook text typed into other apps.
                    if unsafe { GetForegroundWindow() } != b.menu {
                        unsafe {
                            SetForegroundWindow(b.menu);
                        }
                        if unsafe { GetForegroundWindow() } != b.menu {
                            b.warning = true;
                            b.binding = None;
                            b.message = "请先激活设置窗口，再修改快捷键。".into();
                        }
                    }
                }
                invalidate(b.menu);
                return;
            }
            Hit::Clear(key) => {
                feedback = if key == Hotkey::Borrow && !b.keys.grip() {
                    "已清除借窗快捷键，常驻把手已开启。"
                } else {
                    "已清除快捷键。"
                };
                b.keyboard = Some(Hit::Bind(key));
                b.keys.clear(key)
            }
            Hit::Reset(key) => {
                feedback = "已恢复默认快捷键。";
                b.keys.reset(key)
            }
            Hit::Relative(v) => b.keys.set_relative(v),
            Hit::Grip(v) => b.keys.set_grip(v),
            _ => return,
        };
        match result {
            Ok(()) => b.message = feedback.into(),
            Err(e) => {
                b.message = e;
                b.warning = true
            }
        }
        invalidate(b.menu);
        invalidate(self.hwnd);
    }
    fn shortcut_input(&mut self, key: usize) {
        let b = &mut self.borrow;
        if let Some(target) = b.binding {
            match b.keys.rebind(target, key) {
                Ok(false) => return,
                Ok(true) => {
                    b.message = "快捷键已保存。".into();
                    b.warning = false;
                    b.binding = None;
                    invalidate(self.hwnd)
                }
                Err(e) => {
                    b.warning = true;
                    b.message = e
                }
            }
            invalidate(b.menu);
            return;
        }
        match key {
            9 | 0x26 | 0x28 => {
                let order: Vec<Hit> = settings::controls(b)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect();
                let previous = key == 0x26 || (key == 9 && unsafe { GetAsyncKeyState(0x10) } < 0);
                b.keyboard = quick_policy::navigate(&order, b.keyboard, previous);
                invalidate(b.menu)
            }
            13 | 32 => {
                if let Some(id) = b.keyboard {
                    if id == Hit::Close {
                        self.close_picker(true)
                    } else {
                        self.shortcut_click(id)
                    }
                }
            }
            _ => (),
        }
    }

    pub(crate) fn borrow_key(&mut self, p: Pt) {
        if self.borrow_overlay_open() {
            self.close_picker(true);
            return;
        }
        if self.loan.is_some() {
            self.quick_close(false);
            self.borrow_refresh();
            if viewable(self.borrow.bar) {
                unsafe {
                    SetWindowPos(self.borrow.bar, -1, 0, 0, 0, 0, 0x13);
                }
                invalidate(self.borrow.bar)
            } else if let Err(e) = self.quick_toggle(p, 0, false) {
                self.borrow_error(e)
            }
            return;
        }
        if let Err(e) = self.open_borrow(p, false, false) {
            self.borrow.clear();
            self.borrow_refresh();
            self.borrow_error(e)
        }
    }
    fn close_picker(&mut self, restore: bool) {
        let b = &mut self.borrow;
        let front = unsafe { GetForegroundWindow() };
        if restore
            && (front == b.menu || front == b.grip)
            && b.original_front != 0
            && viewable(b.original_front)
        {
            unsafe {
                SetForegroundWindow(b.original_front);
            }
        }
        let resume = b.resume_quick.take();
        b.clear();
        if restore
            && let Some((pick, src)) = resume
            && self.borrow_allowed()
            && self.recheck().is_ok()
        {
            self.quick.source = src;
            self.quick_list(pick.as_ref());
            if let Err(e) = self.popup_show() {
                self.borrow_error(e)
            }
        }
        self.borrow_refresh()
    }
    fn pull_start(&mut self, p: Pt) -> Result<(), String> {
        if self.borrow.open {
            self.close_picker(true);
            return Ok(());
        }
        if !self.borrow_allowed() || self.loan.is_some() || !self.borrow.keys.grip() {
            return Ok(());
        }
        let Some(s) = self.screens.get(primary(&self.screens)) else {
            return Ok(());
        };
        let b = &mut self.borrow;
        let handle = winrect(b.grip);
        if b.pulling.is_some()
            || !viewable(b.grip)
            || !safe_area(s, handle)
            || !contains(handle, p.x, p.y)
        {
            return Ok(());
        }
        drag::cancel();
        b.original_front = unsafe { GetForegroundWindow() };
        unsafe {
            SetCapture(b.grip);
            // A non-activating tool window may stop receiving moves outside
            // its client area. Poll only for the duration of this press.
            if GetCapture() != b.grip || SetTimer(b.grip, PULL_TIMER, 16, 0) == 0 {
                b.release();
                return Err("未能开始拖动，请点击把手重试。".into());
            }
        }
        b.pulling = Some(Gesture {
            start: p,
            pull: Pull::default(),
            dpi: s.dpi(),
            screen_id: s.id.clone(),
            work: s.work,
            grab_y: p.y - handle[1],
        });
        Ok(())
    }

    fn pull_valid(&self) -> bool {
        let b = &self.borrow;
        let Some(g) = &b.pulling else { return false };
        self.borrow_allowed()
            && self.loan.is_none()
            && !self.quick.open()
            && viewable(b.grip)
            && self
                .screens
                .get(primary(&self.screens))
                .is_some_and(|s| s.id == g.screen_id && s.work == g.work && s.dpi() == g.dpi)
            && unsafe {
                GetCapture() == b.grip
                    && GetAsyncKeyState(27) >= 0
                    && GetForegroundWindow() == b.original_front
            }
    }

    fn pull_move(&mut self, p: Pt) -> Result<(), String> {
        if !self.pull_valid() {
            self.close_picker(false);
            return Ok(());
        }
        let b = &mut self.borrow;
        let Some(g) = b.pulling.as_mut() else {
            return Ok(());
        };
        let sliding = g.pull.sliding;
        g.pull
            .track(p.x - g.start.x, p.y - g.start.y, b.right, g.dpi);
        if g.pull.sliding {
            let s = &self.screens[primary(&self.screens)];
            let at = policy::slide_fraction(g.work, g.dpi, p.y, g.grab_y);
            if !sliding {
                invalidate(b.grip);
                unsafe {
                    SetCursor(LoadCursorW(0, 32645 as _));
                }
            }
            return display(b.grip, grip_rect(s, b.right, at, self.quick.pin_rect(s)));
        }
        if g.pull.open && !b.open {
            let anchor = g.start;
            self.open_borrow(anchor, true, false)?;
        }
        let b = &mut self.borrow;
        let item = b.row_at(p);
        b.highlight(item.map(Hit::Item));
        Ok(())
    }
    fn pull_end(&mut self, p: Pt) -> Result<(), String> {
        if !self.pull_valid() {
            self.close_picker(false);
            return Ok(());
        }
        let b = &mut self.borrow;
        let Some(g) = b.pulling.as_mut() else {
            return Ok(());
        };
        let anchor = g.start;
        // A coalesced last move must never turn an outward drag into a click.
        g.pull.track(p.x - anchor.x, p.y - anchor.y, b.right, g.dpi);
        if g.pull.sliding {
            let id = g.screen_id.clone();
            let at = policy::slide_fraction(g.work, g.dpi, p.y, g.grab_y);
            b.release();
            self.save_grip_fraction(&id, at)?;
            self.borrow_refresh();
            return Ok(());
        }
        let gesture = std::mem::take(&mut g.pull);
        let choice = gesture.release(row_of(b.hot), b.row_at(p));
        b.release();
        match choice {
            Release::Click => self.open_borrow(anchor, true, false),
            Release::Borrow(i) => self.borrow_pick(i),
            Release::Cancel => {
                self.close_picker(true);
                Ok(())
            }
        }
    }
    fn borrow_pick(&mut self, i: usize) -> Result<(), String> {
        let b = &self.borrow;
        if !b.open || b.settings || !self.borrow_allowed() {
            return Err("当前不能借窗。".into());
        }
        self.recheck()?;
        let row = b.list.get(i).ok_or("请重新选窗。")?;
        let target = b.target;
        let w = desktop::inspect(row.win.hwnd)
            .filter(|w| desktop::same_window(w, &row.win))
            .ok_or("窗口已关闭或最小化，请重新选择。")?;
        if self.screens.get(target).is_none_or(|s| s.id != b.target_id)
            || desktop::monitor(&w, &self.screens).is_none_or(|n| self.screens[n].id != row.source)
        {
            return Err("窗口所在屏已改变，请重新选择。".into());
        }
        let hwnd = w.hwnd;
        self.close_picker(false);
        self.move_one(w, target, 0, true)?;
        unsafe {
            SetForegroundWindow(hwnd);
        }
        self.borrow_refresh();
        Ok(())
    }
    fn preview_tick(&mut self) {
        let b = &mut self.borrow;
        if !b.open {
            return;
        }
        if b.pulling.is_none()
            && unsafe { GetForegroundWindow() } != b.menu
            && unsafe { GetAsyncKeyState(1) } < 0
            && !contains(winrect(b.menu), cursor().x, cursor().y)
        {
            self.close_picker(false);
            return;
        }
        let Some(i) = row_of(b.hot) else { return };
        if b.hover_since
            .is_none_or(|at| at.elapsed() < Duration::from_millis(230))
        {
            return;
        }
        b.hover_since = None;
        let Some(row) = b.list.get(i) else { return };
        let Some(s) = self.screens.get(b.target) else {
            return;
        };
        if !desktop::valid(&row.win) || s.id != b.target_id {
            return;
        }
        let dpi = s.dpi();
        let gap = scale(8, dpi);
        let [l, t, r, _] = winrect(b.menu);
        let w = scale(ui::PEEK, dpi);
        let h = scale(ui::PREVIEW_HEIGHT, dpi);
        let x = if r + gap + w <= s.work[2] {
            r + gap
        } else {
            l - gap - w
        };
        let y = t.min(s.work[3] - h - gap).max(s.work[1] + gap);
        let rect = [x, y, x + w, y + h];
        if !safe_area(s, rect) {
            return;
        }
        if ensure(&mut b.peek, PASSIVE).is_err() {
            self.tell("无法打开借看。");
            return;
        }
        b.peek_name = row.app.clone();
        if display(b.peek, rect).is_err() {
            self.tell("无法放置借看。");
            return;
        }
        let [l, t, r, d] = row.win.rect;
        let ratio = ((w - scale(16, dpi)) as f64 / (r - l).max(1) as f64)
            .min(scale(156, dpi) as f64 / (d - t).max(1) as f64);
        let sw = ((r - l) as f64 * ratio) as i32;
        let sh = ((d - t) as f64 * ratio) as i32;
        let left = (w - sw) / 2;
        let top = scale(114, dpi) - sh / 2;
        b.thumb = thumbnail(b.peek, row.win.hwnd, [left, top, left + sw, top + sh]);
        invalidate(b.peek);
    }
    pub(crate) fn begin_loan(&mut self, undo: Undo, n: usize) {
        drag::cancel();
        self.borrow.target = n;
        self.borrow.target_id = self.screens[n].id.clone();
        self.borrow.origin = self
            .screens
            .iter()
            .enumerate()
            .find(|(_, s)| Some(s.id.as_str()) == undo.origin_id())
            .map(|(i, s)| screen_name(i, s))
            .unwrap_or_else(|| "原屏".to_string());
        self.loan = Some(undo);
        self.undo = None;
        if !self.drag
            && let Err(e) = drag::set_enabled(self.hwnd, true)
        {
            self.borrow_error(e.into())
        }
        if self.borrow.bar != 0 {
            invalidate(self.borrow.bar)
        }
        self.borrow_refresh()
    }
    pub(crate) fn finish_loan(&mut self) {
        drag::cancel();
        self.loan = None;
        self.borrow.hot = None;
        self.borrow.pressed = None;
        hide(self.borrow.bar);
        if !self.drag
            && let Err(e) = drag::set_enabled(self.hwnd, false)
        {
            self.tell(e)
        }
        self.borrow_refresh()
    }
    pub(crate) fn borrow_finish_action(&mut self, keep: bool) {
        if self.loan.is_none() {
            return;
        }
        let here = self.borrow.target;
        match self.act(if keep { Action::Keep } else { Action::Return }) {
            Err(e) => self.borrow_error(e),
            Ok(()) if !keep && !self.borrow.prefs.brief => (),
            Ok(()) => {
                self.toast_show(
                    here,
                    if keep {
                        "已留在这里"
                    } else {
                        "窗口已送回原位"
                    },
                    keep.then_some(Action::Undo),
                );
            }
        }
    }
    fn borrow_click(&mut self, h: Hit) -> Result<(), String> {
        match h {
            Hit::Item(i) => return self.borrow_pick(i),
            Hit::Layout(v) => {
                if let Err(e) = self.borrow.keys.set_layout(v) {
                    self.borrow.message = e.clone();
                    return Err(e);
                }
            }
            Hit::Back | Hit::Keep => self.borrow_finish_action(h == Hit::Keep),
            Hit::Close => self.close_picker(true),
            Hit::Prev | Hit::Next => self.borrow.page(h == Hit::Next),
            Hit::Preferences => {
                let [x, y] = center(self.borrow.menu);
                self.shortcuts_at(Pt { x, y })?;
                self.borrow.prefs.section = Section::Entry;
            }
            Hit::Panel
            | Hit::Pref(_)
            | Hit::Grip(_)
            | Hit::Bind(_)
            | Hit::Clear(_)
            | Hit::Reset(_)
            | Hit::Relative(_) => self.shortcut_click(h),
        }
        if self.borrow.open {
            invalidate(self.borrow.menu)
        }
        Ok(())
    }
    fn picker_key(&mut self, key: usize) -> Result<(), String> {
        let b = &mut self.borrow;
        if key == 27 {
            if b.binding.take().is_some() {
                b.message.clear();
                b.warning = false;
                invalidate(b.menu);
            } else {
                self.close_picker(true)
            }
            return Ok(());
        }
        if b.settings {
            self.shortcut_input(key);
            return Ok(());
        }
        let n = b.list.len();
        match key {
            0x21 | 0x22 => b.page(key == 0x22),
            0x26 | 0x28 if n != 0 => {
                let selected = match row_of(b.hot) {
                    None => b.offset,
                    Some(i) => {
                        if key == 0x26 {
                            (i + n - 1) % n
                        } else {
                            (i + 1) % n
                        }
                    }
                };
                b.offset = selected / ui::PER * ui::PER;
                b.highlight(Some(Hit::Item(selected)))
            }
            0x25 | 0x27 => {
                let dest = (b.keys.layout() + if key == 0x25 { 2 } else { 1 }) % 3;
                b.keys.set_layout(dest)?;
                invalidate(b.menu)
            }
            0xd => {
                if let Some(i) = row_of(b.hot) {
                    return self.borrow_pick(i);
                }
            }
            _ => (),
        }
        Ok(())
    }
    fn borrow_dispatch(
        &mut self,
        h: H,
        msg: u32,
        wp: usize,
        lp: isize,
    ) -> Result<Option<isize>, String> {
        let grip = h == self.borrow.grip;
        let menu = h == self.borrow.menu;
        let bar = h == self.borrow.bar;
        let x = lp as i16 as i32;
        let y = (lp >> 16) as i16 as i32;
        unsafe {
            match msg {
                0x14 => return Ok(Some(1)),
                0x0f => {
                    let mut ps = Paint::default();
                    let dc = BeginPaint(h, &mut ps);
                    if dc != 0 {
                        ui::paint(self, h, dc)
                    }
                    EndPaint(h, &ps);
                }
                0x318 => ui::paint(self, h, wp as H),
                REPAINT => invalidate(h),
                0x21 if !menu => return Ok(Some(3)),
                0x20 if h != self.borrow.peek => {
                    let p = cursor();
                    let start = pos(h);
                    if grip || ui::hit(&self.borrow, bar, p.x - start.x, p.y - start.y).is_some() {
                        let sliding =
                            grip && self.borrow.pulling.as_ref().is_some_and(|g| g.pull.sliding);
                        SetCursor(LoadCursorW(
                            0,
                            if sliding { 32645 as _ } else { 32649 as _ },
                        ));
                        return Ok(Some(1));
                    }
                    return Ok(None);
                }
                0x06 if menu && wp & 0xffff == 0 => {
                    PostMessageW(h, DISMISS, 0, 0);
                    return Ok(None);
                }
                DISMISS if menu => {
                    if self.borrow.open
                        && self.borrow.pulling.is_none()
                        && GetForegroundWindow() != h
                    {
                        self.close_picker(false)
                    }
                }
                0x10 if menu => self.close_picker(true),
                0x10 => (),
                0x113 if menu && wp == TIMER => self.preview_tick(),
                0x113 if grip && wp == PULL_TIMER && self.borrow.pulling.is_some() => {
                    let button = if GetSystemMetrics(23) != 0 { 2 } else { 1 };
                    if GetAsyncKeyState(button) < 0 {
                        self.pull_move(cursor())?;
                    } else {
                        self.pull_end(cursor())?;
                    }
                }
                0x100 | 0x104 if (menu || grip) && self.borrow_overlay_open() => {
                    if lp & (1 << 30) == 0 {
                        if self.borrow.pulling.is_some() {
                            if wp == 27 {
                                self.close_picker(true)
                            }
                        } else if msg == 0x104 && self.borrow.binding.is_none() {
                            return Ok(None);
                        } else {
                            self.picker_key(wp)?
                        }
                    }
                }
                0x106 if self.borrow.settings => (),
                0x201 if grip => self.pull_start(at(h, lp))?,
                // A queued hover after capture changes has no primary button down.
                // Never let it select a different row on behalf of the user's drag.
                0x200 if grip && wp & 1 != 0 && self.borrow.pulling.is_some() => {
                    self.pull_move(at(h, lp))?
                }
                0x202 if grip && self.borrow.pulling.is_some() => self.pull_end(at(h, lp))?,
                0x1f | 0x215 | 0x08 | 0x7e | 0x2e0 if grip && self.borrow.pulling.is_some() => {
                    self.close_picker(false)
                }
                0x06 if grip && wp & 0xffff == 0 && self.borrow.pulling.is_some() => {
                    self.close_picker(false)
                }
                0x20a if (menu || grip) && self.borrow.open && !self.borrow.settings => {
                    self.borrow.page(((wp >> 16) as i16) < 0)
                }
                0x2a3 if (menu || bar) && self.borrow.pulling.is_none() => {
                    self.borrow.pressed = None;
                    self.borrow.highlight(None)
                }
                0x200..=0x202
                    if (menu && self.borrow.open || bar && self.loan.is_some())
                        && self.borrow.pulling.is_none() =>
                {
                    let hit = ui::hit(&self.borrow, bar, x, y);
                    if msg == 0x200 && self.borrow.hot.is_none() && hit.is_some() {
                        let mut track = LeaveTrack {
                            size: std::mem::size_of::<LeaveTrack>() as u32,
                            flags: 2,
                            hwnd: h,
                            time: 0,
                        };
                        if TrackMouseEvent(&mut track) == 0 {
                            self.borrow.unpeek();
                            self.tell("指针离开跟踪不可用，可点击选择或按 Esc 收起。")
                        }
                    }
                    if msg == 0x201 {
                        self.borrow.keyboard = None;
                    }
                    self.borrow.highlight(hit);
                    if msg == 0x201 {
                        self.borrow.pressed = hit;
                    }
                    if msg == 0x202
                        && self.borrow.pressed.take() == hit
                        && let Some(id) = hit
                    {
                        self.borrow_click(id)?
                    }
                }
                _ => return Ok(None),
            }
        }
        Ok(Some(0))
    }
}
unsafe extern "system" fn procedure(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    let result = APP.with(|cell| {
        let Ok(mut st) = cell.try_borrow_mut() else {
            if msg == 0xf {
                unsafe {
                    PostMessageW(h, REPAINT, 0, 0);
                }
            }
            return None;
        };
        let a = st.as_mut()?;
        match a.borrow_dispatch(h, msg, wp, lp) {
            Ok(v) => v,
            Err(e) => {
                a.close_picker(true);
                a.borrow_error(e);
                Some(0)
            }
        }
    });
    result.unwrap_or_else(|| unsafe { DefWindowProcW(h, msg, wp, lp) })
}
