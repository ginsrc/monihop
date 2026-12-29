use super::*;
#[test]
#[ignore = "Displays the private pass-through hint for one frame on an interactive Windows desktop"]
fn native_overlay_is_nonactivating_and_disposable() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowLongW(hwnd: H, index: i32) -> i32;
        fn UpdateWindow(hwnd: H) -> i32;
    }
    let motion = enter();
    let panel = motion.map.as_ref().unwrap().panel;
    // No foreign target, input hooks, input synthesis, or change to cursor position.
    RUN.with(|r| {
        r.replace(Some(Run {
            hwnd: 0,
            timer_owner: 0,
            source: None,
            label: "测试窗口".into(),
            last_held: motion.start,
            first_up: None,
            popup: 0,
            motion,
            since: Instant::now(),
            release_deadline: None,
        }))
    });
    show(0, panel);
    let popup = RUN.with_borrow(|r| r.as_ref().map(|v| v.popup).unwrap_or_default());
    assert_ne!(popup, 0);
    // SAFETY: only inspect, repaint and dispose of our own test overlay.
    unsafe {
        assert_ne!(UpdateWindow(popup), 0);
        assert_eq!(winrect(popup), surface::outer(panel, 18));
        assert_ne!(GetForegroundWindow(), popup);
        assert_ne!(IsWindowVisible(popup), 0);
        let mask = 0x08000000 | 0x00080000 | 0x80 | 0x20;
        assert_eq!(GetWindowLongW(popup, -20) & mask, mask);
        assert_eq!(SendMessageW(popup, 0x84, 0, 0), -1);
        cancel();
        assert_eq!(IsWindow(popup), 0);
    }
}

