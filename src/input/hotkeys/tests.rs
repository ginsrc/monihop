use super::*;

impl Keys {
    fn start_simulation(&mut self) {
        *self = Self {
            simulated: true,
            ..Default::default()
        };
    }

    fn simulate(&mut self, key: Hotkey, mods: u32, vk: u32) -> Result<(), String> {
        if !self.simulated || self.hwnd != 0 {
            return Err("此操作需要模拟快捷键会话。".into());
        }
        self.replace(key, Some(Chord { mods, vk }))
    }
}

#[test]
fn arrows_require_ctrl_and_alt_without_intercepting_navigation() {
    for arrow in 0x25..=0x28 {
        assert!(allowed(CTRL | ALT, arrow));
        assert!(allowed(CTRL | ALT | SHIFT, arrow));
        for mods in [0, ALT, SHIFT, CTRL, CTRL | SHIFT, ALT | SHIFT, 8] {
            assert!(!allowed(mods, arrow));
        }
    }
}

#[test]
fn shortcut_never_claims_plain_typing_or_common_edit_commands() {
    assert!(allowed(1, b'J' as u32));
    assert!(allowed(3, b'7' as u32));
    assert!(allowed(6, b'J' as u32));
    for modifiers in [0, 2, 4, 8, 9, 0x4001] {
        assert!(!allowed(modifiers, b'J' as u32));
    }
    for vk in [0x09, 0x20, 0x2e, 0x73, 0x7b, 0x130] {
        assert!(!allowed(1, vk));
    }
    for vk in *b"CVZT" {
        assert!(!allowed(6, vk as u32));
    }
}

#[test]
fn migration_preserves_legacy_key_layout_and_grip() {
    let prefs = Prefs::legacy("1 74 0 2").unwrap();
    assert_eq!(prefs.shortcuts, Prefs::default().shortcuts);
    assert!(!prefs.grip);
    assert_eq!(prefs.layout, 2);
    // If Ctrl+Alt+M already belongs to borrow, never steal it for the new action.
    let migrated = Prefs::legacy("3 77 0 1").unwrap();
    assert_eq!(migrated.shortcut(Hotkey::Next), None);
    assert_eq!(
        migrated.shortcut(Hotkey::Borrow),
        Some(Chord { mods: 3, vk: 77 })
    );
    for invalid in [
        "",
        "1 74",
        "1 74 1 3",
        "1 74 2 0",
        "8 65 1 0",
        "2 67 0 2",
        "1 0 1 0",
        "1 74 1 0 3",
    ] {
        assert!(Prefs::legacy(invalid).is_none());
    }
}

#[test]
fn preferences_validate_all_fields_before_application() {
    let mut keys = Keys::default();
    keys.start_simulation();
    keys.set_layout(2).unwrap();
    keys.set_relative(true).unwrap();
    keys.simulate(Hotkey::Primary, 7, 0x25).unwrap();
    keys.clear(Hotkey::Next).unwrap();
    let encoded = keys.prefs.encode();
    assert_eq!(Prefs::decode(&encoded), Some(keys.prefs));
    for invalid in [
        "",
        "1 74 1 1",
        "1 2 0 1 74 1 74 0 0 0 0",
        "0 2 0 0 0 0 0 0 0 0 0",
        "1 0 0 1 74 0 0 9 74 0 0",
        "1 0 0 1 74 0 0 0 0 0 0 0",
        "1 3 0 1 74 0 0 0 0 0 0",
        "1 0 1 1 74 0 0 1 0 0 0",
    ] {
        assert!(Prefs::decode(invalid).is_none());
    }
}

