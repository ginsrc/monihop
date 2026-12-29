//! Manage UI-thread hotkeys. No keyboard hooks, text input or key history.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const ALT: u32 = 1;
const CTRL: u32 = 2;
const SHIFT: u32 = 4;
const NO_REPEAT: u32 = 0x4000;
const FIRST: i32 = 0x4d40;

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterHotKey(hwnd: isize, id: i32, modifiers: u32, vk: u32) -> i32;
    fn UnregisterHotKey(hwnd: isize, id: i32) -> i32;
    fn GetKeyState(key: i32) -> i16;
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(usize)]
pub(crate) enum Hotkey {
    Borrow,
    Next,
    Previous,
    Primary,
}

impl Hotkey {
    pub(crate) const ALL: [Self; 4] = [Self::Borrow, Self::Next, Self::Previous, Self::Primary];

    fn id(self) -> i32 {
        FIRST + 2 * self as i32
    }

    fn name(self) -> &'static str {
        match self {
            Self::Borrow => "借窗口",
            Self::Next => "下一屏",
            Self::Previous => "上一屏",
            Self::Primary => "回主屏",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Chord {
    mods: u32,
    vk: u32,
}
impl Chord {
    fn label(self) -> String {
        let mut text = String::new();
        for (flag, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if self.mods & flag != 0 {
                text.push_str(name)
            }
        }
        text.push(match self.vk {
            0x25 => '←',
            0x26 => '↑',
            0x27 => '→',
            0x28 => '↓',
            c => c as u8 as char,
        });
        text
    }
}

fn allowed(mods: u32, vk: u32) -> bool {
    if mods & !(CTRL | ALT | SHIFT) != 0 {
        return false;
    }
    if (0x25..=0x28).contains(&vk) {
        return mods & (CTRL | ALT) == (CTRL | ALT);
    }
    let Ok(key) = u8::try_from(vk) else {
        return false;
    };
    if !(key.is_ascii_uppercase() || key.is_ascii_digit()) {
        return false;
    }
    // Preserve ordinary typing and common editing commands.
    if mods == (CTRL | SHIFT) {
        return !b"ACFNOPSTVWXZ".contains(&key);
    }
    mods & ALT != 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Prefs {
    grip: bool,
    layout: u8,
    relative: bool,
    shortcuts: [Option<Chord>; Hotkey::ALL.len()],
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            grip: true,
            layout: 0,
            relative: false,
            shortcuts: [
                Some(Chord {
                    mods: ALT,
                    vk: b'J' as u32,
                }),
                Some(Chord {
                    mods: CTRL | ALT,
                    vk: b'M' as u32,
                }),
                None,
                None,
            ],
        }
    }
}
const FILE_NAME: &str = "shortcuts-v2.txt";
fn flag(s: &str) -> Option<bool> {
    match s {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}
impl Prefs {
    fn shortcut(&self, key: Hotkey) -> Option<Chord> {
        self.shortcuts[key as usize]
    }
    fn encode(self) -> String {
        let mut data = format!(
            "{} {} {}",
            u8::from(self.grip),
            self.layout,
            u8::from(self.relative)
        );
        for chord in self.shortcuts {
            let Chord { mods, vk } = chord.unwrap_or(Chord { mods: 0, vk: 0 });
            data.push_str(&format!(" {mods} {vk}"));
        }
        data
    }
    fn decode(input: &str) -> Option<Self> {
        let mut parts = input.split_ascii_whitespace();
        let grip = flag(parts.next()?)?;
        let layout = parts.next()?.parse().ok()?;
        let relative = flag(parts.next()?)?;
        let mut shortcuts = [None; Hotkey::ALL.len()];
        for key in Hotkey::ALL {
            let mods = parts.next()?.parse().ok()?;
            let vk = parts.next()?.parse().ok()?;
            if (mods, vk) == (0, 0) {
                continue;
            }
            let chord = Some(Chord { mods, vk });
            if !allowed(mods, vk) || shortcuts.contains(&chord) {
                return None;
            }
            shortcuts[key as usize] = chord;
        }
        (parts.next().is_none()
            && layout < 3
            && (grip || shortcuts[Hotkey::Borrow as usize].is_some()))
        .then_some(Self {
            grip,
            layout,
            relative,
            shortcuts,
        })
    }
    fn legacy(input: &str) -> Option<Self> {
        let mut parts = input.split_ascii_whitespace();
        let mods = parts.next()?.parse().ok()?;
        let vk = parts.next()?.parse().ok()?;
        let grip = flag(parts.next()?)?;
        let layout = parts.next()?.parse().ok()?;
        if parts.next().is_some() || layout >= 3 || !allowed(mods, vk) {
            return None;
        }
        let mut prefs = Self {
            grip,
            layout,
            ..Self::default()
        };
        let chord = Some(Chord { mods, vk });
        if prefs.shortcut(Hotkey::Next) == chord {
            prefs.shortcuts[Hotkey::Next as usize] = None;
        }
        prefs.shortcuts[Hotkey::Borrow as usize] = chord;
        Some(prefs)
    }
    fn directory() -> io::Result<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::other("无本地配置路径"))?;
        Ok(base.join("MoniHop").join("config"))
    }
    fn load(dir: &Path) -> io::Result<Self> {
        let (file, legacy) = match File::open(dir.join(FILE_NAME)) {
            Ok(file) => (file, false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                match File::open(dir.join("borrow-v1.txt")) {
                    Ok(file) => (file, true),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        let mut content = String::new();
        file.take(129).read_to_string(&mut content)?;
        if content.len() <= 128
            && let Some(prefs) = if legacy {
                Self::legacy(&content)
            } else {
                Self::decode(&content)
            }
        {
            return Ok(prefs);
        }
        Err(io::Error::new(io::ErrorKind::InvalidData, "快捷键设置无效"))
    }
    fn save(self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!("shortcuts-v2-{}.tmp", std::process::id()));
        let mut file = File::create_new(&temp)?;
        let result = file.write_all(self.encode().as_bytes());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temp, dir.join(FILE_NAME)));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

struct Binding {
    hwnd: isize,
    id: i32,
}

impl Binding {
    fn register(hwnd: isize, id: i32, prefs: Chord) -> Result<Self, String> {
        // SAFETY: the controller belongs to this thread. No pointers are passed.
        if unsafe { RegisterHotKey(hwnd, id, prefs.mods | NO_REPEAT, prefs.vk) } == 0 {
            return Err(match io::Error::last_os_error().raw_os_error() {
                Some(1409) => "快捷键已被占用，请换一组。".to_owned(),
                _ => "快捷键注册失败，请更换组合。".to_owned(),
            });
        }
        Ok(Self { hwnd, id })
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        // SAFETY: this object owns exactly this registration until controller shutdown.
        if unsafe { UnregisterHotKey(self.hwnd, self.id) } == 0 {
            eprintln!(
                "快捷键释放失败，系统错误 {:?}",
                io::Error::last_os_error().raw_os_error()
            );
        }
    }
}

#[derive(Default)]
pub(crate) struct Keys {
    hwnd: isize,
    prefs: Prefs,
    bindings: [Option<Binding>; Hotkey::ALL.len()],
    #[cfg(test)]
    simulated: bool,
}

impl Keys {
    pub(crate) fn start(&mut self, hwnd: isize) -> Result<(), String> {
        *self = Self::default();
        if hwnd == 0 {
            return Err("快捷键主窗口尚未就绪。".into());
        }
        self.hwnd = hwnd;
        let loaded = Prefs::directory().and_then(|dir| Prefs::load(&dir));
        self.prefs = loaded.as_ref().copied().unwrap_or_default();
        let mut failed = vec![];
        for key in Hotkey::ALL {
            let Some(chord) = self.prefs.shortcut(key) else {
                continue;
            };
            match Binding::register(hwnd, key.id(), chord) {
                Ok(binding) => self.bindings[key as usize] = Some(binding),
                Err(_) => failed.push(key.name()),
            }
        }
        if !failed.is_empty() {
            return Err(format!(
                "{}快捷键不可用，请在设置中改键。",
                failed.join("、")
            ));
        }
        loaded
            .map(|_| ())
            .map_err(|_| "无法读取快捷键设置，已用默认值。".into())
    }
    pub(crate) fn shutdown(&mut self) {
        self.bindings = Default::default();
        self.hwnd = 0;
        #[cfg(test)]
        {
            self.simulated = false;
        }
    }
    pub(crate) fn matches(&self, w: usize, l: isize) -> Option<Hotkey> {
        let chord = Chord {
            mods: (l as u32 & 0xffff) & !NO_REPEAT,
            vk: (l as usize >> 16) as u32,
        };
        Hotkey::ALL.into_iter().find(|&key| {
            self.bindings[key as usize]
                .as_ref()
                .is_some_and(|b| b.id as usize == w)
                && self.prefs.shortcut(key) == Some(chord)
        })
    }
    pub(crate) fn label(&self, key: Hotkey) -> String {
        self.prefs
            .shortcut(key)
            .map_or_else(|| "未设置".into(), Chord::label)
    }
    pub(crate) fn registered(&self, key: Hotkey) -> bool {
        self.bindings[key as usize].is_some()
    }
    pub(crate) fn configured(&self, key: Hotkey) -> bool {
        self.prefs.shortcut(key).is_some()
    }
    fn borrow_available(&self) -> bool {
        #[cfg(test)]
        if self.simulated {
            return self.configured(Hotkey::Borrow);
        }
        self.registered(Hotkey::Borrow)
    }
    pub(crate) fn grip(&self) -> bool {
        // A conflict on login must not strand a shortcut-only user.
        self.prefs.grip || !self.borrow_available()
    }
    pub(crate) fn layout(&self) -> u8 {
        self.prefs.layout
    }
    pub(crate) fn relative(&self) -> bool {
        self.prefs.relative
    }
    fn update(&mut self, next: Prefs) -> Result<(), String> {
        if next == self.prefs {
            return Ok(());
        }
        if self.hwnd != 0 {
            Prefs::directory()
                .and_then(|dir| next.save(&dir))
                .map_err(|_| "保存失败，保留原设置。".to_owned())?;
        }
        self.prefs = next;
        Ok(())
    }
    pub(crate) fn set_grip(&mut self, on: bool) -> Result<(), String> {
        if !on && !self.borrow_available() {
            return Err("请先设置借窗口快捷键。".into());
        }
        self.update(Prefs {
            grip: on,
            ..self.prefs
        })
    }
    pub(crate) fn set_relative(&mut self, on: bool) -> Result<(), String> {
        self.update(Prefs {
            relative: on,
            ..self.prefs
        })
    }
    pub(crate) fn set_layout(&mut self, n: u8) -> Result<(), String> {
        if n > 2 {
            return Err("借窗布局无效。".into());
        }
        self.update(Prefs {
            layout: n,
            ..self.prefs
        })
    }
    fn replace(&mut self, key: Hotkey, value: Option<Chord>) -> Result<(), String> {
        let idx = key as usize;
        if let Some(chord) = value {
            if !allowed(chord.mods, chord.vk) {
                return Err("组合不可用，请改用 Alt 加字母等。".into());
            }
            if let Some(conflict) = Hotkey::ALL
                .into_iter()
                .find(|&k| k != key && self.prefs.shortcut(k) == value)
            {
                return Err(format!("已用于「{}」，请换一组。", conflict.name()));
            }
        }
        let mut next = self.prefs;
        next.shortcuts[idx] = value;
        if key == Hotkey::Borrow && value.is_none() {
            next.grip = true
        }
        if next == self.prefs && (value.is_none() || self.registered(key)) {
            return Ok(());
        }
        // Stage a replacement under the action's other ID. Dropping it rolls
        // back registration if saving fails, keeping the active binding alive.
        let replacement = if self.hwnd != 0
            && let Some(chord) = value
        {
            let id = key.id()
                + i32::from(
                    self.bindings[idx]
                        .as_ref()
                        .is_some_and(|b| b.id == key.id()),
                );
            Some(Binding::register(self.hwnd, id, chord)?)
        } else {
            None
        };
        self.update(next)?;
        self.bindings[idx] = replacement;
        Ok(())
    }
    pub(crate) fn clear(&mut self, key: Hotkey) -> Result<(), String> {
        self.replace(key, None)
    }
    pub(crate) fn reset(&mut self, key: Hotkey) -> Result<(), String> {
        self.replace(key, Prefs::default().shortcut(key))
    }
    /// Called only for WM_KEYDOWN / WM_SYSKEYDOWN while the shortcut editor is open.
    pub(crate) fn rebind(&mut self, key: Hotkey, w: usize) -> Result<bool, String> {
        if matches!(w,0x10..=0x12|0xa0..=0xa5) {
            return Ok(false);
        }
        // SAFETY: only inspect modifier states from this UI thread's current message.
        let held = |code| unsafe { GetKeyState(code) < 0 };
        if held(0x5b) || held(0x5c) {
            return Err("请不要使用 Windows 键。".into());
        }
        let mods = (ALT * u32::from(held(0x12)))
            | (CTRL * u32::from(held(0x11)))
            | (SHIFT * u32::from(held(0x10)));
        let vk = u32::try_from(w).unwrap_or(0);
        self.replace(key, Some(Chord { mods, vk }))?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
