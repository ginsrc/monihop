//! Native shell for the quick command surface. Only the explicitly opened
//! popup accepts focus. Pins, feedback and the pointer locator never do.
use crate::app::*;
use crate::input::drag;
use crate::platform::desktop;
use crate::platform::desktop::Screen;
use crate::platform::win::*;
use crate::presentation::direct;
use crate::ui::draw::*;
use crate::ui::overlay::anchor;
use crate::ui::overlay::policy as rules;
use crate::ui::overlay::quick::Pin;
use crate::ui::overlay::view::{self as ui, Cmd, Page};
use std::ffi::c_void;
use std::time::{Duration, Instant};

pub const TOGGLE: u32 = 0x8090;
const TIMER: usize = 83;
pub const TIMERS: std::ops::RangeInclusive<usize> = TIMER..=SLIDE;
const SLIDE: usize = 86;
const FEEDBACK: usize = 84;
const FLASH: usize = 85;
const DISMISS: u32 = 0x8091;
const QUICK: &str = "MoniHop.Rust.Quick.1";
const PIN: &str = "MoniHop.Rust.Pin.1";
const TOAST: &str = "MoniHop.Rust.Toast.1";
const BUTTON: &str = "MoniHop.Rust.Undo.1";
const RING: &str = "MoniHop.Rust.Locator.1";
const TOOL: u32 = 0x00000080;
const PASSIVE: u32 = TOOL | 0x08000000;
const PIN_STYLE: u32 = PASSIVE | 0x00080000; // WS_EX_LAYERED, still accepts clicks
const THROUGH: u32 = PIN_STYLE | 0x20;
const POP: u32 = 0x80000000;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetCapture(h: H) -> H;
    fn GetCapture() -> H;
    fn ReleaseCapture() -> i32;
    fn SetLayeredWindowAttributes(h: H, key: u32, alpha: u8, flags: u32) -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn SetCursor(cursor: H) -> H;

    fn GetShellWindow() -> H;
    fn GetDesktopWindow() -> H;
    fn GetClassNameW(h: H, name: *mut u16, len: i32) -> i32;
    fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
}
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(h: H, attr: u32, value: *const c_void, len: u32) -> i32;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: H,
        path: *const u16,
        name: *const u16,
        flags: u32,
        ty: *mut u32,
        data: *mut c_void,
        len: *mut u32,
    ) -> i32;
}
pub(crate) fn dark_theme() -> bool {
    let mut light: u32 = 1;
    let mut len = 4;
    // Read the personalisation flag only. Older versions use the light palette.
    let result = unsafe {
        RegGetValueW(
            -2147483647,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            16,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut len,
        )
    };
    result == 0 && light == 0
}
pub(crate) fn window(class: &str, ex: u32) -> H {
    let h = create(class, "MoniHop", POP, ex, [0, 0, 32, 32], 0);
    if h != 0 && ex & 0x00080000 == 0 {
        let pref: i32 = 2;
        // Rounded corners are optional when desktop composition is unavailable.
        unsafe {
            DwmSetWindowAttribute(h, 33, (&raw const pref).cast(), 4);
        }
    }
    h
}
pub fn register_all() -> bool {
    [QUICK, PIN, TOAST, BUTTON, RING]
        .iter()
        .all(|n| register(n, procedure))
}
pub(crate) fn fullscreen(h: H, s: &Screen) -> bool {
    if !viewable(h) || unsafe { h == GetShellWindow() || h == GetDesktopWindow() } {
        return false;
    }
    let mut pid = 0;
    let mut c = [0u16; 64];
    unsafe {
        GetWindowThreadProcessId(h, &mut pid);
    }
    if pid == std::process::id() {
        return false;
    }
    let len = unsafe { GetClassNameW(h, c.as_mut_ptr(), 64) }.max(0) as usize;
    if matches!(
        String::from_utf16_lossy(&c[..len]).as_str(),
        "WorkerW" | "Progman"
    ) {
        return false;
    }
    let [l, t, r, b] = visible_bounds(h);
    let a = s.area;
    l <= a[0] && t <= a[1] && r >= a[2] && b >= a[3]
}
fn primary_down() -> bool {
    unsafe { GetAsyncKeyState(if GetSystemMetrics(23) != 0 { 2 } else { 1 }) < 0 }
}
fn hit(a: &App, x: i32, y: i32) -> Option<Action> {
    a.quick
        .hits
        .iter()
        .find(|(rect, _)| contains(*rect, x, y))
        .map(|(_, id)| *id)
}
fn toast_height(message: &str) -> i32 {
    52 + message.matches('\n').count() as i32 * 20
}

