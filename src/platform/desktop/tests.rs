use super::*;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetThreadDpiAwarenessContext(ctx: isize) -> isize;
}
pub(crate) struct Dpi(isize);
impl Drop for Dpi {
    fn drop(&mut self) {
        unsafe {
            SetThreadDpiAwarenessContext(self.0);
        }
    }
}
pub(crate) fn test_dpi() -> Dpi {
    // Match the per-monitor V2 coordinates used by the real application.
    let dpi = Dpi(unsafe { SetThreadDpiAwarenessContext(-4) });
    assert_ne!(dpi.0, 0);
    dpi
}

#[test]
fn dpi_return_correction_only_matches_secondary_scaling_at_the_original_anchor() {
    let source = [120, 115, 1290, 950];
    assert!(dpi_resized(source, [120, 115, 1583, 1159], 96, 120));
    assert!(!dpi_resized(source, [120, 115, 1583, 1159], 120, 120));
    assert!(!dpi_resized(source, [120, 115, 1410, 997], 96, 120));
    assert!(!dpi_resized(source, [200, 115, 1663, 1159], 96, 120));
    assert!(dpi_resized(source, [120, 115, 1056, 783], 120, 96));
}

#[test]
fn maximized_window_must_fill_the_entire_chosen_screen() {
    let screen = [-2560, -182, 0, 1258];
    let work = [-2560, -182, 0, 1210];
    assert!(!fills_target(screen, work));
    assert!(fills_target(screen, screen));
    assert!(!fills_target(screen, [-2561, -182, 1, 1259]));
    assert!(!fills_target(screen, [-2560, -182, -33, 1210]));
    assert!(!fills_target(screen, [0, 0, 1920, 1140]));
    assert!(!fills_target([-2550, 0, -2050, 280], work));
}

#[test]
fn shell_exception_is_limited_to_folder_windows() {
    assert!(source_class_allowed("Explorer", "CabinetWClass"));
    for class in [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "",
        "Other",
    ] {
        assert!(!source_class_allowed("explorer", class));
    }
    assert!(!source_class_allowed("winlogon", "CabinetWClass"));
    assert!(source_class_allowed("msedge", "Chrome_WidgetWin_1"));
}
#[test]
fn browser_labels_are_independent_of_window_titles() {
    assert_eq!(browser_name("MSEdge"), Some("Microsoft Edge 浏览器"));
    assert_eq!(browser_name("chrome"), Some("Google Chrome 浏览器"));
    assert!(browser_name("msedgewebview2").is_none());
    assert!(browser_name("explorer").is_none());
}
#[test]
fn casting_eligibility_keeps_the_shell_and_auxiliary_windows_private() {
    const APP: u32 = 0x40000;
    assert!(castable_frame("msedge", "Chrome_WidgetWin_1", 0, false));
    assert!(castable_frame("editor", "Frame", APP, true));
    assert!(castable_frame(
        "ApplicationFrameHost",
        "ApplicationFrameWindow",
        0,
        false
    ));
    assert!(castable_frame(
        "photos",
        "Windows.UI.Core.CoreWindow",
        0,
        false
    ));
    assert!(!castable_frame("editor", "Popup", 0, true));
    for ex in [0x80, 0x0800_0000, 0x20] {
        assert!(!castable_frame("editor", "Frame", APP | ex, false));
    }
    assert!(!castable_frame("explorer", "WorkerW", APP, false));
    assert!(!castable_frame("CredentialUIBroker", "Dialog", 0, false));
    assert!(!castable_frame("editor", "#32768", 0, false));
    assert!(inspect_presentable(0).is_none());
}