#[test]
#[ignore = "Real passive overlay and synthetic release on an owned, non-activated Windows fixture"]
fn native_simulated_drop_checks_hit_identity_and_single_use() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: H) -> H;
        fn UpdateWindow(hwnd: H) -> i32;
    }
    struct Fixture(H, H);
    impl Drop for Fixture {
        fn drop(&mut self) {
            cancel();
            destroy(self.0);
            unsafe {
                SetThreadDpiAwarenessContext(self.1);
            }
        }
    }
    let previous = unsafe { SetThreadDpiAwarenessContext(-4) };
    assert_ne!(previous, 0);
    let mut fixture = Fixture(0, previous);
    let mut screens = desktop::screens();
    let index = screens.iter().position(|s| s.primary).unwrap();
    let dpi = screens[index].dpi();
    let [x, y] = center(screens[index].work);
    let px = |n| scaled(n, dpi);
    if screens.len() == 1 {
        let mut virtual_left = screens[0].clone();
        virtual_left.id.push_str(".fixture");
        let offset = virtual_left.area[2] - virtual_left.area[0];
        for edge in [0, 2] {
            virtual_left.area[edge] -= offset;
            virtual_left.work[edge] -= offset;
        }
        screens.push(virtual_left);
    }
    let target = if index == 0 { 1 } else { 0 };
    let class = "MoniHop.Rust.Drag.Fixture";
    assert!(register(class, DefWindowProcW));
    let start = [x - px(26), y - px(142)];
    let outer = [x - px(210), y - px(165), x + px(210), y + px(175)];
    let hwnd = create(class, "MoniHop · 拖窗测试", 0x00cf0000, 0, outer, 0);
    fixture.0 = hwnd;
    assert_ne!(hwnd, 0);
    assert!(place(hwnd, outer, 0, true));
    let before = desktop::inspect(hwnd).unwrap();
    begin(
        hwnd,
        before.clone(),
        Motion::new(start, dpi, &screens).unwrap(),
    );
    let instant = RUN.with_borrow(|r| r.as_ref().unwrap().popup);
    assert!(
        viewable(instant),
        "move notification must display the gate before timer tick"
    );
    assert_ne!(unsafe { GetForegroundWindow() }, instant);
    cancel();
    let moved = [outer[0] + px(26), outer[1], outer[2] + px(26), outer[3]];
    assert!(place(hwnd, moved, 0, true));
    assert_eq!(movement(before.rect, winrect(hwnd)), Some(true));
    let mut motion = Motion::new(start, dpi, &screens).unwrap();
    let rest = [x, start[1]];
    motion.tick(rest, 0);
    assert_eq!(motion.view, View::Gate);
    let map = motion.map.as_ref().unwrap();
    let (gate, panel, card) = (map.gate, map.panel, map.cards[target]);
    let at = |[x, y]: P| unsafe { WindowFromPoint(Pt { x, y }) };
    let p = center(card);
    let underlying = at(p);
    RUN.with(|r| {
        r.replace(Some(Run {
            hwnd,
            timer_owner: 0,
            source: Some(before.clone()),
            label: "测试窗口".into(),
            last_held: rest,
            first_up: None,
            popup: 0,
            motion,
            since: Instant::now(),
            release_deadline: None,
        }))
    });
    show(0, gate);
    let popup = RUN.with_borrow(|r| r.as_ref().unwrap().popup);
    assert_ne!(popup, 0);
    assert_ne!(unsafe { UpdateWindow(popup) }, 0);
    assert_eq!(
        winrect(popup),
        surface::outer(gate, (gate[3] - gate[1]) / 2)
    );
    assert_ne!(at(center(gate)), popup);
    let tick = |p, ms| {
        RUN.with_borrow_mut(|r| {
            let run = r.as_mut().unwrap();
            run.motion.tick(p, ms);
            run.last_held = p;
            run.motion.release(p)
        })
    };
    assert_eq!(tick(center(gate), 260), None);
    show(popup, panel);
    assert_eq!(tick(p, 290), None);
    assert_eq!(tick(p, 380), Some(target));
    show(popup, panel);
    assert_ne!(unsafe { UpdateWindow(popup) }, 0);
    assert_eq!(winrect(popup), surface::outer(panel, scaled(18, dpi)));
    assert_eq!(at(p), underlying);
    assert_ne!(at(p), popup);
    assert_ne!(unsafe { GetForegroundWindow() }, hwnd);
    let active = RUN.with(|r| r.take()).unwrap();
    assert_eq!(queue_release(active, p), Some(target));
    let claim = |screens: &[Screen]| claim_drop(hwnd, target, screens, Some(hwnd));
    let (claimed, destination, layout, _) = claim(&screens).expect("synthetic release");
    assert_eq!((destination, layout), (target, 0));
    assert!(desktop::same_window(&claimed, &before));
    assert!(claim(&screens).is_none());
    // The layout travels only with the local one-shot ticket. In
    // particular an integer in the posted Windows message cannot
    // convert a normal drop into a minimize action.
    for layout in 1..=4 {
        let mut motion = Motion::new(start, dpi, &screens).unwrap();
        let map = motion.map.as_ref().unwrap();
        let gate = center(map.gate);
        let slot = center(map.slots.iter().find(|o| o.0 == layout).unwrap().1);
        motion.tick(gate, 0);
        motion.tick(p, 10);
        motion.tick(p, 110);
        motion.tick(slot, 120);
        motion.tick(slot, 220);
        let active = Run {
            hwnd,
            timer_owner: 0,
            source: Some(before.clone()),
            label: "测试窗口".into(),
            last_held: slot,
            first_up: Some(slot),
            popup: 0,
            motion,
            since: Instant::now(),
            release_deadline: None,
        };
        assert_eq!(queue_release(active, slot), Some(target));
        let (claimed, dest, mode, origin) = claim(&screens).unwrap();
        assert_eq!((dest, mode), (target, layout));
        assert_eq!((claimed.rect, origin.rect), (moved, before.rect));
        assert!(claim(&screens).is_none());
    }
    let issue = |age| {
        TICKET.with(|t| {
            t.replace(Some(DropTicket {
                source: before.clone(),
                screens: screens.clone(),
                destination: target,
                route: Route::Send(0),
                issued: Instant::now() - std::time::Duration::from_millis(age),
            }))
        });
    };
    // Current monitor is chosen by largest intersection. A large
    // frame can straddle the seam while its title bar remains on the
    // operating screen. Only the origin and the selected card matter.
    if let Some(other) = screens.get(target)
        && other.area[2] == screens[index].area[0]
    {
        let seam = other.area[2];
        let top = other.work[1].max(screens[index].work[1]) + 80;
        let cross = [seam - 350, top, seam + 135, top + 310];
        assert!(place(hwnd, cross, 0, true));
        assert_eq!(
            desktop::monitor(&desktop::inspect(hwnd).unwrap(), &screens),
            Some(target)
        );
        issue(0);
        assert!(
            claim(&screens).is_some(),
            "drag may straddle the selected screen"
        );
        assert!(claim(&screens).is_none());
        assert!(place(hwnd, moved, 0, true));
    }
    issue(501);
    assert!(claim(&screens).is_none());
    issue(0);
    let mut stale = screens.clone();
    stale[target].id.push_str(".other");
    assert!(claim(&stale).is_none());
    assert!(claim(&screens).is_none());
    issue(0);
    assert!(claim_drop(hwnd, target, &screens, None).is_none());
    issue(0);
    assert!(claim_drop(hwnd, target, &screens, Some(0)).is_none());
    issue(0);
    cancel();
    assert!(claim(&screens).is_none());
    // A send ticket cannot be turned into a return by posting RETURN_MSG.
    issue(0);
    let back = || claim_return(hwnd, &before, target, &screens, Some(hwnd));
    assert!(!back());
    // A real, noninteractive fixture and the same layered surface and
    // release path as a title drag. The pointer never moves in this test.
    let motion = Motion::base(start, dpi, &screens)
        .unwrap()
        .returning(&screens[target].id, hwnd)
        .unwrap();
    let View::Return(zone, false) = motion.view else {
        panic!()
    };
    let dest = center(zone.rect);
    // Use our own stable hit target. At the seam the foreground app can
    // legitimately replace its toolbar or tooltip during this assertion.
    struct HitTarget(H);
    impl Drop for HitTarget {
        fn drop(&mut self) {
            crate::platform::win::destroy(self.0);
        }
    }
    let under = HitTarget(create(
        class,
        "MoniHop · 归还测试",
        0x80000000,
        0x08000080,
        zone.rect,
        0,
    ));
    let owner = under.0;
    assert_ne!(owner, 0);
    assert!(place(owner, zone.rect, -1, true));
    assert_eq!(at(dest), owner);
    RUN.with(|r| {
        r.replace(Some(Run {
            hwnd,
            timer_owner: 0,
            source: Some(before.clone()),
            label: "测试窗口".into(),
            last_held: start,
            first_up: None,
            popup: 0,
            motion,
            since: Instant::now(),
            release_deadline: None,
        }))
    });
    show(0, zone.rect);
    let popup = RUN.with_borrow(|r| r.as_ref().unwrap().popup);
    assert_ne!(popup, 0);
    assert_eq!(at(dest), owner);
    assert_eq!(tick(dest, 40), Some(target));
    show(popup, zone.rect);
    assert_eq!(at(dest), owner);
    assert_ne!(unsafe { GetForegroundWindow() }, popup);
    let active = RUN.with(|r| r.take()).unwrap();
    assert_eq!(queue_release(active, dest), None);
    let mut msg = Msg::default();
    // SAFETY: only dequeue this fixture's private return message.
    assert_ne!(
        unsafe { PeekMessageW(&mut msg, hwnd, RETURN_MSG, RETURN_MSG, 1) },
        0
    );
    assert_eq!((msg.wp as H, msg.lp), (hwnd, 0));
    assert!(back());
    assert!(!back());
    assert_eq!(winrect(hwnd), moved);
}

