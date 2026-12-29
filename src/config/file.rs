//! Local-only panel choices. No executable or document identifiers.
use crate::ui::overlay::anchor::Dock;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub(crate) tray_full: bool,
    pub(crate) theme: u8,
    pub(crate) brief: bool,
    pub(crate) controls: bool,
    pub(crate) layout: u8,
    pub(crate) follow: bool,
    pub(crate) drag: bool,
    pub(crate) mode: u8,
    pub(crate) pins: Vec<(String, Dock)>,
    pub(crate) grips: BTreeMap<String, u16>,
}
impl Default for Saved {
    fn default() -> Self {
        Self {
            tray_full: false,
            theme: 0,
            brief: true,
            controls: true,
            layout: 0,
            follow: false,
            drag: true,
            mode: 0,
            pins: Vec::new(),
            grips: BTreeMap::new(),
        }
    }
}
impl Saved {
    fn decode(value: &str, legacy: bool) -> Option<Self> {
        let mut lines = value.lines();
        let mut fields = lines.next()?.split_whitespace();
        let mut n = |max: u8| fields.next()?.parse::<u8>().ok().filter(|x| *x <= max);
        let mut s = Self {
            tray_full: n(1)? != 0,
            theme: n(2)?,
            brief: n(1)? != 0,
            controls: n(1)? != 0,
            layout: n(4)?,
            follow: n(1)? != 0,
            drag: n(1)? != 0,
            mode: n(2)?,
            pins: vec![],
            grips: BTreeMap::new(),
        };
        if fields.next().is_some() {
            return None;
        }
        for line in lines {
            let (code, rest) = line.split_once(' ')?;
            if !legacy && code == "grip" {
                let (at, id) = rest.split_once(' ')?;
                let at = at.parse::<u16>().ok().filter(|n| *n <= 10000)?;
                if id.trim().is_empty()
                    || id.chars().any(char::is_control)
                    || s.grips.len() >= 32
                    || s.grips.insert(id.to_owned(), at).is_some()
                {
                    return None;
                }
                continue;
            }
            let code = code.parse::<u8>().ok().filter(|n| *n <= 3)?;
            // The device identity is opaque and may contain spaces. The file
            // version, never the device ID, decides which format to parse.
            let (dock, id) = if legacy {
                (Dock::legacy(code), rest)
            } else {
                let (at, id) = rest.split_once(' ')?;
                let at = at.parse::<u16>().ok().filter(|n| *n <= 10000)?;
                (Dock { edge: code, at }, id)
            };
            if id.trim().is_empty()
                || id.chars().any(char::is_control)
                || s.pins.len() >= 32
                || s.pins.iter().any(|(old, _)| old == id)
            {
                return None;
            }
            s.pins.push((id.to_owned(), dock));
        }
        Some(s)
    }
    pub fn load(dir: &Path) -> io::Result<Self> {
        let (file, legacy) = match fs::File::open(dir.join("panels-v2.txt")) {
            Ok(f) => (f, false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                match fs::File::open(dir.join("panels-v1.txt")) {
                    Ok(f) => (f, true),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        let mut buf = String::new();
        file.take(32769).read_to_string(&mut buf)?;
        if buf.len() <= 32768
            && let Some(value) = Self::decode(&buf, legacy)
        {
            return Ok(value);
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "面板配置格式不正确",
        ))
    }
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        let mut value = format!(
            "{} {} {} {} {} {} {} {}\n",
            self.tray_full as u8,
            self.theme,
            self.brief as u8,
            self.controls as u8,
            self.layout,
            self.follow as u8,
            self.drag as u8,
            self.mode
        );
        for (id, dock) in &self.pins {
            value.push_str(&format!("{} {} {id}\n", dock.edge, dock.at))
        }
        for (id, at) in &self.grips {
            value.push_str(&format!("grip {at} {id}\n"))
        }
        if value.len() > 32768 || Self::decode(&value, false).as_ref() != Some(self) {
            return Err(io::Error::other("设置项超出范围"));
        }
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("panels-v2-{}.tmp", std::process::id()));
        let mut f = fs::File::create_new(&tmp)?;
        let result = f.write_all(value.as_bytes());
        drop(f);
        let result = result.and_then(|_| fs::rename(&tmp, dir.join("panels-v2.txt")));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vertical_grip_position_can_coexist_with_a_dock_for_the_same_screen() {
        let s = Saved::decode(
            "1 2 0 1 4 1 1 2\n3 1375 screen A\ngrip 6123 screen A\ngrip 0 screen B\ngrip 10000 screen C",
            false,
        );
        let s = s.unwrap();
        assert_eq!(s.grips["screen A"], 6123);
        assert_eq!(s.grips["screen B"], 0);
        assert_eq!(s.grips["screen C"], 10000);
        assert_eq!(s.pins[0].1, Dock { edge: 3, at: 1375 });
        for bad in [
            "grip 10001 screen",
            "grip 0 a\ngrip 910 a",
            "grip 15 ",
            "grip -2 screen",
        ] {
            assert_eq!(
                Saved::decode(&format!("1 2 0 1 4 1 1 2\n{bad}"), false),
                None
            )
        }
    }
    #[test]
    fn panel_settings_validate_all_ranges_and_duplicate_screen_ids() {
        let mut s = Saved::decode("1 2 0 1 4 1 1 2\n0 3648 monitor #1", false).unwrap();
        assert!(s.tray_full && s.follow && s.drag && s.controls && !s.brief);
        assert_eq!(s.layout, 4);
        assert_eq!(
            s.pins.pop(),
            Some(("monitor #1".into(), Dock { edge: 0, at: 3648 }))
        );
        for bad in [
            "1 3 0 1 4 1 1 2",
            "1 0 0 1 5 1 1 2",
            "1 0 0 1 4 1 1 3",
            "1 0 0 1 4 1 1 2\n0 80 device\n2 410 device",
            "1 0 0 1 4 1 1 2\n4 1000 device",
            "1 0 0 1 4 1 1 2\n1 10001 device",
            "1 0 0 1 4 1 1 2\n3 -1 device",
            "1 0 0 1 4 1 1 2\n0 0 ",
            "1 0 0 1 4 1 1 2\n0 old-only",
        ] {
            assert_eq!(Saved::decode(bad, false), None)
        }
    }
    #[test]
    fn v2_is_preferred_and_preserves_the_original_file() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "mh-new-docks-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir)?;
        let legacy = "1 1 0 0 1 1 1 1\n0 a\n1 b\n2 c\n3 d\n";
        let path = dir.join("panels-v1.txt");
        let current = dir.join("panels-v2.txt");
        fs::write(&path, legacy)?;
        let mut s = Saved::load(&dir)?;
        assert_eq!(s.pins.len(), 4);
        for (i, (_, dock)) in s.pins.iter().enumerate() {
            assert_eq!(*dock, Dock::legacy(i as u8));
        }
        s.pins[2].1 = Dock { edge: 3, at: 1736 };
        s.grips.insert("a".into(), 3176);
        assert!(s.tray_full && s.follow && !s.controls && s.mode == 1);
        assert!(!current.exists());
        s.theme = 2;
        s.write(&dir)?;
        let has_v2 = current.exists();
        let original = fs::read_to_string(&path)?;
        let restored = Saved::load(&dir)?;
        if has_v2 {
            fs::remove_file(current)?;
        }
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        assert!(has_v2, "v2 must be written to its own file");
        assert_eq!(legacy, original);
        assert_eq!(s, restored);
        Ok(())
    }
    #[test]
    fn settings_overwrite_one_local_file_in_isolation() -> io::Result<()> {
        let store = std::env::temp_dir().join(format!(
            "mh-prefs-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&store)?;
        let mut p = Saved::load(&store)?;
        assert!(p.drag && !p.tray_full && p.controls);
        p.pins
            .push((r"\\?\DISPLAY#演示屏".into(), Dock { edge: 1, at: 7003 }));
        p.pins
            .push(("offline screen".into(), Dock { edge: 0, at: 10000 }));
        p.pins
            .push(("inactive monitor".into(), Dock { edge: 2, at: 0 }));
        p.write(&store)?;
        assert_eq!(Saved::load(&store)?, p);
        p.theme = 2;
        p.mode = 1;
        p.write(&store)?;
        assert_eq!(Saved::load(&store)?, p);
        assert!(p.write(&store.join("panels-v2.txt")).is_err());
        fs::remove_file(store.join("panels-v2.txt"))?;
        fs::remove_dir(store)
    }
}
