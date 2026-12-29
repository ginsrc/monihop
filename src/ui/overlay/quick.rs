//! One independent, short-lived selection. The presentation engine receives a
//! source only on Cast. Browsing windows never changes the audience output.
use crate::app::*;
use crate::input::drag;
use crate::input::hotkeys as borrow_keys;
use crate::platform::desktop;
use crate::platform::desktop::{Screen, Window};
use crate::platform::win::*;
use crate::presentation::policy::{Output, Ticket};
use crate::presentation::resolution;
use crate::ui::draw::*;
use crate::ui::overlay::anchor;
use crate::ui::overlay::policy as rules;
use crate::ui::overlay::view::{self as ui, Cmd, Page};
use std::time::{Duration, Instant};

pub(crate) struct Quick {
    pub popup: H,
    pub popup_height: i32,
    pub hits: Vec<(R, Action)>,
    pub active: bool,
    pub hover: Option<Action>,
    pub pressed: Option<Action>,
    pub keyboard: Option<Action>,
    pub page: Page,
    pub mode: u8,
    pub here: usize,
    pub receiver: usize,
    pub target: Option<usize>,
    pub offset: usize,
    pub chosen: Option<usize>,
    pub list: Vec<Window>,
    pub items: Vec<ui::Item>,
    pub layout: u8,
    pub strategy: Strategy,
    pub slide: Option<crate::ui::overlay::shell::Slide>,
    pub follow: bool,
    pub smart: bool,
    pub hint: Option<(i32, i32)>,
    pub source: Option<Window>,
    pub note: String,
    pub last_pick: Instant,
    pub dark: bool,
    pub track_ok: bool,
    pub pins: Vec<Pin>,
    pub toast: Toast,
    pub ring: H,
    pub previous: Option<(Instant, H)>,
    pub origin: H,
    pub pointer: Pt,
    pub pending: Option<(Ticket, usize)>,
    pub auto_mini: bool,
    pub passive_front: H,
    pub saved_output: Output,
}
pub(crate) struct Pin {
    pub id: String,
    pub hwnd: H,
    pub dock: anchor::Dock,
    pub frame: Option<(i32, bool, Option<u8>)>,
}
#[derive(Default)]
pub(crate) struct Toast {
    pub hwnd: H,
    pub button: H,
    pub text: String,
    pub cmd: Option<Action>,
    pub pressed: bool,
}
impl Default for Quick {
    fn default() -> Self {
        Self {
            popup: 0,
            popup_height: 0,
            hits: vec![],
            active: false,
            hover: None,
            pressed: None,
            keyboard: None,
            page: Page::Main,
            mode: 0,
            here: 0,
            receiver: 0,
            target: None,
            offset: 0,
            chosen: None,
            list: vec![],
            items: vec![],
            layout: 0,
            strategy: Strategy::Mirror,
            slide: None,
            follow: false,
            smart: false,
            hint: None,
            source: None,
            note: String::new(),
            last_pick: Instant::now(),
            dark: false,
            track_ok: false,
            pins: vec![],
            toast: Toast::default(),
            ring: 0,
            previous: None,
            origin: 0,
            pointer: Pt::default(),
            pending: None,
            auto_mini: false,
            passive_front: 0,
            saved_output: Output::Idle,
        }
    }
}
impl Quick {
    pub fn open(&self) -> bool {
        self.active
    }
    pub fn current(&self) -> Option<&Window> {
        self.chosen.and_then(|i| self.list.get(i))
    }
    pub fn reset_hits(&mut self) {
        self.pressed = None;
        self.hover = None;
        self.keyboard = None;
        self.hits.clear();
        if self.active {
            invalidate(self.popup)
        }
    }
    pub fn nav(&mut self, page: Page) {
        self.page = page;
        self.offset = 0;
        self.note.clear();
        self.reset_hits()
    }
    pub fn pick(&mut self, w: Option<&Window>) {
        self.chosen = w.and_then(|old| self.list.iter().position(|x| desktop::same_window(x, old)));
        if self.current().is_some_and(|w| !w.resizable) {
            self.layout = 0
        }
    }
    pub fn pin(&self, s: &Screen) -> Option<anchor::Dock> {
        self.pins.iter().find(|p| p.id == s.id).map(|p| p.dock)
    }
    pub fn pin_rect(&self, s: &Screen) -> Option<R> {
        self.pin(s).map(|p| anchor::entry_rect(s, p))
    }
}
impl App {
    fn quick_busy(&self) -> bool {
        self.active() || self.prep.is_some()
    }
    pub fn quick_list(&mut self, lock: Option<&Window>) {
        let mut list = self.window_list(self.quick.mode == 3);
        let previous = &self.quick.list;
        list.sort_by_key(|w| {
            (
                if self.quick.mode == 1 {
                    desktop::monitor(w, &self.screens)
                } else {
                    None
                },
                previous
                    .iter()
                    .position(|x| desktop::same_window(w, x))
                    .unwrap_or(usize::MAX),
            )
        });
        self.quick.items = list
            .iter()
            .enumerate()
            .map(|(index, w)| {
                let screen = desktop::monitor(w, &self.screens);
                let pos = if desktop::minimized(w) {
                    "最小化"
                } else if let Some(n) = screen {
                    let r = self.screens[n].work;
                    let y = w.rect[1] + w.rect[3] - r[1] - r[3];
                    if y.abs() < (r[3] - r[1]) / 7 {
                        "居中"
                    } else if y < 0 {
                        "偏上"
                    } else {
                        "偏下"
                    }
                } else {
                    "屏外"
                };
                ui::Item {
                    index,
                    hwnd: w.hwnd,
                    app: self.label(w),
                    screen,
                    hint: format!("{pos} · {:02}", index + 1),
                }
            })
            .collect();
        self.quick.list = list;
        self.quick.pick(lock);
        self.quick.last_pick = Instant::now();
        if lock.is_some() && self.quick.chosen.is_none() && self.loan.is_none() {
            self.quick.note = "原窗口已不可用，请点「换窗」重新选择。".into()
        }
        self.quick.reset_hits();
    }
    fn quick_hint(&mut self) {
        self.quick.hint = if self.quick.mode != 3 || self.quick_busy() {
            None
        } else {
            self.quick
                .target
                .filter(|&i| i != self.quick.here)
                .and_then(|i| resolution::smart_size(&self.screens, i).ok())
        };
        if self.quick.hint.is_none() && !self.quick_busy() {
            self.quick.smart = false
        }
    }
    pub fn quick_paint(&mut self, dc: H) {
        let q = &self.quick;
        let mut c = Canvas::start_width(q.popup, dc, q.hover.or(q.keyboard), ui::WIDTH);
        let live = if self.active() {
            Some(
                self.live
                    .as_ref()
                    .map(|p| self.label(&p.source))
                    .unwrap_or_else(|| self.presentation_status().0.to_string()),
            )
        } else {
            None
        };
        let smart_hint = q.hint.map(|(w, h)| format!("{w} × {h}"));
        let view = ui::View {
            page: q.page,
            dark: q.dark,
            mode: q.mode,
            screens: &self.screens,
            here: q.here,
            selected: q.chosen,
            receiver: q.receiver,
            target: q.target,
            items: &q.items,
            offset: q.offset,
            layout: q.layout,
            dock: self.borrow.keys.layout(),
            strategy: q.strategy,
            resizable: q.current().is_some_and(|w| w.resizable),
            follow: q.follow,
            smart: q.smart,
            smart_hint,
            loan: self.loan.is_some(),
            borrowed: self.loan.as_ref().map(|u| {
                let w = u.borrowed_window();
                ui::Item {
                    index: 0,
                    hwnd: w.hwnd,
                    app: self.label(w),
                    hint: String::new(),
                    screen: u
                        .origin_id()
                        .and_then(|id| self.screens.iter().position(|s| s.id == id)),
                }
            }),
            live,
            frozen: matches!(self.gate.output, Output::Frozen(_)) || self.auto_paused(),
            black: self.gate.output == Output::Black,
            busy: self.prep.is_some(),
            pin: self.screens.get(q.here).and_then(|s| q.pin(s)),
            drag: self.drag,
            jump_key: self.shortcut_caption(borrow_keys::Hotkey::Next),
            note: &q.note,
        };
        ui::paint(&mut c, &view);
        if let Some(id) = q.keyboard
            && let Some((r, _)) = c.hits.iter().find(|(_, act)| *act == id).copied()
        {
            c.focus_ring(r, if q.dark { 0xa7cbff } else { 0x103ba2 })
        }
        self.quick.hits = c.finish(dc);
    }
    fn quick_mode(&mut self, m: u8) {
        let w = self.quick.current().cloned();
        self.quick.mode = m;
        self.quick.nav(Page::Main);
        // Mouse navigation needs no window refresh. Preserve the current
        // choice for users switching back to Send after looking at the map.
        if m != 2 {
            self.quick_list(w.as_ref());
        }
        self.quick_hint();
        if self.screens.len() == 1 {
            self.quick.note = "仅有一个显示器，请先连接扩展屏。".into()
        }
    }
    pub fn quick_toggle(&mut self, point: Pt, origin: H, more: bool) -> Result<(), String> {
        if self.quick.open() {
            if more && self.quick.page != Page::More {
                self.quick.nav(Page::More)
            } else {
                self.quick_close(true)
            }
            self.resize_popup();
            return Ok(());
        }
        if self.quick.previous.take().is_some_and(|(when, from)| {
            from == origin && !more && when.elapsed() < Duration::from_millis(340)
        }) {
            return Ok(());
        }
        let front = anchor::lock_source();
        // A private crop/project review belongs to the full panel. Do not
        // replace a staged surface, or publish its source as an entire window.
        if (self.prep.is_some() && !self.direct_pending())
            || (self.active() && !self.single_window_mode())
        {
            self.show_full();
            return Ok(());
        }
        if self.recheck().is_err() {
            self.refresh()
        }
        let mut here =
            anchor::at(&self.screens, point).ok_or("无法确认入口屏，请检查扩展桌面。")?;
        let mut p = point;
        let busy = self.quick_busy();
        if busy && here == self.target {
            here = self.local();
            let a = self.screens.get(here).ok_or("操作屏已断开。")?.work;
            p = Pt {
                x: a[2] - 16,
                y: a[3] - 16,
            };
            if here == self.target {
                return Err("请从操作屏打开快捷面板。".into());
            }
        }
        drag::cancel();
        self.toast_hide();
        let q = &mut self.quick;
        q.origin = origin;
        q.here = here;
        q.pointer = p;
        q.mode = if busy {
            3
        } else if self.loan.is_some() {
            1
        } else {
            0
        };
        q.nav(if more { Page::More } else { Page::Main });
        q.source = front.clone();
        q.receiver = here;
        q.target = if busy {
            Some(self.target)
        } else {
            rules::default_target(here, self.screens.len())
        };
        q.smart = busy && self.match_primary;
        q.layout = self.layout;
        q.follow = self.follow;
        q.strategy = if busy {
            self.strategy
        } else {
            self.borrow.prefs.strategy
        };
        q.list.clear();
        q.saved_output = self.gate.output;
        let selected = if busy { None } else { front.as_ref() };
        if more {
            self.quick.items.clear();
            self.quick.chosen = None;
        } else {
            self.quick_list(selected);
        }
        self.quick_hint();
        if !more && !self.quick.track_ok && self.quick.chosen.is_none() && !busy {
            self.quick.note = "未确认前台应用，请点「换窗」选择。".into()
        }
        if self.screens.len() == 1 {
            self.quick.note = "仅有一个显示器，请先连接扩展屏。".into()
        }
        self.popup_show()
    }
    // Expanding and contracting must never publish a source. Carry over its
    // identity, not its ordinal, since the two pickers filter differently.
    pub fn show_simple(&mut self) -> Result<(), String> {
        if self.prep.is_some() {
            return Err("请先完成预览。".into());
        }
        if self.active() && !self.single_window_mode() {
            self.mini(true);
            return Ok(());
        }
        self.recheck()?;
        let here = self.local();
        let area = self.screens.get(here).ok_or("未连接操作屏。")?.work;
        let point = Pt {
            x: area[2] - 26,
            y: area[3] - 44,
        };
        let selected = self.entry().cloned().filter(|w| {
            self.live
                .as_ref()
                .is_none_or(|b| !desktop::same_window(&b.source, w))
        });
        let busy = self.active();
        let q = &mut self.quick;
        q.origin = self.hwnd;
        q.pointer = point;
        q.source = selected.clone();
        q.here = here;
        q.mode = if busy { 3 } else { self.mode };
        q.strategy = self.strategy;
        q.receiver = if q.mode == 1 { self.target } else { here };
        q.target = if q.mode == 3 || q.mode == 0 {
            Some(self.target)
        } else {
            rules::default_target(here, self.screens.len())
        };
        q.smart = self.match_primary;
        q.follow = self.follow;
        q.layout = self.layout;
        q.saved_output = self.gate.output;
        q.nav(if self.picker_open && matches!(self.mode, 0 | 3) {
            Page::Windows
        } else {
            Page::Main
        });
        self.quick_list(selected.as_ref());
        self.quick_hint();
        self.popup_show()?;
        if busy && (self.borrow.prefs.controls || !self.tray) {
            self.mini(true)
        } else {
            hide(self.hwnd);
            self.remove_small();
        }
        Ok(())
    }
    fn quick_step(&mut self, by: i8) {
        let q = &mut self.quick;
        let (rows, count) = match (q.page, q.mode) {
            (Page::More, _) => return,
            (Page::Windows, _) => (ui::ROWS, q.items.len()),
            (Page::Main, 1) => (
                ui::BORROW_ROWS,
                q.items
                    .iter()
                    .filter(|w| w.screen != Some(q.receiver))
                    .count(),
            ),
            _ => (ui::page_len(&self.screens), self.screens.len()),
        };
        q.offset = rules::clamp_page(q.offset, by, rows, count);
        q.reset_hits()
    }
    fn quick_send(&mut self, from: Window, n: usize, loan: bool) -> Result<(), String> {
        if !rules::allowed(u8::from(loan), self.quick_busy(), self.loan.is_some()) {
            return Err("请先结束演示或送回已借窗口。".into());
        }
        let from = desktop::inspect(from.hwnd)
            .filter(|x| desktop::same_window(&from, x))
            .ok_or("窗口已改变，请换窗重试。")?;
        let layout = self.quick.layout;
        let follow = self.follow;
        self.follow = !loan && self.quick.follow;
        let result = self.move_one(from, n, layout, loan);
        self.follow = follow;
        result?;
        if loan && self.borrow.ready {
            self.quick_close(false);
            return Ok(());
        }
        let text = if loan {
            "已借到这里".into()
        } else if self.note.contains("未能跟随") {
            self.note.clone()
        } else {
            format!("已送到{}", screen_name(n, &self.screens[n]))
        };
        self.quick_close(true);
        self.toast_show(
            self.quick.here,
            &text,
            Some(if loan { Action::Return } else { Action::Undo }),
        );
        Ok(())
    }
    fn quick_cast(&mut self, w: Window) -> Result<(), String> {
        if self.prep.is_some() || self.loan.is_some() {
            return Err("请先处理当前预览或借窗。".into());
        }
        let target = self.quick.target.ok_or("请选择演示屏。")?;
        if target >= self.screens.len()
            || target == self.quick.here
            || (self.active() && self.target != target)
        {
            return Err("请选择独立的演示屏。".into());
        }
        let fresh = desktop::inspect_presentable(w.hwnd)
            .filter(|x| desktop::same_window(&w, x))
            .ok_or("原窗口已变化，请重新选择。")?;
        if desktop::monitor(&fresh, &self.screens) == Some(target)
            || (!desktop::minimized(&fresh)
                && !physically_separate(visible_bounds(w.hwnd), self.screens[target].area))
        {
            return Err("请先将原窗口移回操作屏。".into());
        }
        if !self.active() {
            if self.local() == target
                || !physically_separate(visible_bounds(self.hwnd), self.screens[target].area)
            {
                self.locate_panel(self.quick.here)?;
            }
            self.mode = 3;
            self.strategy = Strategy::Mirror;
            self.target = target;
            self.update_smart_size();
            self.match_primary = self.quick.smart && self.match_available();
            if self.quick.smart && !self.match_primary {
                return Err("匹配尺寸已改变，请重新确认。".into());
            }
        }
        if !self.single_window_mode() {
            return Err("请从完整面板继续演示。".into());
        }
        self.refresh_list(w.hwnd);
        if !self
            .entry()
            .is_some_and(|x| desktop::same_window(x, &fresh))
        {
            return Err("窗口已变化，请重新选择。".into());
        }
        self.act(Action::Cast)?;
        if let Some(p) = &self.prep {
            self.quick.pending = Some((p.ticket, self.quick.here));
            self.quick.note = "正在连接，首帧就绪后开始展示。".into();
            self.reconcile_pins();
        }
        Ok(())
    }
    pub fn quick_after_tick(&mut self) {
        if let Some((ticket, here)) = self.quick.pending
            && self.prep.as_ref().is_none_or(|p| p.ticket != ticket)
        {
            self.quick.pending = None;
            if self.live.as_ref().is_some_and(|p| p.ticket == ticket) {
                self.quick_close(true);
                if !self.compact && (self.borrow.prefs.controls || !self.tray) {
                    self.quick.auto_mini = !viewable(self.hwnd);
                    self.mini(true)
                }
                self.toast_hide();
            } else if self.quick.open() {
                self.quick.note = self.note.clone();
                self.quick.reset_hits()
            } else {
                self.toast_show(here, &self.note.clone(), None)
            }
        }
        if self.quick.open() && self.gate.output != self.quick.saved_output {
            self.quick.saved_output = self.gate.output;
            self.quick.reset_hits();
        }
        self.resize_popup();
    }
    pub fn quick_command(&mut self, cmd: Cmd) -> Result<(), String> {
        if !self.quick.open() {
            return Ok(());
        }
        self.quick.note.clear();
        self.quick.reset_hits();
        let mode = self.quick.mode;
        if matches!(
            cmd,
            Cmd::Screen(_)
                | Cmd::Pick(_)
                | Cmd::Cast
                | Cmd::Dock(_)
                | Cmd::Pin
                | Cmd::Smart
                | Cmd::Refresh
        ) {
            self.recheck()?;
        }
        match cmd {
            Cmd::Close => self.quick_close(true),
            Cmd::More => self.quick.nav(Page::More),
            Cmd::Settings => self.shortcut_settings()?,
            Cmd::Back => {
                if self.quick.page == Page::More
                    && self.quick.list.is_empty()
                    && self.quick.mode != 2
                {
                    let source = self.quick.source.clone();
                    self.quick_list(source.as_ref());
                }
                self.quick.nav(Page::Main)
            }
            Cmd::Panel => {
                let chosen = self.quick.current().cloned().or_else(|| {
                    (self.quick.page == Page::More)
                        .then(|| self.quick.source.clone())
                        .flatten()
                });
                if !self.quick_busy() {
                    self.mode = mode;
                    if mode == 3 {
                        self.strategy = self.quick.strategy;
                    }
                    self.follow = self.quick.follow;
                    if mode == 0 && chosen.as_ref().is_some_and(|w| w.resizable) {
                        self.layout = self.quick.layout;
                    }
                    self.target = if mode == 1 {
                        self.quick.receiver
                    } else {
                        self.quick.target.unwrap_or_else(|| {
                            self.screens.iter().position(|s| !s.primary).unwrap_or(0)
                        })
                    };
                    self.refresh_list(chosen.as_ref().map_or(0, |w| w.hwnd));
                    if let (Some(selected), Some(current)) = (&chosen, self.entry())
                        && !desktop::same_window(selected, current)
                    {
                        self.selection = usize::MAX;
                    }
                    self.update_smart_size();
                    self.match_primary = mode == 3 && self.quick.smart && self.match_available();
                    self.tell(if mode == 3 {
                        "选择窗口后即可投屏。"
                    } else {
                        "点托盘图标可随时打开快捷屏幕图。"
                    });
                }
                let picker = self.quick.page == Page::Windows && mode != 1;
                if self.active()
                    && self.prep.is_none()
                    && let Some(w) = chosen.as_ref()
                {
                    self.refresh_list(w.hwnd);
                    if !self
                        .entry()
                        .is_some_and(|entry| desktop::same_window(entry, w))
                    {
                        self.selection = usize::MAX;
                    }
                }
                self.show_full();
                self.picker_open = picker;
                self.mirror();
                invalidate(self.hwnd)
            }
            Cmd::Quit => {
                if self.loan.is_some() || self.quick_busy() {
                    return Err("请先结束借用或演示。".into());
                }
                self.quick_close(false);
                unsafe {
                    PostMessageW(self.hwnd, 0x10, 0, 0);
                }
            }
            Cmd::Mode(m) if m < 4 => {
                if !rules::allowed(m, self.quick_busy(), self.loan.is_some())
                    && !(m == 1 && self.loan.is_some() && !self.quick_busy())
                {
                    return Err("结束演示后可切换操作。".into());
                }
                self.quick_mode(m);
            }
            Cmd::Refresh | Cmd::Windows => {
                let old = self.quick.current().cloned();
                if cmd == Cmd::Windows {
                    self.quick.nav(Page::Windows)
                }
                self.quick_list(old.as_ref());
                self.quick_step(0);
            }
            Cmd::Screen(i) if i < self.screens.len() => {
                if !rules::allowed(mode, self.quick_busy(), self.loan.is_some())
                    || self.quick_busy()
                {
                    return Err("请先结束演示或送回已借窗口。".into());
                }
                if self.screens[i].id.is_empty()
                    || self
                        .screens
                        .iter()
                        .filter(|s| s.id == self.screens[i].id)
                        .count()
                        != 1
                {
                    return Err("无法确认显示器，请检查扩展模式。".into());
                }
                match mode {
                    0 => self.quick_send(
                        self.quick.current().cloned().ok_or("请先选择一扇窗口。")?,
                        i,
                        false,
                    )?,
                    1 => {
                        self.quick.receiver = i;
                        self.quick.offset = 0
                    }
                    2 if i != self.quick.here => {
                        desktop::jump(&self.screens[i])?;
                        self.quick_close(true);
                        self.show_ring(i);
                    }
                    3 if i != self.quick.here => {
                        self.quick.target = Some(i);
                        self.quick_hint()
                    }
                    _ => (),
                }
            }
            Cmd::Pick(i) => {
                let w = self
                    .quick
                    .list
                    .get(i)
                    .cloned()
                    .ok_or("请刷新后重新选择。")?;
                if self.quick.page == Page::Main && mode == 1 {
                    self.quick_send(w, self.quick.receiver, true)?;
                } else {
                    let present = if mode == 3 {
                        desktop::inspect_presentable(w.hwnd)
                    } else {
                        desktop::inspect(w.hwnd)
                    };
                    if !present.is_some_and(|fresh| desktop::same_window(&fresh, &w)) {
                        self.quick_list(None);
                        return Err("窗口已变化，请重新选择。".into());
                    }
                    self.quick.pick(Some(&w));
                    self.quick.nav(Page::Main);
                }
            }
            Cmd::Page(by) => self.quick_step(by),
            Cmd::Layout(l) if l <= 4 => {
                self.quick.layout = l;
                self.layout = l;
                self.save_preferences()?;
                invalidate(self.hwnd)
            }
            Cmd::BorrowLayout(l) if l <= 2 => self.set_borrow_layout(l)?,
            Cmd::Follow => {
                self.quick.follow = !self.quick.follow;
                self.follow = self.quick.follow;
                self.save_preferences()?;
                invalidate(self.hwnd)
            }
            Cmd::Smart if !self.quick_busy() && self.quick.hint.is_some() => {
                self.quick.smart = !self.quick.smart
            }
            Cmd::Cast => {
                if self.quick.strategy != Strategy::Mirror {
                    return Err("请从完整面板确认演示范围。".into());
                }
                if !rules::allowed(3, self.quick_busy(), self.loan.is_some()) {
                    return Err("请先送回借窗或留在这里。".into());
                }
                let w = self
                    .quick
                    .current()
                    .cloned()
                    .ok_or("请先选择要展示的窗口。")?;
                self.quick_cast(w)?
            }
            Cmd::Freeze if matches!(self.gate.output, Output::Frozen(_)) || self.auto_paused() => {
                let w = self
                    .live
                    .as_ref()
                    .map(|v| v.source.clone())
                    .ok_or("请重新选择要展示的窗口。")?;
                self.quick_cast(w)?
            }
            Cmd::Freeze | Cmd::Black => {
                self.act(if cmd == Cmd::Freeze {
                    Action::Freeze
                } else {
                    Action::Black
                })?;
                self.quick.chosen = None;
                self.quick.saved_output = self.gate.output;
                if self.gate.output == Output::Black {
                    self.quick.note = "已遮屏。换窗后确认投屏，或直接结束。".into()
                }
            }
            Cmd::End => {
                self.quick.pending = None;
                if self.active() {
                    self.end_display()?
                } else if self.direct_pending() {
                    self.cancel()
                }
                self.quick_close(true);
                if self.borrow.prefs.brief {
                    self.toast_show(self.quick.here, "演示已结束", None);
                }
                self.reconcile_pins()
            }
            Cmd::Return | Cmd::Keep => {
                self.act(if cmd == Cmd::Return {
                    Action::Return
                } else {
                    Action::Keep
                })?;
                if self.loan.is_none() {
                    self.quick_close(true);
                    if cmd == Cmd::Keep {
                        self.toast_show(self.quick.here, "已留在这里", Some(Action::Undo))
                    } else if self.borrow.prefs.brief {
                        self.toast_show(self.quick.here, "窗口已送回原位", None)
                    }
                }
                self.reconcile_pins();
            }
            Cmd::Pin | Cmd::Dock(_) => {
                let original = self
                    .screens
                    .get(self.quick.here)
                    .and_then(|s| self.quick.pin(s));
                self.toggle_pin(cmd)?;
                if let Err(e) = self.save_preferences() {
                    let current = self
                        .screens
                        .get(self.quick.here)
                        .and_then(|s| self.quick.pin(s));
                    if original.is_some() != current.is_some() {
                        self.toggle_pin(Cmd::Pin)?;
                    }
                    if let Some(dock) = original {
                        self.toggle_pin(Cmd::Dock(dock))?;
                    }
                    return Err(e);
                }
                self.refresh_dock_setting();
                self.borrow_refresh();
            }
            Cmd::Drag => {
                self.act(Action::Drag)?;
                self.quick.note = self.note.clone()
            }
            _ => return Err("操作已失效，请重新打开。".into()),
        }
        self.resize_popup();
        Ok(())
    }
    pub fn quick_exec(&mut self, cmd: Cmd) {
        if let Err(e) = self.quick_command(cmd) {
            self.quick.note = e.clone();
            if self.quick.open() {
                self.quick.reset_hits()
            } else {
                self.tell(e)
            }
        }
    }
    pub fn quick_drop(&mut self, h: H, index: usize) {
        if !self.drag
            || self.quick.open()
            || self.borrow_overlay_open()
            || self.quick_busy()
            || self.loan.is_some()
        {
            drag::cancel();
            return;
        }
        let Some((w, target, layout, origin)) = drag::take_drop(h, index, &self.screens) else {
            return;
        };
        let here = desktop::monitor(&origin, &self.screens).unwrap_or(self.local());
        if let Err(e) = self.apply_drag(w, target, layout, &origin) {
            self.tell(e.clone());
            self.toast_show(here, &e, None);
        }
    }
    pub(crate) fn apply_drag(
        &mut self,
        w: Window,
        target: usize,
        layout: u8,
        origin: &Window,
    ) -> Result<(), String> {
        if !self.drag || self.quick.open() || self.quick_busy() || self.loan.is_some() {
            return Err("暂时无法投放，请先结束演示或归还借窗。".into());
        }
        self.screens = self.checked_screens()?;
        let here = desktop::monitor(origin, &self.screens).ok_or("无法确认来源屏。")?;
        let to = self.screens.get(target).ok_or("目标屏不可用。")?;
        let undo = desktop::drag_send(&w, to, layout, origin)?;
        let name = screen_name(target, to);
        let text = match layout {
            0 => format!("已送到{name}"),
            4 => format!("已收起 · 在{name}还原"),
            _ => format!("已送到{name} · {}", drag::layout_name(layout, to)),
        };
        self.undo = Some(undo);
        self.tell(text.clone());
        self.toast_show(here, &text, Some(Action::Undo));
        self.refresh_list(w.hwnd);
        Ok(())
    }
}