fn toast_layout(text: &str, action: bool, available: i32) -> (i32, i32, String) {
    if action {
        return (276, 52, text.into());
    }
    // The existing canvas uses single-line 13 DIP bold YaHei. Reserve a
    // full CJK cell plus DPI rounding and keep the original short width.
    let longest = text
        .lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let width = (48 + 14 * longest.min(25) as i32)
        .max(292)
        .min(available.max(76));
    let capacity = ((width - 48) / 14) as usize;
    let mut rows = Vec::new();
    for mut line in text.lines() {
        let mut remaining = line.chars().count();
        while remaining > capacity {
            // Prefer a clause boundary, but don't add an extra row for it.
            let count = remaining.div_ceil(capacity);
            let ideal = remaining.div_ceil(count);
            let min = remaining - (count - 1) * capacity;
            let split = line
                .chars()
                .take(capacity)
                .enumerate()
                .filter(|(i, c)| i + 1 >= min && "。，、；！？ ".contains(*c))
                .map(|(i, _)| i + 1)
                .min_by_key(|i| i.abs_diff(ideal))
                .unwrap_or(ideal);
            let byte = line.char_indices().nth(split).unwrap().0;
            rows.push(&line[..byte]);
            line = &line[byte..];
            remaining -= split;
        }
        rows.push(line);
    }
    let message = rows.join("\n");
    (width, toast_height(&message), message)
}

#[derive(Clone, Copy)]
pub(crate) struct Slide {
    hwnd: H,
    start: Pt,
    offset: Pt,
    work: R,
    dpi: u32,
    edge: u8,
    moved: bool,
}

fn point_for(h: H, x: i32, y: i32) -> Pt {
    let base = pos(h);
    Pt {
        x: base.x + x,
        y: base.y + y,
    }
}

impl Pin {
    // Windows retains the last submitted layered bitmap. Moving the handle
    // does not require rasterizing the logo at the pointer polling rate.
    fn paint(&mut self, rect: R, loan: bool, edge: Option<u8>) -> bool {
        let key = (rect[2] - rect[0], loan, edge);
        if self.frame == Some(key) && viewable(self.hwnd) {
            return true;
        }
        if !crate::ui::layered::present_pin(self.hwnd, rect, loan, edge) {
            self.frame = None;
            return false;
        }
        self.frame = Some(key);
        true
    }
}