fn screens() -> Vec<Screen> {
    vec![
        Screen {
            id: "local".into(),
            area: [0, 0, 1920, 1080],
            work: [0, 0, 1920, 1040],
            primary: true,
        },
        Screen {
            id: "left".into(),
            area: [-1920, 0, 0, 1080],
            work: [-1920, 0, 0, 1040],
            primary: false,
        },
    ]
}
fn center(r: R) -> P {
    [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2]
}
fn session() -> Motion {
    Motion::new([700, 300], 96, &screens()).unwrap()
}
#[test]
fn borrowed_drop_requires_explicit_entry_on_connected_origin() {
    let initial = || Motion::base([700, 300], 96, &screens()).unwrap();
    let mut m = initial().returning("left", 7).expect("borrowed drag");
    let View::Return(zone, false) = m.view else {
        panic!()
    };
    let p = center(zone.rect);
    assert!(m.map.is_none());
    assert_eq!(m.release(m.start), None);
    assert_eq!(m.release(p), None);
    m.tick(p, 10);
    assert_eq!(m.release(p), Some(1));
    assert_eq!(m.release(m.start), None);
    m.tick(m.start, 30);
    assert_eq!(m.release(p), None);
    m.tick(p, 50);
    m.tick([0, p[1]], 60);
    m.tick(p, 70);
    assert_eq!(m.view, View::End);
    assert_eq!(m.release(p), None);
    assert!(initial().returning("gone", 7).is_none());
    assert!(initial().returning("local", 7).is_none());
    assert!(initial().returning("left", 0).is_none());
}
#[test]
fn borrowed_drop_matches_origin_direction_and_avoids_start_and_snap_zones() {
    for (area, edge) in [
        ([-1920, 0, 0, 1080], Edge::Left),
        ([1920, 20, 3000, 1940], Edge::Right),
        ([-300, -1440, 2260, 0], Edge::Top),
        ([300, 1080, 2220, 2160], Edge::Bottom),
    ] {
        let mut list = screens();
        list[1].area = area;
        list[1].work = area;
        for dpi in [96, 120, 144, 192] {
            let make = |start| {
                Motion::base(start, dpi, &list)
                    .unwrap()
                    .returning("left", 7)
                    .unwrap()
            };
            let m = make([700, 300]);
            let View::Return(zone, false) = m.view else {
                panic!()
            };
            let [l, t, r, b] = zone.rect;
            assert_eq!(zone.edge, edge);
            assert!(hit(m.safe_zone(), [l, t]) && hit(m.safe_zone(), [r, b]));
            assert_eq!(r - l, scaled(RETURN_WIDTH, dpi));
            let start = center(zone.rect);
            let View::Return(next, false) = make(start).view else {
                panic!()
            };
            assert!(!hit(next.rect, start));
        }
    }
}
fn enter() -> Motion {
    let mut m = session();
    m.tick([735, 300], 0);
    m.tick([735, 300], 240);
    assert_eq!(m.view, View::Gate);
    m.tick(center(m.map.as_ref().unwrap().gate), 260);
    assert_eq!(m.view, View::Map(None, false));
    m
}
#[test]
fn drag_to_layout_arms_exact_hit_and_only_while_supported() {
    for id in 1..=4 {
        let mut m = enter();
        let map = m.map.as_ref().unwrap();
        let card = center(map.cards[1]);
        let point = center(map.slots.iter().find(|s| s.0 == id).unwrap().1);
        let other = center(map.slots.iter().find(|s| s.0 != id).unwrap().1);
        let gap = [card[0], map.slots[0].1[1] - 6];
        m.tick(point, 300);
        m.tick(point, 400);
        assert_eq!(m.release(point), None, "no implicit target from bar");
        m.tick(card, 420);
        m.tick(gap, 480);
        assert_eq!(m.release(gap), None);
        m.tick(point, 500);
        m.tick(point, 589);
        assert_eq!(m.release(point), None);
        m.tick(point, 590);
        assert_eq!(m.release(point), Some(1));
        assert_eq!(m.layout, Some(id));
        for stale in [card, gap, other] {
            assert_eq!(m.release(stale), None);
        }
        m.tick(other, 600);
        assert_eq!(m.release(other), None);
        m.support = [false; 3];
        m.tick(point, 710);
        m.tick(point, 820);
        assert_eq!(m.release(point), None);
        m.tick(card, 830);
        m.tick(card, 930);
        assert_eq!(m.release(card), Some(1));
        assert_eq!(m.layout, Some(0));
    }
}