#[test]
#[ignore = "Uses synthetic current-process windows for the presentation picker and temporary restore"]
fn minimized_cast_round_trip_without_activation() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            label: *const u16,
            style: u32,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            parent: isize,
            menu: isize,
            inst: isize,
            param: *const c_void,
        ) -> isize;
        fn GetForegroundWindow() -> isize;
        fn ShowWindow(h: isize, cmd: i32) -> i32;
        fn DestroyWindow(h: isize) -> i32;
    }
    struct Own(isize);
    impl Drop for Own {
        fn drop(&mut self) {
            // SAFETY: each handle is created by this thread in the current test.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
    let _dpi = test_dpi();
    let screen = screens().into_iter().find(|s| s.primary).unwrap();
    let class: Vec<_> = "STATIC\0".encode_utf16().collect();
    let create = |ex, style, parent| {
        // SAFETY: the UTF-16 class lives through the call and all handles belong to this test.
        let h = unsafe {
            CreateWindowExW(
                ex,
                class.as_ptr(),
                class.as_ptr(),
                style,
                screen.work[0] + 85,
                screen.work[1] + 95,
                490,
                350,
                parent,
                0,
                0,
                null_mut(),
            )
        };
        assert_ne!(h, 0);
        // SAFETY: SWP_SHOWWINDOW behind existing windows, no activation.
        assert_ne!(
            unsafe { SetWindowPos(h, 1, 0, 0, 0, 0, 0x40 | 0x10 | 3) },
            0
        );
        Own(h)
    };
    // SAFETY: read only. The temporary restore must not activate another app.
    let foreground = unsafe { GetForegroundWindow() };
    for maximized in [false, true] {
        let own = create(0, 0x00cf_0000 | if maximized { 0x0100_0000 } else { 0 }, 0);
        let initial = (0..45)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                inspect(own.0)
            })
            .expect("fixture not visible");
        assert_eq!(initial.maximized, maximized);
        let before = placement(own.0).unwrap();
        // SAFETY: SW_SHOWMINNOACTIVE only on the private fixture.
        unsafe {
            ShowWindow(own.0, 7);
        }
        assert!(!valid(&initial));
        assert!(inspect(own.0).is_none());
        let picked = inspect_presentable(own.0).expect("minimized source missing from cast picker");
        assert!(minimized(&picked));
        assert!(overlap(picked.rect, screen.work) > 0);
        let mut stale = picked.clone();
        stale.key.created[0] ^= 1;
        assert!(!same_window(&stale, &picked));
        assert!(!minimized(&stale));
        assert!(restore_for_cast(&stale).is_err());
        assert!(minimized(&picked));
        let restored = restore_for_cast(&picked).unwrap();
        assert!(!minimized(&restored));
        assert!(same_window(&restored, &picked));
        assert!(valid(&restored));
        assert_eq!(restored.maximized, maximized);
        assert!(near(restored.rect, initial.rect, 2));
        assert!(minimize_after_cast(&stale).is_err());
        assert!(!minimized(&restored));
        minimize_after_cast(&restored).unwrap();
        minimize_after_cast(&restored).unwrap();
        assert!(minimized(&picked));
        let pump = || {
            let mut msg = crate::platform::win::Msg::default();
            // SAFETY: consume only messages belonging to this private test thread.
            unsafe {
                while crate::platform::win::PeekMessageW(&mut msg, 0, 0, 0, 1) != 0 {
                    crate::platform::win::DispatchMessageW(&msg);
                }
            }
        };
        // Exercise the cross-thread Win32 path without touching a real user's app.
        // The creating thread must pump its own queue to process ShowWindowAsync.
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let _worker_dpi = test_dpi();
                let open = restore_for_cast(&picked).unwrap();
                assert_eq!(open.maximized, maximized);
                assert!(near(open.rect, initial.rect, 2));
                minimize_after_cast(&open).unwrap();
            });
            while !worker.is_finished() {
                pump();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            worker.join().unwrap();
        });
        // Leave the request pending for longer than the UI timeout. Once our
        // app pumps again, no delayed restore should appear after a failed cast.
        let timeout = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _worker_dpi = test_dpi();
                    restore_for_cast(&picked)
                })
                .join()
                .unwrap()
        });
        assert!(timeout.is_err());
        pump();
        assert!(
            minimized(&picked),
            "late restore left an unapproved window open"
        );
        // Now hold the fixture's queue across a drop-minimize timeout.
        // A later pump must not hide an app after a failed drop.
        let visible = restore_for_cast(&picked).unwrap();
        let timeout = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _worker_dpi = test_dpi();
                    change_state(&visible, WindowChange::DropMinimize)
                })
                .join()
                .unwrap()
        });
        assert!(timeout.is_err());
        pump();
        assert!(valid(&visible), "late minimize hid the restored window");
        minimize_after_cast(&visible).unwrap();
        let after = placement(own.0).unwrap();
        assert_eq!(after.flags & 2 != 0, maximized);
        assert!(near(before.normal, after.normal, 2));
        drop(own);
        assert!(restore_for_cast(&picked).is_err());
        assert!(minimize_after_cast(&restored).is_err());
        assert!(!minimized(&picked));
    }
    let owner = create(0, 0x00cf_0000, 0);
    let popup = create(0, 0x80cf_0000, owner.0);
    let app = create(0x4_0000, 0x80cf_0000, owner.0);
    assert!(inspect_presentable(popup.0).is_none());
    assert!((0..40).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        inspect_presentable(app.0).is_some()
    }));
    assert!(inspect(app.0).is_none());
    // SAFETY: read only.
    assert_eq!(unsafe { GetForegroundWindow() }, foreground);
}