impl App {
    fn slide_start(&mut self, h: H, p: Pt, offset: Pt) {
        let Some(pin) = self.quick.pins.iter().find(|p| p.hwnd == h) else {
            return;
        };
        let Some(s) = self.screens.iter().find(|s| s.id == pin.id) else {
            return;
        };
        if !viewable(h) || self.active() || self.prep.is_some() {
            return;
        }
        // Capture button delivery only while the user holds the visible
        // entry. A background NOACTIVATE window can lose move messages, so
        // a short-lived timer also watches release without stealing focus.
        unsafe {
            SetCapture(h);
            if GetCapture() != h || SetTimer(self.hwnd, SLIDE, 16, 0) == 0 {
                if GetCapture() == h {
                    ReleaseCapture();
                }
                return;
            }
        }
        self.quick.slide = Some(Slide {
            hwnd: h,
            start: p,
            offset,
            work: s.work,
            dpi: anchor::dpi(s),
            edge: pin.dock.edge,
            moved: false,
        });
    }
    fn slide_move(&mut self, p: Pt) {
        let Some(m) = self.quick.slide.as_mut() else {
            return;
        };
        let distance = p.x.abs_diff(m.start.x).max(p.y.abs_diff(m.start.y));
        if !m.moved && distance < m.dpi * 6 / 96 {
            return;
        }
        let first = !m.moved;
        m.moved = true;
        let [l, t, r, b] = m.work;
        let [a, c, z, u] = winrect(m.hwnd);
        let (w, h) = (z - a, u - c);
        if w <= 0 || h <= 0 || r - l < w || b - t < h || !viewable(m.hwnd) {
            self.slide_end(None);
            return;
        }
        let mut x = (p.x - m.offset.x).clamp(l, r - w);
        let mut y = (p.y - m.offset.y).clamp(t, b - h);
        let dock = anchor::Dock::snap(m.work, m.dpi, [x, y], m.edge);
        let snapped = dock.rect(m.work, m.dpi);
        // Magnetic near the edge, free travel between edges.
        if x.abs_diff(snapped[0]).max(y.abs_diff(snapped[1])) <= 10 * m.dpi / 96 {
            x = snapped[0];
            y = snapped[1];
        }
        let edge_changed = m.edge != dock.edge;
        m.edge = dock.edge;
        let hwnd = m.hwnd;
        if (x, y) != (a, c) && !place(hwnd, [x, y, x + w, y + h], -1, false) {
            self.slide_end(None);
            return;
        }
        if first && self.quick.open() {
            self.quick_close(false);
        }
        if (first || edge_changed)
            && let Some(pin) = self.quick.pins.iter_mut().find(|v| v.hwnd == hwnd)
        {
            // If the decoration cannot be refreshed, leave the prior frame.
            if !pin.paint([x, y, x + w, y + h], self.loan.is_some(), Some(dock.edge)) {
                self.slide_end(None);
                self.tell("无法更新悬浮入口，已取消拖动。");
            }
        }
    }

