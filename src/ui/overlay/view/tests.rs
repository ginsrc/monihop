use super::*;
fn sample<'a>(screens: &'a [Screen], items: &'a [Item]) -> View<'a> {
    View {
        page: Page::Main,
        dark: false,
        mode: 0,
        screens,
        here: 0,
        selected: Some(7),
        receiver: 0,
        target: Some(1),
        items,
        offset: 0,
        layout: 0,
        dock: 0,
        strategy: crate::app::Strategy::Mirror,
        resizable: true,
        follow: false,
        smart: false,
        smart_hint: Some("1920 × 1080".to_owned()),
        loan: false,
        borrowed: None,
        live: None,
        frozen: false,
        black: false,
        busy: false,
        pin: None,
        drag: true,
        jump_key: "Ctrl+Alt+M".into(),
        note: "",
    }
}
fn item(index: usize, screen: usize) -> Item {
    Item {
        index,
        app: "文档".to_owned(),
        hint: "上方".to_owned(),
        screen: Some(screen),
        hwnd: 0,
    }
}
#[test]
fn transient_controls_compact_without_clipping_window_picker() {
    assert_eq!(popup_height(Page::Main, true, false, 3, false), 256);
    assert_eq!(popup_height(Page::Main, false, true, 1, false), 256);
    assert_eq!(popup_height(Page::Main, true, false, 3, true), HEIGHT);
    assert_eq!(popup_height(Page::Windows, true, false, 3, false), HEIGHT);
    assert_eq!(popup_height(Page::Main, false, true, 2, false), HEIGHT);
}
#[test]
fn minimized_send_explains_its_result_before_commit() {
    let screens = displays(&[[0, 0, 1920, 1080], [-1920, 0, 0, 1080]]);
    let items = [item(7, 0)];
    let mut v = sample(&screens, &items);
    v.layout = 4;
    assert_eq!(v.choice(1), Ok("最小化"));
    assert!(v.choice(0).is_err());
}

#[test]
fn destination_is_distinct_from_both_origin_and_current_pointer_screen() {
    let displays = displays(&[[0, 0, 1920, 1080], [-1920, 0, 0, 1080]]);
    let items = [item(7, 1)];
    let mut v = sample(&displays, &items);
    assert!(v.choice(0).is_ok());
    assert!(v.choice(1).is_err());
    v.mode = 2;
    assert!(v.choice(0).is_err());
    assert!(v.choice(1).is_ok());
    v.mode = 0;
    v.selected = None;
    assert!(v.choice(0).is_err() && v.choice(1).is_err());
}
#[test]
fn ambiguous_and_disconnected_monitors_are_never_targets() {
    let mut screens = displays(&[
        [0, 0, 1920, 1080],
        [-1920, 0, 0, 1080],
        [1920, 0, 3840, 1080],
    ]);
    screens[1].id.clear();
    screens[2].id = screens[0].id.clone();
    let items = [item(7, 0)];
    let v = sample(&screens, &items);
    assert!((0..=3).all(|i| v.choice(i).is_err()));
}
#[test]
fn borrowing_filters_received_screen_without_renumbering_sources() {
    let screens = displays(&[[0, 0, 1920, 1080], [-1920, 0, 0, 1080]]);
    let items = [item(7, 0), item(4, 1), item(2, 1)];
    let mut v = sample(&screens, &items);
    v.mode = 1;
    assert_eq!(v.rows().iter().map(|i| i.index).collect::<Vec<_>>(), [4, 2]);
    v.page = Page::Windows;
    assert_eq!(v.rows().len(), 3);
}
#[test]
fn switch_after_black_keeps_current_smart_resolution_without_new_size_hint() {
    let screens = displays(&[[0, 0, 1920, 1080], [-1920, 0, 0, 1080]]);
    let items = [item(7, 0)];
    let mut v = sample(&screens, &items);
    v.mode = 3;
    v.smart = true;
    v.smart_hint = None;
    assert!(!v.can_cast());
    v.live = Some("文档".to_owned());
    v.black = true;
    assert!(v.can_cast());
    v.selected = None;
    assert!(!v.can_cast());
}
#[test]
fn cast_checks_target_smart_source_and_pending_state() {
    let screens = displays(&[
        [0, 0, 1920, 1080],
        [-1920, 0, 0, 1080],
        [1920, 0, 3840, 1080],
    ]);
    let items = [item(7, 0), item(5, 1), item(2, 2)];
    let mut v = sample(&screens, &items);
    v.mode = 3;
    assert!(v.can_cast());
    v.busy = true;
    assert!(!v.can_cast());
    v.busy = false;
    v.selected = Some(5);
    assert!(!v.can_cast());
    v.selected = Some(2);
    assert!(v.can_cast());
    v.smart = true;
    assert!(!v.can_cast());
    v.selected = Some(7);
    assert!(v.can_cast());
    v.target = Some(0);
    assert!(!v.can_cast());
}
#[test]
#[ignore = "requires an interactive Windows desktop"]
fn native_controls_never_overlap_across_pages_and_scale_factors() {
    use crate::platform::win::{self, H};
    struct Hidden(H, H);
    impl Drop for Hidden {
        fn drop(&mut self) {
            if self.1 != 0 {
                // SAFETY: the memory DC is owned by this test thread.
                unsafe {
                    win::DeleteDC(self.1);
                }
            }
            win::destroy(self.0);
        }
    }
    let dual = displays(&[[0, 0, 1920, 1200], [-2560, -100, 0, 1340]]);
    let triple = displays(&[
        [0, 0, 1920, 1200],
        [-2560, -120, 0, 1320],
        [1920, 0, 3000, 1920],
    ]);
    let stacked = displays(&[[0, 0, 1920, 1200], [0, -1440, 2560, 0]]);
    let many = displays(
        &(0..7)
            .map(|i| [i * 100, 0, (i + 1) * 100, 100])
            .collect::<Vec<R>>(),
    );
    let items = [
        item(7, 0),
        item(1, 1),
        item(2, 1),
        item(3, 1),
        item(4, 1),
        item(5, 1),
    ];
    for percent in [100, 125, 150, 200] {
        let (w, h) = (WIDTH * percent / 100, HEIGHT * percent / 100);
        // No ShowWindow, foreground changes, pointer injection or desktop capture.
        let hidden = Hidden(
            win::create(
                "STATIC",
                "MoniHop Quick QA",
                0x80000000,
                0x08000080,
                [0, 0, w, h],
                0,
            ),
            // SAFETY: null creates an independent memory DC.
            unsafe { win::CreateCompatibleDC(0) },
        );
        assert_ne!(hidden.0, 0);
        assert_ne!(hidden.1, 0);
        for n in 0..15 {
            let screens = match n {
                4 => &triple,
                5 => &stacked,
                6 => &many,
                _ => &dual,
            };
            let mut v = sample(screens, &items);
            v.mode = match n {
                1 => 1,
                5 => 2,
                3 | 7..=10 => 3,
                _ => 0,
            };
            v.page = match n {
                2 | 11..=14 => Page::More,
                9 => Page::Windows,
                _ => Page::Main,
            };
            v.live = matches!(n, 8..=10).then(|| "文档".to_owned());
            v.dark = matches!(n, 2 | 4 | 9 | 10);
            v.smart = n == 3;
            v.busy = matches!(n, 7 | 14);
            v.black = n == 10;
            v.loan = n == 11;
            v.pin = match n {
                12 => None,
                13 => Some(Dock::default()),
                _ => Some(Dock { edge: 3, at: 3200 }),
            };
            let mut c = Canvas::start_width(hidden.0, hidden.1, None, WIDTH);
            paint(&mut c, &v);
            let hits = c.finish(hidden.1);
            let min = 32 * percent / 100;
            assert!(hits.iter().any(|(_, id)| *id == Action::Quick(Cmd::Close)));
            assert_eq!(
                hits.iter()
                    .any(|(_, id)| *id == Action::Quick(Cmd::Dock(Dock::default()))),
                matches!(n, 2 | 11),
                "reset position hit region in scene {n}"
            );
            for (i, &([l, t, r, b], cmd)) in hits.iter().enumerate() {
                assert!(
                    l >= 0 && t >= 0 && r <= w && b <= h && r - l >= min && b - t >= min,
                    "{percent}% scene {n}: {cmd:?}"
                );
                for &([x, y, u, z], prior) in &hits[..i] {
                    assert!(
                        l >= u || t >= z || r <= x || b <= y,
                        "{percent}% scene {n}: {cmd:?} overlaps {prior:?}"
                    );
                }
            }
        }
    }
}