#[test]
fn missing_handle_rejected() {
    assert!(inspect(0).is_none());
}

#[test]
#[ignore = "Requires an interactive Windows user session"]
fn live_desktop_discovery() {
    let _dpi = test_dpi();
    let displays = screens();
    let wins = windows();
    println!(
        "{} ordinary windows, {} screen(s)",
        wins.len(),
        displays.len()
    );
    assert!(!displays.is_empty());
    for screen in &displays {
        println!(
            "{:?} {:?} {}dpi primary={} path-available={}",
            screen.area,
            screen.work,
            screen.dpi(),
            screen.primary,
            !screen.id.is_empty()
        );
        assert!(unique(&screen.id, &displays).is_some());
    }
    assert!(wins.iter().all(|w| w.key.pid != std::process::id()));
    for (index, w) in wins
        .iter()
        .filter(|w| !w.app.eq_ignore_ascii_case("monihop-rust"))
        .enumerate()
    {
        if matches!(
            w.app.to_ascii_lowercase().as_str(),
            "chrome" | "msedge" | "firefox"
        ) {
            eprintln!(
                "Detected {} at #{} full_screen={}",
                w.app,
                index + 1,
                projectable(w)
            );
        }
    }
}

#[test]
#[ignore = "Read-only preflight for an open, ordinary File Explorer folder"]
fn explorer_folder_preflight() {
    let _dpi = test_dpi();
    // Inspect eligibility only. Never read titles, capture, move or activate a user's window.
    let folder = windows().into_iter().find(|w| {
        w.app.eq_ignore_ascii_case("explorer")
            && class_name(w.hwnd).as_deref() == Some("CabinetWClass")
            && unsafe {
                IsWindowEnabled(w.hwnd) != 0
                    && IsHungAppWindow(w.hwnd) == 0
                    && project_style(
                        GetWindowLongW(w.hwnd, -16) as u32,
                        GetWindowLongW(w.hwnd, -20) as u32,
                    )
            }
            && identify(w.hwnd).is_some_and(|(_, p)| ordinary_token(&p))
            && visible_frame(w).is_some()
    });
    let Some(folder) = folder else {
        eprintln!("SKIP no ordinary folder open");
        return;
    };
    assert_eq!(source_name(&folder), "文件资源管理器");
    check_projectable(&folder).expect("ordinary File Explorer folder rejected");
    assert_eq!(fresh(&folder).unwrap().rect, folder.rect);
    eprintln!("PASS ordinary File Explorer preflight without capture or relocation");
}