    fn slide_end(&mut self, release: Option<Pt>) {
        let Some(m) = self.quick.slide.take() else {
            return;
        };
        unsafe {
            KillTimer(self.hwnd, SLIDE);
            if GetCapture() == m.hwnd {
                ReleaseCapture();
            }
        }
        let eligible =
            release.filter(|_| viewable(m.hwnd) && !self.active() && self.prep.is_none());
        if let Some(point) = eligible {
            let distance = point.x.abs_diff(m.start.x).max(point.y.abs_diff(m.start.y));
            if m.moved || distance >= m.dpi * 6 / 96 {
                if let Some(index) = self.quick.pins.iter().position(|p| p.hwnd == m.hwnd) {
                    let pin = &self.quick.pins[index];
                    let mut screens = self.screens.iter().filter(|s| s.id == pin.id);
                    let old = pin.dock;
                    if let Some(s) = screens.next()
                        && screens.next().is_none()
                        && s.work == m.work
                        && anchor::dpi(s) == m.dpi
                    {
                        let next = anchor::Dock::snap(
                            m.work,
                            m.dpi,
                            [point.x - m.offset.x, point.y - m.offset.y],
                            m.edge,
                        );
                        if next != old {
                            self.quick.pins[index].dock = next;
                            if let Err(e) = self.save_preferences() {
                                self.quick.pins[index].dock = old;
                                self.tell(e.clone());
                                self.toast_show(self.local(), &e, None)
                            }
                            self.refresh_dock_setting();
                        }
                    }
                }
            } else if contains(winrect(m.hwnd), point.x, point.y) {
                let [x, y] = center(m.hwnd);
                if let Err(e) = self.quick_toggle(Pt { x, y }, m.hwnd, false) {
                    self.show_full();
                    self.tell(e)
                }
            }
        }
        self.reconcile_pins();
        self.borrow_refresh();
    }
    fn popup_size(&self) -> i32 {
        ui::popup_height(
            self.quick.page,
            self.active() || self.prep.is_some(),
            self.loan.is_some(),
            self.quick.mode,
            self.prep.is_none() && self.quick.current().is_some(),
        )
    }
    pub(crate) fn resize_popup(&mut self) {
        if !self.quick.active {
            return;
        }
        let height = self.popup_size();
        if self.quick.popup_height == height {
            return;
        }
        let Some(s) = self.screens.get(self.quick.here) else {
            self.quick_close(false);
            return;
        };
        let rect = anchor::popup(s, self.quick.pointer, ui::WIDTH, height);
        if !self.permits_panel(rect) || !place(self.quick.popup, rect, -1, true) {
            self.quick_close(false);
            self.tell("操作屏已变化，请重新打开简约面板。");
            return;
        }
        self.quick.popup_height = height;
        self.quick.reset_hits()
    }
    pub fn popup_show(&mut self) -> Result<(), String> {
        self.borrow_close();
        self.quick.popup_height = self.popup_size();
        let dark = self.pref_dark();
        let q = &mut self.quick;
        if q.popup == 0 {
            q.popup = window(QUICK, TOOL)
        }
        if q.popup == 0 {
            return Err("无法创建快捷弹窗，已打开完整面板。".into());
        }
        q.dark = dark;
        let s = self.screens.get(q.here).ok_or("操作屏不可用。")?;
        let r = anchor::popup(s, q.pointer, ui::WIDTH, q.popup_height);
        if !self.permits_panel(r) {
            return Err("请在操作屏打开快捷弹窗。".into());
        }
        let q = &mut self.quick;
        q.active = true;
        if !place(q.popup, r, -1, true) || unsafe { SetTimer(self.hwnd, TIMER, 90, 0) } == 0 {
            self.quick_close(false);
            return Err("无法定位弹窗，已打开完整面板。".into());
        }
        // Windows can keep the previous application in front. In that
        // case leave the popup clickable, without forcing foreground input.
        unsafe {
            SetForegroundWindow(q.popup);
            let fg = GetForegroundWindow();
            q.passive_front = if fg != q.popup { fg } else { 0 };
        }
        invalidate(q.popup);
        self.borrow_refresh();
        Ok(())
    }
    pub fn quick_close(&mut self, restore: bool) {
        let q = &mut self.quick;
        if !q.active {
            return;
        }
        q.active = false;
        unsafe {
            KillTimer(self.hwnd, TIMER);
        }
        let owned = unsafe { GetForegroundWindow() } == q.popup;
        let old = q.source.take();
        q.reset_hits();
        if restore
            && owned
            && let Some(w) = old
            && viewable(w.hwnd)
            && desktop::valid(&w)
        {
            unsafe {
                SetForegroundWindow(w.hwnd);
            }
        }
        hide(q.popup);
        q.list.clear();
        q.items.clear();
        q.chosen = None;
        self.borrow_refresh();
    }
    pub fn locate_panel(&mut self, n: usize) -> Result<(), String> {
        let [l, t, r, b] = self.screens.get(n).ok_or("无法定位操作屏。")?.work;
        let w = (r - l).min(480);
        let h = (b - t).min(680);
        if unsafe { IsIconic(self.hwnd) } != 0 {
            unsafe {
                ShowWindow(self.hwnd, 4);
            }
        }
        if !place(self.hwnd, [r - w, t, r, t + h], 0, false) {
            return Err("无法定位操作面板。".into());
        }
        self.fit_panel();
        Ok(())
    }
    pub fn show_full(&mut self) {
        let anchor = self.quick.open().then_some(self.quick.here);
        self.quick_close(false);
        if self.compact {
            self.quick.auto_mini = false;
            self.mini(false)
        }
        if let Some(n) = anchor
            && !self.active()
            && self.prep.is_none()
            && self.local() != n
            && let Err(e) = self.locate_panel(n)
        {
            self.tell(e)
        }
        focus(self.hwnd);
        self.mirror();
        invalidate(self.hwnd);
    }
    pub fn quick_poll(&mut self) {
        if !self.quick.open() {
            return;
        }
        let p = cursor();
        let h = self.quick.popup;
        let fg = unsafe { GetForegroundWindow() };
        let own = fg == h;
        if own {
            self.quick.passive_front = 0;
        }
        if !contains(winrect(h), p.x, p.y) {
            if self.quick.hover.take().is_some() {
                invalidate(h)
            }
            if !primary_down() {
                self.quick.pressed = None;
            }
            let outside = unsafe { GetAsyncKeyState(1) < 0 || GetAsyncKeyState(2) < 0 };
            if outside
                && !self
                    .quick
                    .pins
                    .iter()
                    .any(|pin| viewable(pin.hwnd) && contains(winrect(pin.hwnd), p.x, p.y))
            {
                self.quick.previous = Some((Instant::now(), self.quick.origin));
                self.quick_close(false);
                return;
            }
        }
        if !own
            && fg != self.quick.passive_front
            && self.quick.last_pick.elapsed() > Duration::from_millis(400)
        {
            self.quick_close(false);
            return;
        }
        if self.quick.last_pick.elapsed() > Duration::from_millis(900)
            && self.quick.pressed.is_none()
        {
            self.quick.last_pick = Instant::now();
            if self.quick.mode != 2
                && self.quick.page != ui::Page::More
                && let Some(w) = self.quick.current()
                && !direct::available(w)
                && !desktop::valid(w)
            {
                self.quick.chosen = None;
                self.quick.note = "所选窗口已关闭，请点「换窗」。".into();
                self.quick.reset_hits()
            }
        }
    }
    pub fn toggle_pin(&mut self, cmd: Cmd) -> Result<(), String> {
        let s = self.screens.get(self.quick.here).ok_or("屏幕已断开。")?;
        if s.id.is_empty() || self.screens.iter().filter(|x| x.id == s.id).count() != 1 {
            return Err("无法唯一识别这块屏幕。".into());
        }
        let pins = &mut self.quick.pins;
        if let Some(i) = pins.iter().position(|p| p.id == s.id) {
            if let Cmd::Dock(c) = cmd {
                pins[i].dock = c;
            } else if cmd == Cmd::Pin {
                destroy(pins.remove(i).hwnd)
            }
        } else if cmd == Cmd::Pin {
            let hwnd = window(PIN, PIN_STYLE);
            if hwnd == 0 {
                return Err("无法创建入口，请使用托盘。".into());
            }
            pins.push(Pin {
                id: s.id.clone(),
                dock: anchor::Dock::default(),
                frame: None,
                hwnd,
            });
        }
        self.reconcile_pins();
        Ok(())
    }
    pub fn reconcile_pins(&mut self) {
        if self.quick.pins.is_empty() {
            return;
        }
        let front = unsafe { GetForegroundWindow() };
        let allowed = !self.active() && self.prep.is_none();
        let mut failed = false;
        for p in &mut self.quick.pins {
            let s = self.screens.iter().find(|s| s.id == p.id);
            if let Some(s) = s
                && allowed
                && !fullscreen(front, s)
                && self.screens.iter().filter(|x| x.id == s.id).count() == 1
            {
                let target = anchor::entry_rect(s, p.dock);
                if self
                    .quick
                    .slide
                    .is_some_and(|m| m.hwnd == p.hwnd && m.work == s.work)
                {
                    continue;
                }
                let relocate = !viewable(p.hwnd) || winrect(p.hwnd) != target;
                if !p.paint(target, self.loan.is_some(), None)
                    || (relocate && !place(p.hwnd, target, -1, true))
                {
                    failed = true;
                    hide(p.hwnd);
                }
            } else if viewable(p.hwnd) {
                hide(p.hwnd)
            }
        }
        if failed {
            self.tell("悬浮入口显示失败，请使用托盘图标。");
        }
    }
    pub fn toast_hide(&mut self) {
        unsafe {
            KillTimer(self.hwnd, FEEDBACK);
        }
        let t = &mut self.quick.toast;
        hide(t.hwnd);
        hide(t.button);
        t.cmd = None;
        t.pressed = false;
    }
    pub fn toast_show(&mut self, here: usize, text: &str, cmd: Option<Action>) {
        self.toast_hide();
        let Some(s) = self.screens.get(here) else {
            return;
        };
        if self.active() && here == self.target {
            return;
        }
        let [l, t, r, b] = s.work;
        let scale = anchor::dpi(s) as f32 / 96.;
        let margin = (18. * scale) as i32;
        let available = ((r - l - margin) as f32 / scale).floor() as i32;
        let (w, height, message) = toast_layout(text, cmd.is_some(), available);
        let [_, _, cw, ch] = px(scale, [0, 0, w, height]);
        let right = r - margin;
        let bottom = b - margin;
        if right - cw < l || bottom - ch < t {
            return;
        }
        let rect = anchor::avoid(
            [right - cw, bottom - ch, right, bottom],
            self.quick.pin_rect(s),
            s.work,
            (8. * scale) as i32,
        );
        if !self.permits_panel(rect) {
            return;
        }
        let tx = &mut self.quick.toast;
        if tx.hwnd == 0 {
            tx.hwnd = window(TOAST, THROUGH)
        }
        if tx.hwnd == 0 {
            return;
        }
        tx.text = message;
        tx.cmd = cmd;
        if unsafe { SetLayeredWindowAttributes(tx.hwnd, 0, 255, 2) } == 0
            || !place(tx.hwnd, rect, -1, true)
        {
            self.toast_hide();
            return;
        }
        invalidate(tx.hwnd);
        if cmd.is_some() {
            if tx.button == 0 {
                tx.button = window(BUTTON, PASSIVE)
            }
            let [x, y, z, u] = px(scale, [w - 78, 8, w - 8, 44]);
            if tx.button != 0
                && place(
                    tx.button,
                    [rect[0] + x, rect[1] + y, rect[0] + z, rect[1] + u],
                    -1,
                    true,
                )
            {
                invalidate(tx.button)
            }
        }
        if unsafe {
            SetTimer(
                self.hwnd,
                FEEDBACK,
                if cmd.is_some() { 6000 } else { 2600 },
                0,
            )
        } == 0
        {
            self.toast_hide()
        }
    }
    fn toast_press(&mut self) {
        let Some(cmd) = self.quick.toast.cmd else {
            return;
        };
        self.toast_hide();
        if let Err(e) = self.act(cmd) {
            self.tell(e.clone());
            self.toast_show(self.local(), &e, None)
        } else if (cmd == Action::Undo && self.undo.is_none())
            || (cmd == Action::Return && self.loan.is_none())
        {
            self.toast_show(self.local(), "已恢复原窗口位置", None)
        }
        self.reconcile_pins()
    }
    pub fn show_ring(&mut self, n: usize) {
        let s = &self.screens[n];
        let p = cursor();
        let d = (anchor::dpi(s) * 27 / 96) as i32;
        if self.quick.ring == 0 {
            self.quick.ring = window(RING, THROUGH)
        }
        let h = self.quick.ring;
        if h != 0
            && unsafe { SetLayeredWindowAttributes(h, 0, 240, 3) } != 0
            && place(h, [p.x - d, p.y - d, p.x + d, p.y + d], -1, true)
        {
            invalidate(h);
            if unsafe { SetTimer(self.hwnd, FLASH, 470, 0) } == 0 {
                hide(h)
            }
        }
    }
    pub fn quick_timer(&mut self, id: usize) {
        match id {
            SLIDE if self.quick.slide.is_some() => {
                let p = cursor();
                if unsafe { GetAsyncKeyState(27) } < 0 {
                    self.slide_end(None)
                } else if primary_down() {
                    self.slide_move(p)
                } else {
                    self.slide_end(Some(p))
                }
            }
            TIMER => self.quick_poll(),
            FLASH => {
                hide(self.quick.ring);
                unsafe {
                    KillTimer(self.hwnd, FLASH);
                }
            }
            FEEDBACK => self.toast_hide(),
            _ => {}
        }
    }
    pub fn quick_shutdown(&mut self) {
        self.slide_end(None);
        self.quick_close(false);
        self.toast_hide();
        if let Err(e) = drag::set_enabled(self.hwnd, false) {
            self.tell(e)
        }
        for p in self.quick.pins.drain(..) {
            destroy(p.hwnd)
        }
        let q = &self.quick;
        for hwnd in [q.toast.button, q.toast.hwnd, q.ring, q.popup] {
            destroy(hwnd)
        }
    }
}