#[test]
fn three_displays_preserve_choice_in_transit_and_rearm_after_switch() {
    let mut ss = screens();
    ss.push(Screen {
        id: "side".into(),
        area: [1920, 0, 3000, 1920],
        work: [1920, 0, 3000, 1880],
        primary: false,
    });
    let mut m = Motion::new([700, 300], 96, &ss).unwrap();
    let map = m.map.as_ref().unwrap();
    let (gate, left, side, slot) = (
        center(map.gate),
        center(map.cards[1]),
        center(map.cards[2]),
        center(map.slots[0].1),
    );
    m.tick(gate, 100);
    m.tick(left, 110);
    m.tick(left, 201);
    m.tick(side, 220);
    m.tick(slot, 240);
    m.tick(slot, 341);
    assert_eq!(m.release(slot), Some(1));
    assert_eq!(layout_name(2, &ss[1]), "左半屏");
    m.tick(side, 350);
    m.tick(side, 451);
    m.tick(slot, 475);
    m.tick(slot, 575);
    assert_eq!(m.release(slot), Some(2));
    assert_eq!(layout_name(2, &ss[2]), "上半屏");
    assert_eq!(layout_name(3, &ss[2]), "下半屏");
}

#[test]
#[ignore = "Renders passive schematic layout states on a private Windows overlay"]
fn layout_previews_are_nonactivating_and_never_capture_the_pointer() {
    assert!(register("MoniHop.Rust.Layout.Test.1", overlay));
    let h = create(
        "MoniHop.Rust.Layout.Test.1",
        "",
        0x80000000,
        0x080800a0,
        [0, 0, 100, 100],
        0,
    );
    assert_ne!(h, 0);
    let mut displays = screens();
    displays[0].area = [0, 0, 1920, 1200];
    displays[0].work = [0, 0, 1920, 1140];
    displays[1].area = [-2560, 0, 0, 1440];
    for (dpi, dark, layout) in [
        (120, false, None),
        (120, false, Some(0)),
        (120, false, Some(2)),
        (120, false, Some(1)),
        (120, true, Some(4)),
        (144, true, Some(3)),
        (96, false, Some(3)),
        (96, false, Some(4)),
        (192, true, Some(2)),
    ] {
        if dpi == 144 {
            displays[1].area = [-1080, 0, 0, 1920];
        }
        if dpi == 96 && displays.len() == 2 {
            displays.push(Screen {
                id: "above".into(),
                area: [0, -1080, 1920, 0],
                work: [0, -1080, 1920, -40],
                primary: false,
            });
        }
        if dpi == 192 {
            displays.push(Screen {
                id: "fifth".into(),
                area: [1920, 0, 3840, 1080],
                work: [1920, 0, 3840, 1040],
                primary: false,
            });
            displays.push(Screen {
                id: "sixth".into(),
                area: [3840, 0, 5760, 1080],
                work: [3840, 0, 5760, 1040],
                primary: false,
            });
        }
        let mut m = Motion::new([480, 135], dpi, &displays).unwrap();
        let map = m.map.as_ref().unwrap();
        let (gate, rect, card, slots) = (map.gate, map.panel, map.cards[1], map.slots);
        m.tick(center(gate), 1);
        if let Some(id) = layout {
            m.tick(center(card), 10);
            m.tick(center(card), 110);
            let p = if id == 0 {
                center(card)
            } else {
                center(slots.iter().find(|v| v.0 == id).unwrap().1)
            };
            m.tick(p, 130);
            m.tick(p, 225);
            assert_eq!(m.release(p), Some(1));
            assert_eq!(m.layout, Some(id));
        }
        let run = Run {
            hwnd: 0,
            timer_owner: 0,
            source: None,
            label: "会议文档".into(),
            last_held: m.start,
            first_up: None,
            popup: 0,
            motion: m,
            since: Instant::now(),
            release_deadline: None,
        };
        assert!(surface::present(h, rect, scaled(18, dpi), |dc| ui::draw(
            dc, rect, &run, dark
        )));
        assert_ne!(unsafe { GetForegroundWindow() }, h);
        assert_eq!(unsafe { SendMessageW(h, 0x84, 0, 0) }, -1);
    }
    destroy(h);
}