#[test]
#[ignore = "Creates and moves one synthetic window on a real two-display desktop"]
fn synthetic_round_trip() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(ctx: isize) -> isize;
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            label: *const u16,
            style: u32,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            parent: isize,
            menu: isize,
            inst: isize,
            param: *const c_void,
        ) -> isize;
        fn ShowWindow(h: isize, cmd: i32) -> i32;
        fn DestroyWindow(h: isize) -> i32;
    }
    struct Fixture {
        handle: isize,
        context: isize,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            // SAFETY: destroy only the synthetic window created on this thread.
            unsafe {
                if self.handle != 0 {
                    DestroyWindow(self.handle);
                }
                SetThreadDpiAwarenessContext(self.context);
            }
        }
    }
    // SAFETY: documented DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 constant.
    let mut own = Fixture {
        handle: 0,
        context: unsafe { SetThreadDpiAwarenessContext(-4) },
    };
    assert_ne!(own.context, 0);
    let s = screens();
    assert!(s.len() >= 2);
    eprintln!(
        "source {:?} {} dpi, target {:?} {} dpi",
        s[0].area,
        s[0].dpi(),
        s[1].area,
        s[1].dpi()
    );
    let class: Vec<_> = "STATIC\0".encode_utf16().collect();
    let title: Vec<_> = "MoniHop test\0".encode_utf16().collect();
    // SAFETY: the system static class and both UTF-16 strings live until the call returns.
    own.handle = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0x00cf0000,
            s[0].work[0] + 70,
            s[0].work[1] + 70,
            500,
            320,
            0,
            0,
            0,
            null_mut(),
        )
    };
    assert_ne!(own.handle, 0);
    // SAFETY: SW_SHOWNOACTIVATE on the window we own.
    unsafe {
        ShowWindow(own.handle, 4);
    }
    // Showing a new HWND can precede DWM/virtual desktop registration.
    // Wait only for this fixture, without relaxing production eligibility.
    let w = (0..40)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            inspect(own.handle)
        })
        .expect("the newly shown synthetic window must be on this desktop");
    assert!(valid(&w));
    assert_eq!(drag_support(&w), [true; 3]);
    let mut stale = w.clone();
    stale.key.created[0] ^= 1;
    assert_eq!(drag_support(&stale), [false; 3]);
    assert!(drag_send(&w, &s[1], 4, &stale).is_err());
    assert!(drag_send(&w, &s[1], 5, &w).is_err());
    assert!(drag_send(&w, &s[0], 0, &w).is_err());
    assert_eq!(fresh(&w).unwrap().rect, w.rect);

    let mut stale_work = s[1].clone();
    stale_work.work[3] -= 48;
    let mut other_device = s[1].clone();
    other_device.id.push_str("-replacement");
    assert!(drag_send(&w, &other_device, 2, &w).is_err());
    let mut changed_mode = s[1].clone();
    changed_mode.area[2] -= 100;
    assert!(drag_send(&w, &changed_mode, 2, &w).is_err());
    assert_eq!(fresh(&w).unwrap().rect, w.rect);

    // Simulate the native titlebar drag between the saved entry snapshot
    // and the single drop. Undo must return to the start, not the release.
    let mut moved = w.rect;
    for edge in &mut moved {
        *edge += 55;
    }
    for layout in [0, 1, 2, 3, 4] {
        let at_release = apply(&fresh(&w).unwrap(), &s[0], moved, false).unwrap();
        let undo = drag_send(&at_release, &stale_work, layout, &w).unwrap();
        assert!(!changed(&undo), "layout {layout}");
        let landed = same_presentable(&w).unwrap();
        assert_eq!(monitor(&landed, &s), Some(1));
        assert_eq!(minimized(&landed), layout == 4);
        assert_eq!(landed.maximized, layout == 1);
        if layout == 2 || layout == 3 {
            let expected = s[1].drag_half(layout == 3);
            assert!(near(visible_frame(&landed).unwrap(), expected, 3));
        }
        restore(&undo).unwrap();
        assert!(near(fresh(&w).unwrap().rect, w.rect, 3));
    }
    if s[1].area[2] == s[0].area[0] {
        let seam = s[0].area[0];
        let top = s[0].work[1].max(s[1].work[1]) + 70;
        if top + 320 < s[0].work[3].min(s[1].work[3]) {
            let crossing = [seam - 360, top, seam + 140, top + 320];
            let released = apply(&w, &s[1], crossing, false).unwrap();
            let undo = drag_send(&released, &stale_work, 3, &w).unwrap();
            let tiled = fresh(&w).unwrap();
            assert!(near(
                visible_frame(&tiled).unwrap(),
                s[1].drag_half(true),
                3
            ));
            let mut elsewhere = tiled.clone();
            elsewhere.rect = s[1].work;
            assert!(!drag_position(&elsewhere, &s[0], &s[1], &s));
            let third = panel("third", [seam + 500, top, seam + 900, top + 320]);
            assert!(!drag_position(&released, &s[0], &third, &s));
            restore(&undo).unwrap();
            assert!(near(fresh(&w).unwrap().rect, w.rect, 3));
        }
    }
    let undo = drag_send(&fresh(&w).unwrap(), &s[1], 4, &w).unwrap();
    let reopened = restore_for_cast(&w).unwrap();
    assert_eq!(monitor(&reopened, &s), Some(1));
    assert!(changed(&undo));
    restore(&undo).unwrap();
    assert!(near(fresh(&w).unwrap().rect, w.rect, 3));

    // A maximized window is normally restored by the system as soon
    // as its title bar starts moving. Preserve both maximize and the
    // previous restore rectangle across that intermediate state.
    for layout in [0, 2, 4] {
        let mut start = apply(&fresh(&w).unwrap(), &s[0], w.rect, true).unwrap();
        start.drag_restore = drag_restore_rect(start.hwnd);
        assert!(start.drag_restore.is_some());
        let released = apply(&start, &s[0], moved, false).unwrap();
        start.maximized = false; // inspection may complete after unzoom
        assert!(start.drag_maximized());
        let undo = drag_send(&released, &s[1], layout, &start).unwrap();
        let landed = same_presentable(&w).unwrap();
        assert_eq!(landed.maximized, layout != 2);
        assert_eq!(minimized(&landed), layout == 4);
        assert!(!changed(&undo));
        restore(&undo).unwrap();
        let returned = fresh(&w).unwrap();
        assert!(returned.maximized);
        assert!(near(
            drag_restore_rect(returned.hwnd).unwrap(),
            start.drag_restore.unwrap(),
            3
        ));
        apply(&returned, &s[0], w.rect, false).unwrap();
    }

    let u = send(&w, &s[1], 0).unwrap();
    assert!(near(
        fresh(&w).unwrap().rect,
        translate(
            w.rect,
            s[0].work,
            s[1].work,
            s[1].dpi() as f64 / s[0].dpi() as f64,
            true
        ),
        3
    ));
    assert_eq!(monitor(&fresh(&w).unwrap(), &s), Some(1));
    assert!(!changed(&u));
    restore(&u).unwrap();
    assert!(near(fresh(&w).unwrap().rect, w.rect, 3));
    let u = send(&w, &s[1], 2).unwrap();
    assert!(near(fresh(&w).unwrap().rect, s[1].half(false), 3));
    restore(&u).unwrap();
    assert!(near(fresh(&w).unwrap().rect, w.rect, 3));
    let zoomed = send(&w, &s[1], 1).unwrap();
    let max = fresh(&w).unwrap();
    assert!(max.maximized);
    let return_zoom = send(&max, &s[0], 0).unwrap();
    assert!(fresh(&w).unwrap().maximized);
    assert_eq!(monitor(&fresh(&w).unwrap(), &s), Some(0));
    let actual = fresh(&w).unwrap();
    eprintln!(
        "maximized {:?}, placement {:?}",
        actual.rect,
        placement(w.hwnd).unwrap().normal
    );
    assert!(near(actual.rect, s[0].work, 25));
    restore(&return_zoom).unwrap();
    assert!(fresh(&w).unwrap().maximized);
    restore(&zoomed).unwrap();
    assert!(near(fresh(&w).unwrap().rect, w.rect, 3));
    drop(own);
    assert!(!valid(&w));
    assert!(restore(&u).is_err());
}