fn draw_extra(a: &mut App, h: H, out: H) {
    let q = &a.quick;
    if h == q.popup {
        a.quick_paint(out);
        return;
    }
    let t = &q.toast;
    if h == t.hwnd {
        // The toast may have crossed a DPI boundary since it was last
        // shown. Paint the line breaks chosen at placement, without reflow.
        let w = if t.cmd.is_some() {
            276
        } else {
            // SAFETY: h is this thread's non-activating toast window.
            let dpi = unsafe { GetDpiForWindow(h) } as i32;
            let width = client(h)[2];
            if dpi == 0 || width <= 0 {
                return;
            }
            (width * 96 + dpi / 2) / dpi
        };
        let mut c = Canvas::start_width(h, out, None, w);
        c.round([0, 0, w + 1, toast_height(&t.text) + 2], 0x15263e, 0);
        c.round([13, 21, 23, 31], 0x89b7ff, 5);
        let right = if t.cmd.is_some() { w - 83 } else { w - 10 };
        for (i, line) in t.text.lines().enumerate() {
            let y = i as i32 * 20;
            c.txt([32, y, right, y + 52], line, 13, WHITE, true, false);
        }
        c.finish(out);
    } else if h == t.button {
        let mut c = Canvas::start_width(h, out, None, 70);
        c.round([0, 0, 71, 38], if t.pressed { 0xbdceff } else { PALE }, 0);
        c.txt(
            [0, 0, 70, 36],
            if t.cmd == Some(Action::Return) {
                "送回"
            } else {
                "撤销"
            },
            13,
            BLUE,
            true,
            true,
        );
        c.finish(out);
    } else if h == q.ring {
        let mut c = Canvas::start_width(h, out, None, 54);
        c.round([0, 0, 56, 56], 0, 0);
        c.round([1, 1, 53, 53], WHITE, 26);
        c.round([3, 3, 51, 51], BLUE, 24);
        c.round([7, 7, 47, 47], 0, 20);
        c.finish(out);
    } else if q.pins.iter().any(|pin| pin.hwnd == h) {
        // Only WM_PRINTCLIENT needs a conventional DC. Draw the transparent
        // resource directly into the caller's background.
        let [_, _, w, b] = client(h);
        if w > 0 && b > 0 {
            Canvas::draw_icon_at(out, brand_icon(w.min(b)), [0, 0, w, b]);
        }
    }
}