#[test]
fn legacy_store_is_untouched_and_failed_saves_keep_the_last_version() -> io::Result<()> {
    // Place the fixture next to this test binary, never in LOCALAPPDATA.
    let folder = std::env::current_exe()?.with_file_name(format!(
        "shortcut-store-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&folder)?;
    let legacy = folder.join("borrow-v1.txt");
    let current = folder.join(FILE_NAME);
    let pending = folder.join(format!("shortcuts-v2-{}.tmp", std::process::id()));
    fs::write(&legacy, "1 75 0 1")?;
    let mut p = Prefs::load(&folder)?;
    assert_eq!(p.shortcut(Hotkey::Borrow).unwrap().label(), "Alt+K");
    assert!(!p.grip && !current.exists());
    p.relative = true;
    p.save(&folder)?;
    assert_eq!(Prefs::load(&folder)?, p);
    p.layout = 2;
    p.save(&folder)?;
    assert_eq!(Prefs::load(&folder)?, p);
    fs::write(&pending, "blocked")?;
    assert!(Prefs::default().save(&folder).is_err());
    assert_eq!(Prefs::load(&folder)?, p);
    assert_eq!(fs::read_to_string(&legacy)?, "1 75 0 1");
    assert_eq!(fs::read_to_string(&pending)?, "blocked");
    for path in [legacy, current, pending] {
        fs::remove_file(path)?;
    }
    fs::remove_dir(folder)
}

#[test]
fn test_controller_has_only_volatile_preferences() {
    let mut keys = Keys::default();
    keys.start_simulation();
    assert_eq!(
        Hotkey::ALL.map(|k| keys.label(k)),
        ["Alt+J", "Ctrl+Alt+M", "未设置", "未设置"]
    );
    assert!(!keys.registered(Hotkey::Next));
    assert_eq!(keys.matches(FIRST as usize, 0x004a0001), None);
    assert!(keys.grip());
    assert!(!keys.relative());
    assert_eq!(keys.layout(), 0);
    keys.set_grip(false).unwrap();
    keys.set_layout(1).unwrap();
    keys.set_relative(true).unwrap();
    assert!(keys.set_layout(3).is_err());
    assert!(!keys.grip());
    assert!(keys.relative());
    assert_eq!(keys.layout(), 1);
    assert_eq!(keys.rebind(Hotkey::Borrow, 0x12), Ok(false));
    keys.shutdown();
    assert!(keys.simulate(Hotkey::Previous, 3, 0x25).is_err());
    keys.start_simulation();
    assert!(keys.grip());
    assert_eq!(keys.layout(), 0);
    assert!(!keys.relative());
}

#[test]
fn editing_one_action_cannot_override_another() {
    use Hotkey::*;
    let mut keys = Keys::default();
    keys.start_simulation();
    keys.simulate(Previous, 7, 0x25).unwrap();
    assert_eq!(keys.label(Previous), "Ctrl+Alt+Shift+←");
    let before = keys.prefs;
    assert!(keys.simulate(Next, 7, 0x25).is_err());
    assert!(keys.simulate(Previous, 1, 0x25).is_err());
    assert_eq!(keys.prefs, before);
    keys.clear(Next).unwrap();
    keys.simulate(Previous, 3, 77).unwrap();
    assert!(keys.reset(Next).is_err());
    assert!(!keys.configured(Next));
    keys.reset(Previous).unwrap();
    keys.reset(Next).unwrap();
    assert_eq!(keys.prefs, Prefs::default());
    keys.set_grip(false).unwrap();
    keys.clear(Borrow).unwrap();
    assert!(keys.grip());
    assert!(keys.set_grip(false).is_err());
    keys.reset(Borrow).unwrap();
    assert_eq!(keys.prefs, Prefs::default());
}

#[test]
fn conflict_keeps_an_entry_point_without_overwriting_the_users_preference() {
    let mut keys = Keys {
        hwnd: 1,
        prefs: Prefs {
            grip: false,
            ..Prefs::default()
        },
        ..Keys::default()
    };
    assert!(keys.grip());
    assert!(keys.set_grip(false).is_err());
    assert!(!keys.prefs.grip);
    assert!(keys.simulate(Hotkey::Next, ALT, 70).is_err());
}

#[test]
#[ignore = "set MONIHOP_HOTKEY_TEST=1 and run this test explicitly on Windows"]
fn windows_registration() {
    if std::env::var("MONIHOP_HOTKEY_TEST").as_deref() != Ok("1") {
        return;
    }
    // Registered only for this thread, no production windows or preferences.
    let first = Chord {
        mods: ALT | CTRL | SHIFT,
        vk: 0x84,
    };
    let other = Chord { vk: 0x85, ..first };
    let mut keys = Keys::default();
    keys.prefs.shortcuts[Hotkey::Borrow as usize] = Some(first);
    keys.bindings[Hotkey::Borrow as usize] = Some(Binding::register(0, FIRST, first).unwrap());
    let owned = std::thread::spawn(move || Binding::register(0, FIRST + 2, first).is_err())
        .join()
        .unwrap();
    assert!(owned);
    assert_eq!(
        keys.matches(FIRST as usize, 0x00840007),
        Some(Hotkey::Borrow)
    );
    assert_eq!(keys.matches(FIRST as usize, 0x00850007), None);
    keys.bindings[Hotkey::Next as usize] = Some(Binding::register(0, FIRST + 2, other).unwrap());
    keys.prefs.shortcuts[Hotkey::Next as usize] = Some(other);
    assert_eq!(
        keys.matches((FIRST + 2) as usize, 0x00850007),
        Some(Hotkey::Next)
    );
    assert_eq!(keys.matches((FIRST + 2) as usize, 0x00840007), None);
    keys.clear(Hotkey::Borrow).unwrap();
    assert_eq!(keys.matches(FIRST as usize, 0x00840007), None);
    let _released = Binding::register(0, FIRST, first).unwrap();
    keys.shutdown();
    let _closed = Binding::register(0, FIRST + 2, other).unwrap();
}