#[test]
fn sync_area_centres_the_physical_frame_without_touching_the_taskbar() {
    let mut main = panel("pc", [0, 0, 1920, 1140]);
    main.primary = true;
    main.area = [0, 0, 1920, 1200];
    assert_eq!(sync_area(&main, (1920, 1080)), Some([0, 30, 1920, 1110]));
    assert_eq!(sync_area(&main, (1920, 1200)), None);
    main.work = [61, 11, 1920, 1200];
    assert_eq!(sync_area(&main, (1600, 900)), Some([190, 155, 1790, 1055]));
    assert_eq!(sync_area(&main, (1920, 1080)), None);
    assert_eq!(sync_area(&main, (0, 900)), None);
    assert_eq!(sync_area(&main, (-1, 900)), None);
    main.primary = false;
    assert_eq!(sync_area(&main, (1600, 900)), None);
}

#[test]
fn projection_bounds_are_physical_and_contained() {
    let screen = [-2160, -220, -200, 940];
    assert!(inside_screen(screen, screen));
    assert!(inside_screen(screen, [-2080, 10, -201, 650]));
    assert!(!inside_screen(screen, [-2161, 10, -500, 600]));
    assert!(!inside_screen(screen, [-2080, 10, -2080, 600]));
    assert!(!inside_screen(screen, [-2080, 10, -500, 941]));
    assert_eq!(
        calibrate(screen, [20, 30, 700, 520], [27, 30, 693, 513]),
        Some([-2167, -220, -193, 947])
    );
}
#[test]
fn projection_allows_resizable_custom_app_frames() {
    // An unowned app with a custom title bar, in normal and maximized states.
    for style in [0x1407_0000, 0x1507_0000] {
        assert!(project_style(style, 0x0024_0100));
        for flag in [8, 0x20, 0x80, 0x0800_0000] {
            assert!(!project_style(style, 0x0024_0100 | flag));
        }
        assert!(!project_style(style, 0));
        for flag in [0x4000_0000, 0x8000_0000, 0x0800_0000] {
            assert!(!project_style(style | flag, 0x0024_0100));
        }
    }
    assert!(!project_style(0x1403_0000, 0x0024_0100));
    assert!(!project_style(0x1404_0000, 0x0024_0100));
}

#[test]
fn projection_requires_normal_resizable_windows() {
    assert!(project_style(0x00cf0000, 0));
    assert!(!project_style(0x00cf0000, 8));
    assert!(!project_style(0x00cf0000, 0x80));
    assert!(!project_style(0x00cb0000, 0));
    assert!(!project_style(0x80000000, 0));
}