fn key(a: &mut App, wp: usize, repeat: bool) {
    let q = &mut a.quick;
    match wp {
        27 if !repeat => {
            let cmd = if q.page == Page::Main {
                Cmd::Close
            } else {
                Cmd::Back
            };
            a.quick_exec(cmd)
        }
        9 | 37..=40 => {
            // Header and content can expose the same action (e.g. expand).
            // Keep one keyboard stop per command or Tab loops at a duplicate.
            let mut list = Vec::new();
            for &(_, id) in &q.hits {
                if !list.contains(&id) {
                    list.push(id);
                }
            }
            let back = matches!(wp, 37 | 38) || (wp == 9 && unsafe { GetKeyState(16) } < 0);
            q.keyboard = rules::navigate(&list, q.keyboard, back);
            q.hover = None;
            invalidate(q.popup);
        }
        13 | 32 if !repeat => {
            if let Some(Action::Quick(cmd)) = q.keyboard {
                a.quick_exec(cmd)
            }
        }
        116 if !repeat => a.quick_exec(Cmd::Refresh),
        _ => (),
    }
}
fn dispatch_quick(a: &mut App, h: H, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    let popup = a.quick.popup == h;
    let pin = a.quick.pins.iter().any(|p| p.hwnd == h);
    let button = h == a.quick.toast.button;
    let x = lp as i16 as i32;
    let y = (lp >> 16) as i16 as i32;
    unsafe {
        match msg {
            0x14 => return Some(1),
            0x0f => {
                let mut ps = Paint::default();
                let dc = BeginPaint(h, &mut ps);
                if dc != 0 && !pin {
                    draw_extra(a, h, dc)
                }
                EndPaint(h, &ps);
            }
            0x318 => draw_extra(a, h, wp as H),
            0x10 if popup => a.quick_close(true),
            0x21 if !popup => return Some(3),
            0x20 => {
                let p = cursor();
                let left = pos(h);
                if pin || button || (popup && hit(a, p.x - left.x, p.y - left.y).is_some()) {
                    SetCursor(LoadCursorW(0, 32649 as _));
                    return Some(1);
                }
                return None;
            }
            0x06 if popup && wp & 0xffff == 0 => {
                PostMessageW(h, DISMISS, 0, 0);
                return None;
            }
            DISMISS if popup => {
                if a.quick.open() && GetForegroundWindow() != h {
                    a.quick.previous = Some((Instant::now(), a.quick.origin));
                    a.quick_close(false);
                }
            }
            0x100 if popup => key(a, wp, lp & (1 << 30) != 0),
            0x20a if popup => {
                let v = (wp >> 16) as i16;
                if v != 0 {
                    a.quick_exec(Cmd::Page(if v > 0 { -1 } else { 1 }))
                }
            }
            0x200..=0x202 if popup && a.quick.open() => {
                let hover = hit(a, x, y);
                if a.quick.hover != hover {
                    a.quick.hover = hover;
                    if msg == 0x200 {
                        a.quick.keyboard = None
                    }
                    invalidate(h)
                }
                if msg == 0x201 {
                    a.quick.pressed = hover
                }
                if msg == 0x202
                    && let Some(Action::Quick(cmd)) = rules::commit(a.quick.pressed.take(), hover)
                {
                    a.quick_exec(cmd)
                }
            }
            0x201 if button => {
                a.quick.toast.pressed = true;
                invalidate(h)
            }
            0x202 if button => {
                if a.quick.toast.pressed {
                    a.toast_press()
                }
            }
            0x201 if pin => a.slide_start(h, point_for(h, x, y), Pt { x, y }),
            0x200 if pin && wp & 1 != 0 && a.quick.slide.is_some_and(|s| s.hwnd == h) => {
                a.slide_move(point_for(h, x, y))
            }
            0x202 if pin && a.quick.slide.is_some_and(|s| s.hwnd == h) => {
                a.slide_end(Some(point_for(h, x, y)))
            }
            0x205 if pin && a.quick.slide.is_none() => {
                let [x, y] = center(h);
                if let Err(e) = a.quick_toggle(Pt { x, y }, h, true) {
                    a.show_full();
                    a.tell(e)
                }
            }
            0x1f | 0x215 => {
                if pin && a.quick.slide.is_some_and(|s| s.hwnd == h) {
                    a.slide_end(None)
                }
                a.quick.pressed = None;
                a.quick.toast.pressed = false;
            }
            _ => return None,
        }
    }
    Some(0)
}
unsafe extern "system" fn procedure(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    let result = APP.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            if msg == 0xf {
                unsafe {
                    PostMessageW(h, 0x8092, 0, 0);
                }
            }
            return None;
        };
        if msg == 0x8092 {
            invalidate(h);
            return Some(0);
        }
        dispatch_quick(state.as_mut()?, h, msg, wp, lp)
    });
    result.unwrap_or_else(|| unsafe { DefWindowProcW(h, msg, wp, lp) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toast_short_and_action_sizes_are_unchanged() {
        let text = "已恢复原窗口位置";
        assert_eq!(toast_layout(text, false, 1000), (292, 52, text.into()));
        assert_eq!(toast_layout(text, true, 1000), (276, 52, text.into()));
    }

    #[test]
    fn toast_error_fits_wide_and_narrow_desktops_without_cutting_text() {
        let error = "未能确认目标位置，请检查窗口，程序不会重复移动。";
        for (available, rows) in [(1380, 1), (310, 2), (244, 2)] {
            let (width, height, message) = toast_layout(error, false, available);
            assert!(width <= available);
            assert_eq!(message.lines().count(), rows);
            assert_eq!(message.replace('\n', ""), error);
            assert!(
                message
                    .lines()
                    .all(|line| 14 * line.chars().count() as i32 <= width - 42)
            );
            assert_eq!(height, 52 + (rows as i32 - 1) * 20);
        }
    }
}
