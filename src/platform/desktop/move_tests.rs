//! A separate UI queue, frameless window and DPI-aware client. A static
//! control ignores WM_DPICHANGED and cannot exercise the second resize.
use super::*;
use crate::platform::win;
use std::time::Duration;

unsafe extern "system" fn client(h: isize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: the fixture owns this HWND. The DPI message supplies a RECT
    // valid only for the duration of this callback.
    unsafe {
        if msg == 0x02e0 && lp != 0 {
            let [x, y, r, b] = *(lp as *const Rect);
            eprintln!("test DPI {} suggested {:?}", wp & 0xffff, [x, y, r, b]);
            SetWindowPos(h, 0, x, y, r - x, b - y, 0x14);
            return 0;
        }
        win::DefWindowProcW(h, msg, wp, lp)
    }
}

#[test]
#[ignore = "Uses a synthetic second UI thread and two physical monitors"]
fn dpi_changing_client_handles_drag_layouts_and_undo() {
    // SAFETY: test threads end after the fixture, and do not share any HWND
    // with the user's applications.
    let _dpi = super::tests::test_dpi();
    let list = screens();
    let Some(to) = list.get(1) else {
        eprintln!("SKIP requires two displays");
        return;
    };
    let from = &list[0];
    let class = "MoniHop.Synthetic.DpiMove.v1";
    assert!(win::register(class, client));
    let [l, t, _, _] = from.work;
    let h = win::create(
        class,
        "MoniHop · DPI",
        0x0407_0000,
        0x0004_0100,
        [l + 50, t + 70, l + 1150, t + 760],
        0,
    );
    assert_ne!(h, 0);
    struct Own(isize);
    impl Drop for Own {
        fn drop(&mut self) {
            win::destroy(self.0)
        }
    }
    let _own = Own(h);
    // SAFETY: remove the caption that Windows added at creation on our own
    // fixture, then show it at the back of the Z order without activation.
    unsafe {
        let style = GetWindowLongW(h, -16) & !0x00c0_0000;
        assert_ne!(win::SetWindowLongPtrW(h, -16, style as isize), 0);
        assert_ne!(SetWindowPos(h, 1, 0, 0, 0, 0, 0x40 | 0x20 | 0x10 | 3), 0);
    }
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let _dpi = super::tests::test_dpi();
            let start = (0..40)
                .find_map(|_| {
                    std::thread::sleep(Duration::from_millis(10));
                    inspect(h)
                })
                .expect("fixture not visible");
            for layout in [0, 2, 3, 4, 1] {
                let w = fresh(&start).unwrap();
                let undo = drag_send(&w, to, layout, &start)
                    .unwrap_or_else(|err| panic!("layout {layout}: {err}"));
                let landed = same_presentable(&w).unwrap();
                assert_eq!(monitor(&landed, &list), Some(1));
                assert_eq!(landed.maximized, layout == 1);
                assert_eq!(minimized(&landed), layout == 4);
                if matches!(layout, 0 | 4) {
                    let target = translate(
                        start.rect,
                        from.work,
                        to.work,
                        to.dpi() as f64 / from.dpi() as f64,
                        true,
                    );
                    assert!(
                        near(landed.rect, target, 3),
                        "{:?} expected {target:?}",
                        landed.rect
                    );
                } else if matches!(layout, 2 | 3) {
                    assert!(near(
                        visible_frame(&landed).unwrap(),
                        to.drag_half(layout == 3),
                        3
                    ));
                }
                assert!(!changed(&undo));
                restore(&undo).unwrap_or_else(|err| panic!("undo layout {layout}: {err}"));
                assert!(near(fresh(&start).unwrap().rect, start.rect, 3));
            }
        });
        while !worker.is_finished() {
            let mut m = win::Msg::default();
            // SAFETY: only pump our own UI queue.
            unsafe {
                while win::PeekMessageW(&mut m, 0, 0, 0, 1) != 0 {
                    win::DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        worker.join().unwrap();
    });
}