#[test]
#[ignore = "Only own synthetic windows on a dual-monitor interactive desktop"]
fn synthetic_projection() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(ctx: isize) -> isize;
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            label: *const u16,
            style: u32,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            parent: isize,
            menu: isize,
            inst: isize,
            param: *const c_void,
        ) -> isize;
        fn GetForegroundWindow() -> isize;
        fn ShowWindow(h: isize, cmd: i32) -> i32;
        fn DestroyWindow(h: isize) -> i32;
    }
    struct Fixture {
        handle: isize,
        context: isize,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            // SAFETY: destroy only the synthetic window created on this thread.
            unsafe {
                if self.handle != 0 {
                    DestroyWindow(self.handle);
                }
                SetThreadDpiAwarenessContext(self.context);
            }
        }
    }
    // SAFETY: read only. These synthetic windows must never take focus.
    let foreground = unsafe { GetForegroundWindow() };
    for (maximized, custom) in [(false, false), (true, false), (false, true), (true, true)] {
        // SAFETY: documented DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 constant.
        let mut own = Fixture {
            handle: 0,
            context: unsafe { SetThreadDpiAwarenessContext(-4) },
        };
        assert_ne!(own.context, 0);
        let s = screens();
        assert!(!s.is_empty());
        let dst = usize::from(s.len() > 1);
        eprintln!(
            "source {:?} {} dpi, target {:?} {} dpi",
            s[0].area,
            s[0].dpi(),
            s[dst].area,
            s[dst].dpi()
        );
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        let title: Vec<_> = "MoniHop test\0".encode_utf16().collect();
        // SAFETY: the system static class and both UTF-16 strings live until the call returns.
        own.handle = unsafe {
            CreateWindowExW(
                if custom { 0x0004_0100 } else { 0 },
                class.as_ptr(),
                title.as_ptr(),
                (if custom { 0x0407_0000 } else { 0x00cf0000 })
                    | if maximized { 0x0100_0000 } else { 0 },
                s[0].work[0] + 70,
                s[0].work[1] + 70,
                500,
                320,
                0,
                0,
                0,
                null_mut(),
            )
        };
        assert_ne!(own.handle, 0);
        // SAFETY: show our test window behind other windows, without activation.
        unsafe {
            if custom {
                // Windows automatically adds WS_CAPTION when creating
                // overlapped windows. Strip it only on our own fixture.
                let style = GetWindowLongW(own.handle, -16) & !0x00c0_0000;
                assert_ne!(
                    crate::platform::win::SetWindowLongPtrW(own.handle, -16, style as isize),
                    0
                );
            }
            assert_ne!(
                SetWindowPos(own.handle, 1, 0, 0, 0, 0, 0x40 | 0x20 | 0x10 | 3),
                0
            );
            if custom {
                let actual = GetWindowLongW(own.handle, -16);
                assert_eq!(actual, if maximized { 0x1507_0000 } else { 0x1407_0000 });
            }
        }
        let w = (0..40)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                inspect(own.handle).filter(projectable)
            })
            .expect("synthetic window ready");
        assert!(valid(&w));
        assert_eq!(w.maximized, maximized);
        let old = placement(w.hwnd).unwrap();
        assert!(projectable(&w));
        let [x, y, _, _] = s[dst].work;
        let target = [x + 110, y + 90, x + 760, y + 500];
        assert!(project(&w, &s[dst], [x - 4000, y - 4000, x + 120, y + 90]).is_err());
        assert_eq!(fresh(&w).unwrap().rect, w.rect);
        if s[0].id.is_empty() || s[dst].id.is_empty() {
            assert!(project(&w, &s[dst], target).is_err());
            assert_eq!(fresh(&w).unwrap().rect, w.rect);
            eprintln!("No active monitor path; confirmed fail-closed only.");
            continue;
        }
        // Smart matching is local. Both the applied record and a recovery
        // snapshot taken before moving the source must restore it exactly.
        let primary = &s[0];
        let (available_w, available_h) = dimensions(primary.work);
        let size = (available_w.min(1920), available_h.min(1080));
        let area = sync_area(primary, size).unwrap();
        let snapshot = sync_snapshot(&w, primary, size).unwrap();
        assert_eq!(fresh(&w).unwrap().rect, w.rect);
        let fitted = fit_for_sync(&w, primary, size).unwrap();
        let live = fresh(&w).unwrap();
        assert_eq!(visible_frame(&live), Some(area));
        assert!(!live.maximized);
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        unproject(if custom { &snapshot } else { &fitted }).unwrap();
        let back = fresh(&w).unwrap();
        assert_eq!(back.rect, w.rect);
        assert_eq!(back.maximized, maximized);
        assert_eq!(placement(w.hwnd).unwrap().normal, old.normal);
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        assert!(fit_for_sync(&w, primary, (available_w + 1, available_h)).is_err());
        if !custom {
            // A 1px target is admissible geometrically. System minimum
            // tracking size prevents the actual window from matching.
            assert!(fit_for_sync(&w, primary, (1, 1)).is_err());
            let back = fresh(&w).unwrap();
            assert_eq!(back.rect, w.rect);
            assert_eq!(back.maximized, maximized);
            assert_eq!(placement(w.hwnd).unwrap().normal, old.normal);
            assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        }
        // Exercise the real, full target, including the area behind the
        // taskbar. A subrectangle would miss the maximized-window bug.
        let full = project(&w, &s[dst], s[dst].area).unwrap();
        let live = fresh(&w).unwrap();
        assert_eq!(visible_frame(&live), Some(s[dst].area));
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        unproject(&full).unwrap();
        let back = fresh(&w).unwrap();
        assert_eq!(back.maximized, maximized);
        assert_eq!(back.rect, w.rect);
        assert_eq!(placement(w.hwnd).unwrap().normal, old.normal);
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        if custom {
            continue;
        }
        // An ordinary resizable frame is subject to a minimum tracking size.
        // This 1px request forces the rollback after SetWindowPos succeeds.
        let tiny = [x + 110, y + 90, x + 111, y + 91];
        assert!(project(&w, &s[dst], tiny).is_err());
        assert_eq!(fresh(&w).unwrap().rect, w.rect);
        assert!(near(placement(w.hwnd).unwrap().normal, old.normal, 2));
        let expected = if maximized {
            s[0].work
        } else {
            visible_frame(&w).unwrap()
        };
        // A second small, inactive fixture must stay behind the new source.
        let mut other = Fixture {
            handle: 0,
            // SAFETY: both test windows are owned by this thread.
            context: unsafe { SetThreadDpiAwarenessContext(-4) },
        };
        // SAFETY: only the private STATIC window is created or repositioned.
        unsafe {
            other.handle = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0x00cf0000,
                x + 120,
                y + 110,
                180,
                130,
                0,
                0,
                0,
                null_mut(),
            );
            assert_ne!(other.handle, 0);
            assert_ne!(
                SetWindowPos(other.handle, 0, 0, 0, 0, 0, 0x40 | 0x10 | 3),
                0
            );
        }
        let mut prior_work = s[dst].clone();
        prior_work.work[3] -= 1; // a taskbar change does not move the display
        let u = project(&w, &prior_work, target).unwrap();
        let there = fresh(&w).unwrap();
        assert_eq!(monitor(&there, &s), Some(dst));
        // SAFETY: walk only handle values, querying no window contents.
        let below = std::iter::successors(Some(there.hwnd), |h| {
            let next = unsafe { GetWindow(*h, 2) };
            (next != 0).then_some(next)
        });
        assert!(below.take(2048).any(|h| h == other.handle));
        assert!(projectable(&there)); // also excludes WS_EX_TOPMOST
        assert_eq!(origin_rect(&u).unwrap(), expected);
        assert!(is_original_owner(&u));
        drop(other);
        assert!(near(visible_frame(&there).unwrap(), target, 2));
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        assert!(!changed(&u));
        restore(&u).unwrap();
        let returned = fresh(&w).unwrap();
        assert!(near(returned.rect, w.rect, 2));
        assert_eq!(returned.maximized, maximized);
        assert!(near(placement(w.hwnd).unwrap().normal, old.normal, 2));
        // No intervening sleep. Each return must leave the source ready
        // to be presented again even across monitors of different DPI.
        for _ in 0..3 {
            let u = project(&w, &s[dst], target).unwrap();
            assert!(near(origin_rect(&u).unwrap(), expected, 2));
            unproject(&u).unwrap();
            assert!(projectable(&w));
            assert!(near(fresh(&w).unwrap().rect, w.rect, 2));
        }
        let u = project(&w, &s[dst], target).unwrap();
        // SAFETY: only minimize this test's private window, without activation.
        unsafe {
            ShowWindow(w.hwnd, 7);
        }
        assert!(same_instance(&w));
        assert!(is_original_owner(&u));
        assert!(!valid(&w));
        assert!(!projectable(&w));
        unproject(&u).unwrap();
        let minimized = placement(w.hwnd).unwrap();
        assert_eq!(minimized.show, 2);
        assert_eq!(minimized.flags & 2 != 0, maximized);
        assert!(near(minimized.normal, old.normal, 2));
        drop(own);
        assert!(!same_instance(&w));
        assert!(!is_original_owner(&u));
        assert!(origin_rect(&u).is_err());
        assert!(unproject(&u).is_err());
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
    }
}