#[test]
fn layouts_have_space_below_every_screen_on_mixed_dpi_desktops() {
    for dpi in [96, 120, 144, 192] {
        let mut displays = screens();
        displays[0].area = [0, 0, 2560, 1440];
        displays[0].work = [0, 0, 2560, 1380];
        let m = Motion::new([1200, 480], dpi, &displays).unwrap();
        let map = m.map.unwrap();
        let bottom = map.cards.iter().map(|r| r[3]).max().unwrap();
        assert!(
            map.panel[3] - bottom >= scaled(84, dpi),
            "missing layout strip at {dpi} dpi"
        );
    }
}

#[test]
fn leaving_map_after_selecting_closes_it_and_discards_selection() {
    let mut m = enter();
    let map = m.map.as_ref().unwrap();
    let p = center(map.cards[1]);
    let away = [map.panel[0] - 16, p[1]];
    m.tick(p, 300);
    m.tick(p, 400);
    assert_eq!(m.release(p), Some(1));
    m.tick(away, 410);
    assert_eq!(m.view, View::End);
    assert_eq!(m.release(p), None);
}

#[test]
fn opening_a_map_never_arms_a_card_beneath_the_gate() {
    // A tall map can overlap the former gate in a small work area.
    let mut m = session();
    let map = m.map.as_mut().unwrap();
    map.gate = map.cards[1];
    let p = center(map.gate);
    m.tick(p, 0);
    m.tick(p, 100);
    m.tick(p, 200);
    assert_eq!(m.release(p), None);
}

