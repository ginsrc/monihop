//! Panel settings are stored separately from shortcut assignments. Do not
//! change a hotkey registration to update an unrelated panel setting.
use crate::app::*;
use crate::input::drag;
use crate::input::hotkeys::Hotkey;
use crate::platform::win::*;
use crate::ui::overlay::anchor::Dock;
use crate::ui::overlay::shell as quick_shell;
use crate::ui::overlay::view::Cmd;
use std::collections::BTreeMap;
use std::path::PathBuf;
mod file;
mod login;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Section {
    General,
    #[default]
    Entry,
    Mouse,
    Displays,
    Present,
    Keys,
    Info,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    Section(Section),
    Theme(u8),
    Startup,
    Tray(bool),
    Brief,
    Pin,
    ResetDock,
    Screen,
    Drag,
    Layout(u8),
    Borrow(u8),
    Follow,
    Controls,
    DefaultMode(Strategy),
    Diagnostics,
    Update,
}
#[derive(Clone)]
pub(crate) struct Prefs {
    pub(crate) tray_full: bool,
    pub(crate) theme: u8,
    pub(crate) brief: bool,
    pub(crate) controls: bool,
    pub(crate) strategy: Strategy,
    pub(crate) startup: Option<bool>,
    pub(crate) section: Section,
    pub(crate) screen: usize,
    pub(crate) pinned: Option<Dock>,
    offline: Vec<(String, Dock)>,
    failed_pins: Vec<String>,
    grips: BTreeMap<String, u16>,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            tray_full: false,
            theme: 0,
            brief: true,
            controls: true,
            strategy: Strategy::Mirror,
            startup: None,
            section: Section::Entry,
            screen: 0,
            pinned: None,
            offline: vec![],
            failed_pins: vec![],
            grips: BTreeMap::new(),
        }
    }
}
fn config_dir() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("MoniHop").join("config"))
        .ok_or_else(|| "无法访问本机配置目录。".into())
}
impl App {
    pub(crate) fn pref_dark(&self) -> bool {
        match self.borrow.prefs.theme {
            1 => false,
            2 => true,
            _ => quick_shell::dark_theme(),
        }
    }
    pub(crate) fn set_borrow_layout(&mut self, n: u8) -> Result<(), String> {
        self.borrow.keys.set_layout(n)?;
        if self.borrow.open {
            invalidate(self.borrow.menu)
        }
        invalidate(self.hwnd);
        Ok(())
    }
    pub(crate) fn grip_fraction(&self, id: &str) -> u16 {
        self.borrow.prefs.grips.get(id).copied().unwrap_or(5000)
    }
    pub(crate) fn save_grip_fraction(&mut self, id: &str, at: u16) -> Result<(), String> {
        if id.trim().is_empty() || self.screens.iter().filter(|s| s.id == id).count() != 1 {
            return Err("无法唯一识别这块屏幕，未保存把手位置。".into());
        }
        if at > 10000 {
            return Err("把手位置超出屏幕范围。".into());
        }
        self.recheck()?;
        let before = self.borrow.prefs.grips.clone();
        if at == 5000 {
            self.borrow.prefs.grips.remove(id);
        } else {
            self.borrow.prefs.grips.insert(id.to_owned(), at);
        }
        if before == self.borrow.prefs.grips {
            return Ok(());
        }
        if let Err(e) = self.save_preferences() {
            self.borrow.prefs.grips = before;
            return Err(e);
        }
        if self.shortcut_open() {
            invalidate(self.borrow.menu)
        }
        Ok(())
    }
    pub(crate) fn save_preferences(&self) -> Result<(), String> {
        let p = &self.borrow.prefs;
        let mut pins: Vec<_> = self
            .quick
            .pins
            .iter()
            .map(|q| (q.id.clone(), q.dock))
            .collect();
        for (id, c) in &p.offline {
            if !pins.iter().any(|(other, _)| other == id) {
                pins.push((id.clone(), *c))
            }
        }
        let store = file::Saved {
            tray_full: p.tray_full,
            theme: p.theme,
            brief: p.brief,
            controls: p.controls,
            mode: Strategy::ALL
                .iter()
                .position(|mode| *mode == p.strategy)
                .unwrap_or(0) as u8,
            layout: self.layout,
            follow: self.follow,
            drag: self.drag,
            grips: p.grips.clone(),
            pins,
        };
        store
            .write(&config_dir()?)
            .map_err(|_| "无法写入面板设置，请检查目录权限。".into())
    }
    pub(crate) fn load_preferences(&mut self) {
        self.drag = true;
        let result = config_dir().and_then(|dir| {
            file::Saved::load(&dir).map_err(|_| "面板设置读取失败，已采用默认值。".to_string())
        });
        let s = match result {
            Ok(s) => s,
            Err(e) => {
                self.tell(e);
                return;
            }
        };
        self.borrow.prefs = Prefs {
            tray_full: s.tray_full,
            theme: s.theme,
            brief: s.brief,
            controls: s.controls,
            strategy: Strategy::ALL[s.mode as usize],
            offline: s.pins,
            grips: s.grips,
            ..Prefs::default()
        };
        self.strategy = self.borrow.prefs.strategy;
        self.drag = s.drag;
        self.layout = s.layout;
        self.quick.layout = s.layout;
        self.follow = s.follow;
        self.quick.follow = s.follow;
        self.quick.dark = self.pref_dark();
        self.restore_pins();
    }
    pub(crate) fn restore_pins(&mut self) {
        if self.borrow.prefs.offline.is_empty() {
            return;
        }
        for (id, dock) in std::mem::take(&mut self.borrow.prefs.offline) {
            let mut candidates = self.screens.iter().enumerate().filter(|(_, s)| s.id == id);
            let Some((i, _)) = candidates.next().filter(|_| candidates.next().is_none()) else {
                self.borrow.prefs.failed_pins.retain(|s| s != &id);
                self.borrow.prefs.offline.push((id, dock));
                continue;
            };
            if self.quick.pin(&self.screens[i]).is_some() {
                self.borrow.prefs.failed_pins.retain(|s| s != &id);
                continue;
            }
            // A failed pin stays in the saved snapshot. Do not repeatedly
            // recreate it on every timer tick while the screen is attached.
            if self.borrow.prefs.failed_pins.contains(&id) {
                self.borrow.prefs.offline.push((id, dock));
                continue;
            }
            if let Err(e) = self.pin_at(i, Some(dock)) {
                self.borrow.prefs.failed_pins.push(id.clone());
                self.borrow.prefs.offline.push((id, dock));
                self.tell(e)
            }
        }
    }
    fn pin_at(&mut self, i: usize, value: Option<Dock>) -> Result<(), String> {
        let old = self.quick.here;
        self.quick.here = i;
        let result = (|| {
            let pin = self.quick.pin(self.screens.get(i).ok_or("屏幕已断开。")?);
            if pin.is_some() != value.is_some() {
                self.toggle_pin(Cmd::Pin)?;
            }
            if let Some(dock) = value
                && self.quick.pin(&self.screens[i]) != value
            {
                self.toggle_pin(Cmd::Dock(dock))?
            }
            Ok(())
        })();
        self.quick.here = old;
        result
    }
    /// Keep a visible settings window in sync with the real entry. A move
    /// on another display must not change the display being configured.
    pub(crate) fn refresh_dock_setting(&mut self) {
        if !self.shortcut_open() {
            return;
        }
        let current = self
            .screens
            .get(self.borrow.prefs.screen)
            .and_then(|s| self.quick.pin(s));
        if current != self.borrow.prefs.pinned {
            self.borrow.prefs.pinned = current;
            invalidate(self.borrow.menu)
        }
    }
    pub(crate) fn setup_settings(&mut self, screen: usize) {
        self.borrow.prefs.screen = screen;
        self.borrow.prefs.pinned = self.screens.get(screen).and_then(|s| self.quick.pin(s));
        self.borrow.prefs.startup = login::enabled().ok();
    }
    pub(crate) fn set_pref(&mut self, cmd: Setting) -> Result<String, String> {
        use Setting::*;
        let old = self.borrow.prefs.clone();
        let screen = old.screen;
        let previous = (self.layout, self.follow, self.drag);
        match cmd {
            Section(k) => {
                self.borrow.prefs.section = k;
                self.borrow.keyboard = None;
                self.borrow.hot = None;
                return Ok(String::new());
            }
            Screen => {
                let next = (screen + 1) % self.screens.len().max(1);
                self.setup_settings(next);
                return Ok(String::new());
            }
            Startup => {
                let was = old.startup.ok_or("当前无法确认登录项，未修改。")?;
                login::set(!was)?;
                self.borrow.prefs.startup = Some(!was);
                return Ok(if was {
                    "已关闭本用户的登录启动。"
                } else {
                    "已设置本用户登录启动。请保留当前程序位置。"
                }
                .into());
            }
            Tray(v) => self.borrow.prefs.tray_full = v,
            Brief => self.borrow.prefs.brief = !old.brief,
            Theme(t) => self.borrow.prefs.theme = t,
            Controls => self.borrow.prefs.controls = !old.controls,
            DefaultMode(mode) => self.borrow.prefs.strategy = mode,
            Drag => {
                drag::set_enabled(self.hwnd, !self.drag || self.loan.is_some())?;
                self.drag = !self.drag
            }
            Follow => self.follow = !self.follow,
            Layout(n) => self.layout = n,
            Borrow(n) => {
                self.set_borrow_layout(n)?;
                return Ok("已保存借窗布局。".into());
            }
            Pin | ResetDock => {
                self.recheck()?;
                let value = if cmd == Pin && old.pinned.is_some() {
                    None
                } else {
                    Some(Dock::default())
                };
                self.pin_at(screen, value)?;
                self.borrow.prefs.pinned = value
            }
            Update => return self.update_clicked(),
            Diagnostics => {
                let count = Hotkey::ALL
                    .iter()
                    .filter(|k| self.borrow.keys.registered(**k))
                    .count();
                return Ok(format!(
                    "已识别 {} 屏 · {} 个全局热键已注册 · 托盘{}",
                    self.screens.len(),
                    count,
                    if self.tray { "在线" } else { "不可用" }
                ));
            }
        }
        if let Err(e) = self.save_preferences() {
            self.borrow.prefs = old;
            (self.layout, self.follow, self.drag) = previous;
            if matches!(cmd, Pin | ResetDock) {
                self.pin_at(screen, self.borrow.prefs.pinned)?;
            }
            if cmd == Drag {
                drag::set_enabled(self.hwnd, self.drag || self.loan.is_some())?;
            }
            return Err(e);
        }
        if cmd == Follow {
            self.quick.follow = self.follow
        }
        if matches!(cmd, Layout(_)) {
            self.quick.layout = self.layout
        }
        if let DefaultMode(mode) = cmd
            && self.mode != 3
            && !self.active()
            && self.prep.is_none()
        {
            self.strategy = mode
        }
        self.quick.dark = self.pref_dark();
        invalidate(self.hwnd);
        self.reconcile_pins();
        Ok(if matches!(cmd, DefaultMode(_)) {
            "默认方式在下次进入演示时生效。"
        } else {
            "设置已保存。"
        }
        .into())
    }
}