fn displays(rects: &[R]) -> Vec<Screen> {
    rects
        .iter()
        .enumerate()
        .map(|(i, area)| Screen {
            id: format!("id{i}"),
            area: *area,
            work: *area,
            primary: i == 0,
        })
        .collect()
}
fn check(s: &[Screen]) -> Vec<R> {
    let rects = arrange(s).expect("expected spatial layout");
    assert_eq!(rects.len(), s.len());
    for (i, &[l, t, r, b]) in rects.iter().enumerate() {
        assert!(
            l >= 14 && r <= WIDTH - 14 && t >= 100 && b <= 272,
            "{rects:?}"
        );
        assert!(r - l >= 48 && b - t >= 48, "{rects:?}");
        for &[x, y, u, v] in &rects[..i] {
            assert!(
                l >= u + 8 || x >= r + 8 || t >= v + 8 || y >= b + 8,
                "{rects:?}"
            );
        }
    }
    rects
}
#[test]
fn mixed_dpi_left_display_preserves_direction_relative_size_and_offset() {
    let rects = check(&displays(&[[0, 0, 1920, 1200], [-2560, -390, 0, 1050]]));
    assert!(rects[1][2] < rects[0][0] && rects[1][1] < rects[0][1]);
    assert!(rects[1][2] - rects[1][0] > rects[0][2] - rects[0][0]);
}
#[test]
fn wide_gap_and_portrait_do_not_shrink_targets() {
    let rects = check(&displays(&[
        [0, 0, 1920, 1200],
        [-16800, -100, -12960, 2060],
        [1920, 0, 3000, 1920],
    ]));
    assert!(rects[1][2] < rects[0][0] && rects[0][2] < rects[2][0]);
    assert!(rects[2][2] - rects[2][0] < rects[2][3] - rects[2][1]);
}
#[test]
fn stacked_and_l_shaped_displays_keep_each_target_reachable() {
    let rects = check(&displays(&[
        [0, 0, 1920, 1200],
        [0, -1440, 2560, 0],
        [-1080, 0, 0, 1920],
    ]));
    assert!(rects[1][3] < rects[0][1] && rects[2][2] < rects[0][0]);
}
#[test]
fn crowded_desktop_falls_back_to_paged_list_with_original_indices() {
    let many = displays(
        &(0..8)
            .map(|i| [i * 100, 0, (i + 1) * 100, 100])
            .collect::<Vec<R>>(),
    );
    assert!(arrange(&many).is_none());
    assert!((1..=4).contains(&page_len(&many)));
}