#[test]
fn compact_gate_never_sits_on_a_straight_horizontal_drag() {
    let mut displays = screens();
    displays[0].area = [0, 0, 1366, 768];
    displays[0].work = [0, 0, 1366, 720];
    for y in (65..680).step_by(9) {
        let m = Motion::new([680, y], 120, &displays).unwrap();
        let gate = m.map.unwrap().gate;
        assert!(
            gate[3] <= y || gate[1] > y,
            "gate {gate:?} intercepts horizontal movement from {y}"
        );
    }
}

#[test]
fn compact_desktop_has_an_immediate_portal_in_the_vertical_middle() {
    let mut ss = screens();
    ss[0].area = [0, 0, 1366, 768];
    ss[0].work = [0, 0, 1366, 720];
    let p = [687, 377];
    let m = Motion::new(p, 120, &ss).unwrap();
    let layout = m.map.unwrap();
    assert!(layout.gate[1] >= 0 && layout.panel[1] >= 0);
    assert!(layout.gate[3] <= 720 && layout.panel[3] <= 720);
    assert!(!hit(layout.gate, p));
    assert!(layout.gate[1] >= layout.panel[3] || layout.panel[1] >= layout.gate[3]);
}
#[test]
fn real_move_shows_gate_without_waiting_or_opening_a_panel() {
    let mut m = session();
    // At the move notification, before any timer or extra pointer movement.
    assert_eq!(m.view, View::Gate);
    let gate = m.map.as_ref().expect("immediate portal").gate;
    assert!(!hit(gate, [700, 300]));
    assert_eq!(m.release(center(gate)), None);
    m.tick([701, 300], 1);
    assert_eq!(m.view, View::Gate);
    m.tick([716, 300], 2);
    assert_eq!(m.view, View::Gate);
    let first = m.map.as_ref().unwrap().gate;
    m.tick([925, 300], 23);
    assert_eq!(m.view, View::Gate);
    let next = m.map.as_ref().unwrap().gate;
    assert_ne!(first, next);
    assert!(!hit(next, [925, 300]));
    m.tick(center(next), 58);
    assert_eq!(m.view, View::Map(None, false));
}
#[test]
fn vertical_move_never_opens_map_by_passing_straight_through() {
    for dy in [1, -1] {
        let mut m = session();
        for step in 1..=13 {
            let p = [700, 300 + dy * step * 16];
            m.tick(p, step as u64 * 16);
            assert_eq!(m.view, View::Gate);
            assert_eq!(m.release(p), None);
        }
    }
}
#[test]
fn leaving_snap_strip_enables_the_same_drag() {
    let mut m = Motion::new([380, 16], 96, &screens()).unwrap();
    assert_eq!(m.view, View::Gate);
    m.tick([400, 26], 10);
    assert_eq!(m.view, View::Gate);
    m.tick([420, 108], 28);
    assert_eq!(m.view, View::Gate);
    m.tick([420, 17], 60);
    assert_eq!(m.view, View::End);
}
#[test]
fn never_move_until_enter_and_release() {
    let mut m = enter();
    let p = center(m.map.as_ref().unwrap().cards[1]);
    m.tick(p, 300);
    m.tick(p, 389);
    assert_eq!(m.release(p), None);
    m.tick(p, 390);
    assert_eq!(m.release(p), Some(1));
    assert_eq!(m.release([0, 0]), None);
    assert_eq!(m.release(center(m.map.as_ref().unwrap().cards[0])), None);
    m.tick([740, 300], 400);
    assert_eq!(m.release(p), None);
}
#[test]
fn early_release_and_pass_through_are_safe() {
    let mut m = session();
    m.tick([700, 300], 500);
    assert_eq!(m.view, View::Gate);
    m.tick([735, 300], 510);
    assert_eq!(m.view, View::Gate);
    m.tick([735, 300], 750);
    assert_eq!(m.view, View::Gate);
    assert_eq!(m.release([735, 352]), None);
    m.tick([950, 300], 780);
    m.tick([950, 300], 2000);
    assert_eq!(m.view, View::Gate);
    assert_eq!(m.release([950, 300]), None);
}
#[test]
fn snap_and_monitor_seams_cancel_the_drag() {
    for point in [[960, 10], [-1, 450], [1919, 100], [910, 1039]] {
        let mut m = enter();
        m.tick(point, 310);
        assert_eq!(m.view, View::End);
    }
}
#[test]
fn physical_layout_preserves_left_and_flips_near_bottom() {
    let mut m = session();
    m.tick([1100, 910], 0);
    m.tick([1100, 910], 250);
    let map = m.map.unwrap();
    assert!(map.gate[3] < 910 && map.panel[3] < map.gate[1]);
    assert!(map.cards[1][2] < map.cards[0][0]);
}

