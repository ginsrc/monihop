use super::*;

fn display(id: &str, area: Rect) -> Screen {
    Screen {
        id: id.into(),
        area,
        work: [area[0] + 40, area[1], area[2], area[3] - 40],
        primary: false,
    }
}

#[test]
fn side_is_the_near_edge_even_on_a_portrait_receiver() {
    let to = display("receiver", [-900, -80, 0, 1520]);
    let left = display("left", [-2820, 0, -900, 1080]);
    let right = display("right", [0, 0, 1920, 1080]);
    let up = display("above", [-900, -1680, 0, -80]);
    let side = |from| borrow_rect(from, &to, [0, 0, 800, 640], true, 0);
    assert_eq!(side(&left), [-860, -80, -430, 1480]);
    assert_eq!(side(&right), [-430, -80, 0, 1480]);
    assert_eq!(side(&up), [-430, -80, 0, 1480]);
}

#[test]
fn centered_borrow_leaves_work_area_margins() {
    let from = display("source", [0, 0, 2560, 1440]);
    let to = display("receiver", [-1640, 300, 0, 1340]);
    let rect = borrow_rect(&from, &to, from.area, true, 1);
    assert_eq!(rect, [-1440, 400, -160, 1200]);
}

#[test]
fn fixed_size_borrow_retains_bounds_and_avoids_the_taskbar() {
    let from = display("source", [0, 0, 1920, 1080]);
    let to = display("receiver", [-1640, 300, 0, 1340]);
    let window = [100, 100, 700, 500];
    assert_eq!(
        borrow_rect(&from, &to, window, false, 0),
        [-600, 600, 0, 1000]
    );
    assert_eq!(
        borrow_rect(&from, &to, window, false, 1),
        [-1100, 600, -500, 1000]
    );
    assert_eq!(
        borrow_rect(&from, &to, [0, 0, 2000, 1200], false, 1),
        [-1600, 300, 400, 1500]
    );
}

#[test]
#[ignore = "Creates only a synthetic window on a two-display desktop"]
fn native_borrow_returns_after_user_changes() {
    let _dpi = super::tests::test_dpi();
    let displays = screens();
    let Some(from) = displays.get(1) else {
        eprintln!("SKIP requires two displays");
        return;
    };
    let to = &displays[0];
    let [l, t, _, _] = from.work;
    let h = crate::platform::win::create(
        "STATIC",
        "MoniHop · 借窗口",
        0x00cf_0000,
        0,
        [l + 60, t + 60, l + 740, t + 480],
        0,
    );
    assert_ne!(h, 0);
    struct Own(isize);
    impl Drop for Own {
        fn drop(&mut self) {
            crate::platform::win::destroy(self.0);
        }
    }
    let own = Own(h);
    // SAFETY: SW_SHOWNOACTIVATE on our test window only.
    unsafe { ShowWindow(h, 4) };
    let start = (0..40)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            inspect(h)
        })
        .expect("fixture must be visible");
    assert_eq!(monitor(&start, &displays), Some(1));
    let mut stale = start.clone();
    stale.key.created[0] ^= 1;
    assert!(borrow(&stale, to, 0).is_err());
    assert!(borrow(&start, from, 0).is_err());
    assert!(borrow(&start, to, 3).is_err());
    assert_eq!(fresh(&start).unwrap().rect, start.rect);

    for layout in [0, 1, 2] {
        let undo = borrow(&fresh(&start).unwrap(), to, layout).unwrap();
        assert_eq!(undo.origin_id(), Some(from.id.as_str()));
        assert!(same_window(&start, undo.borrowed_window()));
        let w = fresh(&start).unwrap();
        assert_eq!(monitor(&w, &displays), Some(0));
        assert_eq!(w.maximized, layout == 2);
        assert!(!changed(&undo));
        let [x, y, _, _] = to.work;
        let smaller = [x + 50, y + 50, x + 660, y + 460];
        match layout {
            0 => {
                let half = borrow_rect(from, to, start.rect, true, 0);
                assert!(near(visible_frame(&w).unwrap(), half, 3));
                apply(&w, to, smaller, false).unwrap();
            }
            1 => {
                assert!(near(w.rect, borrow_rect(from, to, start.rect, true, 1), 3));
                apply(&w, to, smaller, true).unwrap();
            }
            _ => minimize_after_cast(&w).unwrap(),
        }
        assert!(changed(&undo));
        restore(&undo).unwrap_or_else(|e| panic!("layout {layout}: {e}"));
        let returned = fresh(&start).unwrap();
        assert!(!returned.maximized);
        assert!(near(returned.rect, start.rect, 3));
    }

    let zoomed = apply(&fresh(&start).unwrap(), from, start.rect, true).unwrap();
    let normal = drag_restore_rect(h).unwrap();
    let undo = borrow(&zoomed, to, 0).unwrap();
    assert!(!fresh(&start).unwrap().maximized);
    minimize_after_cast(&start).unwrap();
    restore(&undo).unwrap();
    assert_eq!(monitor(&fresh(&start).unwrap(), &displays), Some(1));
    assert!(near(drag_restore_rect(h).unwrap(), normal, 3));
    drop(own);
    assert!(restore(&undo).is_err());
}