fn panel(id: &str, work: Rect) -> Screen {
    Screen {
        id: id.into(),
        area: work,
        work,
        primary: false,
    }
}

#[test]
fn workspace_round_trip_with_top_and_left_taskbars() {
    let mut target = panel("left", [-2460, -140, 0, 1240]);
    target.area = [-2560, -182, 0, 1258];
    let rect = [-2400, -80, -1560, 1000];
    let normalized = target.to_workspace(rect);
    assert_eq!(normalized, [-2500, -122, -1660, 958]);
    assert_eq!(target.to_desktop(normalized), rect);
}

#[test]
fn negative_and_odd_width_halves_cover_once() {
    let target = panel("left", [-1281, -150, 0, 780]);
    assert_eq!(target.half(false), [-1281, -150, -641, 780]);
    assert_eq!(target.half(true), [-641, -150, 0, 780]);
}

#[test]
fn drag_portrait_uses_work_area_and_does_not_change_legacy_halves() {
    let mut screen = panel("top", [-901, -1471, 0, 0]);
    screen.area = [-901, -1512, 0, 0];
    assert_eq!(screen.drag_half(false), [-901, -1471, 0, -736]);
    assert_eq!(screen.drag_half(true), [-901, -736, 0, 0]);
    assert_eq!(screen.half(true), [-451, -1471, 0, 0]);
    let landscape = panel("left", [-1281, -150, 0, 780]);
    for side in [false, true] {
        assert_eq!(landscape.drag_half(side), landscape.half(side));
    }
}