#[test]
fn native_motion_requires_a_translated_titlebar_without_resize() {
    let old = [300, 100, 1120, 620];
    let p = [450, 129];
    assert!(on_title(old, p, 96));
    for outside in [[450, 102], [301, 120], [1119, 130], [420, 392]] {
        assert!(!on_title(old, outside, 96));
    }
    assert_eq!(movement(old, old), Some(false));
    assert_eq!(movement(old, [301, 100, 1121, 620]), Some(true));
    assert_eq!(movement(old, [316, 100, 1136, 620]), Some(true));
    assert_eq!(movement(old, [280, 70, 1100, 590]), Some(true));
    for changed in [
        [320, 100, 1120, 620],
        [300, 120, 1120, 620],
        [300, 100, 1150, 640],
        [0; 4],
    ] {
        assert_eq!(movement(old, changed), None);
    }
}

#[test]
fn crossing_origin_never_commits_a_drop() {
    let mut m = session();
    m.tick([725, 300], 1);
    m.tick([701, 300], 25);
    m.tick([701, 300], 280);
    assert_eq!(m.view, View::Gate);
    m.tick([745, 300], 300);
    m.tick([745, 300], 540);
    assert_eq!(m.view, View::Gate);
    let gate = center(m.map.as_ref().unwrap().gate);
    m.tick(gate, 560);
    m.tick(gate, 690);
    assert_eq!(m.release(gate), None);
}

#[test]
fn fresh_title_drag_at_top_keeps_the_portal_until_leaving_the_strip() {
    let mut m = Motion::new([450, 30], 96, &screens()).unwrap();
    m.tick([450, 30], 0);
    m.tick([450, 105], 50);
    m.tick([450, 105], 290);
    assert_eq!(m.view, View::Gate);
}

#[test]
fn widely_spaced_or_dense_displays_have_readable_non_overlapping_cards() {
    let mut displays = screens();
    displays[1].area = [-28400, 0, -27320, 1920];
    for n in 2..=6 {
        if n > 2 {
            let x = n * 1920;
            displays.push(Screen {
                id: n.to_string(),
                area: [x, 0, x + 1920, 1080],
                work: [x, 0, x + 1920, 1040],
                primary: false,
            });
        }
        let m = Motion::new([720, 300], 96, &displays).unwrap();
        let map = m.arrange().unwrap();
        for (i, &[l, t, r, b]) in map.cards.iter().enumerate() {
            assert!(r - l >= 48 && b - t >= 48);
            assert!(
                map.cards[..i]
                    .iter()
                    .all(|&[x, y, u, v]| r + 8 <= x || b + 8 <= y || u + 8 <= l || v + 8 <= t)
            );
        }
    }
}