#[test]
fn drag_support_requires_independent_window_capabilities() {
    assert_eq!(drag_style(0x00cf_0000), [true; 3]);
    assert_eq!(drag_style(0x00cb_0000), [false, false, true]);
    assert_eq!(drag_style(0x00cc_0000), [false, true, false]);
    assert_eq!(drag_style(0), [false; 3]);
}

#[test]
fn dpi_rescales_size_around_normalized_center() {
    let src = [0, 0, 1600, 900];
    let rect = [400, 225, 1200, 675];
    let dst = [-1600, -120, 0, 780];
    let shifted = translate(rect, src, dst, 1.5, true);
    assert_eq!(shifted, [-1400, -8, -200, 667]);
    let recovered = translate(shifted, dst, src, 1.0 / 1.5, true);
    assert!(near(rect, recovered, 1));
}

#[test]
fn pull_back_from_outside_keeps_fixed_size() {
    let result = translate(
        [8000, -900, 9000, -100],
        [0, 0, 1920, 1080],
        [-640, -20, 0, 580],
        2.0,
        false,
    );
    assert_eq!(result, [-640, -20, 360, 780]);
}

#[test]
fn reconnect_refreshes_work_area_but_never_substitutes_devices_or_modes() {
    let cached = panel("second", [-2560, -182, 0, 1258]);
    let mut live = cached.clone();
    live.work[1] += 48;
    live.work[3] -= 32;
    let resolve = |list: &[Screen]| live_destination(&cached, list).cloned();
    assert_eq!(resolve(std::slice::from_ref(&live)).unwrap(), live);
    assert!(resolve(&[]).is_err());
    assert!(resolve(&[live.clone(), live.clone()]).is_err());
    for field in 0..4 {
        let mut invalid = live.clone();
        match field {
            0 => invalid.id.push_str("-other"),
            1 => invalid.area[0] += 64,
            2 => invalid.primary = true,
            _ => invalid.work[3] = invalid.work[1],
        }
        assert!(resolve(&[invalid]).is_err());
    }
}

#[test]
fn do_not_alias_or_rebind_disconnected_screen() {
    let original = panel("A", [0, 0, 800, 640]);
    let mut replacement = original.clone();
    replacement.id = "B".into();
    assert!(unique("", &[panel("", original.work)]).is_none());
    let mut resized = original.clone();
    resized.area[2] -= 1;
    assert!(!target_present(&original, &[resized]));
    assert!(!target_present(
        &original,
        &[original.clone(), original.clone()]
    ));
    assert!(unique("A", &[replacement]).is_none());
    assert!(unique("A", &[original.clone(), original]).is_none());
}
