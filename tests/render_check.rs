//! Native rendering smoke test. No user window enumeration, commands or files.
//! Run on an unlocked Windows desktop:
//! `cargo test --locked --test render_check -- --ignored --test-threads=1`.
//! Both source and observed output are created by this process. The staging read
//! here is intentionally confined to the test binary, never the production path.
#![cfg(windows)]

use std::time::{Duration, Instant};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
use windows::core::{PCWSTR, w};

// Include the production renderer so the probe can reuse its WGC device and
// bounded pool without turning pixel access into a public renderer API.
const RED: u32 = 0xff0000;
const GREEN: u32 = 0x00ff00;
const BLUE: u32 = 0x0000ff;
const EDGE: u32 = 0x02_000000;
const BLACK_FRAME: u32 = 0x01_000000; // sentinel outside the 24-bit RGB range

mod engine {
    use super::{BLACK_FRAME, BLUE, EDGE, GREEN, RED};
    include!("../src/presentation/engine.rs");

    pub(super) struct Solid(Pipeline);
    impl Solid {
        pub(super) fn new() -> Result<Self, String> {
            Pipeline::create().map(Self).map_err(reason)
        }
        pub(super) fn paint(&mut self, window: HWND, rgb: u32) -> Result<(), String> {
            self.0
                .clear_window(
                    window,
                    D2D1_COLOR_F {
                        r: ((rgb >> 16) & 255) as f32 / 255.,
                        g: ((rgb >> 8) & 255) as f32 / 255.,
                        b: (rgb & 255) as f32 / 255.,
                        a: 1.,
                    },
                )
                .map_err(reason)
        }
    }

    // Simulate a GPU-busy presentation: leave the new copy queued for tick.
    pub(super) fn queue_candidate(e: &mut Engine) -> Result<bool, String> {
        let Some(frame) = e.capture.as_ref().unwrap().newest().map_err(reason)? else {
            return Ok(false);
        };
        let copied = e.pipeline.copy_frame(&frame, e.dimensions, None, false);
        frame.Close().map_err(reason)?;
        copied.map_err(reason)
    }

    pub(super) fn check_failed_present(e: &mut Engine) {
        let p = &mut e.pipeline;
        let front = p.front.as_ref().unwrap().texture.as_raw();
        assert!(p.pending_copy);
        for status in [DXGI_ERROR_WAS_STILL_DRAWING, DXGI_STATUS_OCCLUDED] {
            assert!(!p.finish_present(status, true).unwrap());
            assert!(p.pending_copy);
            assert_eq!(p.front.as_ref().unwrap().texture.as_raw(), front);
        }
        assert!(
            p.finish_present(HRESULT(0x80004005u32 as i32), true)
                .is_err()
        );
        assert!(!p.pending_copy && p.spare.is_none());
        assert_eq!(p.front.as_ref().unwrap().texture.as_raw(), front);
        println!("PASS simulated busy, occluded and failed Present");
    }

    pub(super) fn check_idle(e: &mut Engine) -> Result<(), String> {
        // Model a quiet interval without changing the capture item.
        let capture = e.capture.take();
        let count = |e: &Engine| unsafe {
            e.pipeline
                .chain
                .as_ref()
                .unwrap()
                .GetLastPresentCount()
                .map_err(reason)
        };
        let before = count(e)?;
        for _ in 0..20 {
            assert!(!e.tick()?);
        }
        assert_eq!(count(e)?, before);
        e.capture = capture;
        println!("PASS 20 idle ticks without GPU presentation");
        Ok(())
    }

    pub(super) fn linear_reference(e: &Engine) -> Result<(), String> {
        // Draw the same synthetic frame on the same target, changing only
        // the kernel to get a measured reference for the old renderer.
        let p = &e.pipeline;
        assert_eq!(p.extent, (400, 200));
        assert_eq!(e.size(), (256, 128));
        let (rect, _, _) = draw_plan(p.extent, e.size(), p.pixel_match);
        // SAFETY: test owns this synthetic frame and the whole swap chain.
        unsafe {
            p.painter.BeginDraw();
            p.painter.DrawBitmap(
                &p.front.as_ref().unwrap().bitmap,
                Some(&rect),
                1.,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
            p.painter.EndDraw(None, None).map_err(reason)?;
            p.chain
                .as_ref()
                .unwrap()
                .Present(1, DXGI_PRESENT(0))
                .ok()
                .map_err(reason)
        }
    }

    pub(super) struct Probe {
        capture: Capture,
        _item: GraphicsCaptureItem,
    }

    impl Probe {
        pub(super) fn new(e: &Engine) -> Result<Self, String> {
            let make = || -> WinResult<Self> {
                if owner(e.destination)?.0 != std::process::id() {
                    return Err(error(0x80070005));
                }
                let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
                // SAFETY: explicitly limited to the owned synthetic output HWND.
                let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(e.destination)? };
                let capture = Capture::start(
                    &e.pipeline.device,
                    &item,
                    item.Size()?,
                    Arc::new(Signals::default()),
                )?;
                Ok(Self {
                    capture,
                    _item: item,
                })
            };
            make().map_err(reason)
        }
        pub(super) fn handles(&self, e: &Engine) -> (usize, usize) {
            (
                e.pipeline.device.as_raw() as usize,
                e.pipeline.chain.as_ref().unwrap().as_raw() as usize,
            )
        }
        pub(super) fn colors(&self, e: &Engine, color: u32) -> Result<Option<(bool, u32)>, String> {
            let inspect = || -> WinResult<Option<(bool, u32)>> {
                let Some(frame) = self.capture.newest()? else {
                    return Ok(None);
                };
                // SAFETY: exclusively use the test window's client area. Copy to
                // an owned staging texture before returning the WGC pool frame.
                unsafe {
                    let size = frame.ContentSize()?;
                    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
                    let src: ID3D11Texture2D = access.GetInterface()?;
                    let mut d = D3D11_TEXTURE2D_DESC::default();
                    src.GetDesc(&mut d);
                    if size.Width != d.Width as i32 || size.Height != d.Height as i32 {
                        return Err(error(0x8007000d));
                    }
                    d.Usage = D3D11_USAGE_STAGING;
                    d.BindFlags = 0;
                    d.MiscFlags = 0;
                    d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                    let mut stage = None;
                    e.pipeline
                        .device
                        .CreateTexture2D(&d, None, Some(&mut stage))?;
                    let stage = stage.ok_or_else(|| error(0x80004005))?;
                    let gpu = &e.pipeline.gpu;
                    gpu.CopyResource(&stage, &src);
                    drop(src);
                    drop(access);
                    frame.Close()?;
                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    gpu.Map(&stage, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                    let pixel = |x: u32, y: u32| {
                        let p = mapped
                            .pData
                            .cast::<u8>()
                            .add((y * mapped.RowPitch + x * 4) as usize);
                        p.cast::<u32>().read_unaligned() & 0xffffff
                    };
                    let found = if matches!(color, RED | GREEN | BLUE) {
                        // RED fills the output, portrait GREEN and BLUE have sidebars.
                        pixel(d.Width / 2, d.Height / 2) == color
                            && pixel(d.Width / 5, d.Height / 2)
                                == if color == RED { RED } else { 0 }
                    } else if color == EDGE {
                        // Known synthetic 256x128 frame, white rectangle begins
                        // at x=32. Enlarged 400x200, the edge falls at x=50.
                        d.Width == 400 && d.Height == 200
                    } else if color == BLACK_FRAME {
                        (5..d.Height - 5).all(|y| (5..d.Width - 5).all(|x| pixel(x, y) == 0))
                    } else if color == 0 {
                        // SS_BLACKRECT uses the system's window-frame colour.
                        // Its exact RGB depends on the user's active theme.
                        pixel(30, 30) != pixel(d.Width / 2, d.Height / 2)
                    } else if color == 0xffffff {
                        // Zoomed white patch, dark immediately beyond all four
                        // sides. Inspect edges too, allowing only the laser at
                        // the centre and DWM's rounded outer window corners.
                        let pad = if e.size() == (64, 64) {
                            d.Width.saturating_sub(d.Height) / 2
                        } else {
                            0
                        };
                        (0..d.Height).all(|y| {
                            (0..d.Width).all(|x| {
                                let dx = x.abs_diff(d.Width / 2);
                                let dy = y.abs_diff(d.Height / 2);
                                if (dx <= 25 && dy <= 25)
                                    || (dx + 12 > d.Width / 2 && dy + 12 > d.Height / 2)
                                {
                                    return true;
                                }
                                // A square crop on this wide output must keep
                                // black bars on both sides, never stretch.
                                if !(pad..d.Width - pad).contains(&x) {
                                    return pixel(x, y) & 0xf8f8f8 == 0;
                                }
                                pixel(x, y) & 0xf8f8f8 == 0xf8f8f8
                            })
                        })
                    } else {
                        // A uniformly painted source must fill both sides of the
                        // image. Avoid bars at the edges and the pointer in the middle.
                        [1, 2].into_iter().all(|i| {
                            let value = pixel(d.Width * i / 3, d.Height / 2);
                            [0, 8, 16].into_iter().all(|n: u32| {
                                ((value >> n) & 255).abs_diff((color >> n) & 255) <= 6
                            })
                        })
                    };
                    let center = if color == EDGE && found {
                        let blue = |x| pixel(x, 100) & 255;
                        // A 256 px source centred inside 400 px has a 72 px
                        // margin, then 32 px to the white edge at native size.
                        let edge = if e.pipeline.pixel_match { 104 } else { 50 };
                        let range = blue(edge - 10).abs_diff(blue(edge + 10));
                        // Adjacent-column contrast in thousandths, normalized
                        // by the system theme's two solid patch colours.
                        if range >= 32 {
                            blue(edge - 1).abs_diff(blue(edge)) * 1000 / range
                        } else {
                            0
                        }
                    } else {
                        pixel(d.Width / 2, d.Height / 2)
                    };
                    gpu.Unmap(&stage, 0);
                    Ok(Some((found, center)))
                }
            };
            inspect().map_err(reason)
        }
    }

    mod render_tests {
        use super::*;

        fn texture(width: u32, height: u32) -> D3D11_TEXTURE2D_DESC {
            D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                MipLevels: 1,
                ArraySize: 1,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            }
        }
        #[test]
        fn only_whole_window_sync_can_drop_old_pool_textures() {
            let mut desc = texture(1224, 733);
            let current = (1160, 697);
            assert!(frame_ready(current, current, &desc, false).is_err());
            assert!(!frame_ready(current, current, &desc, true).unwrap());
            desc.Width = 1024;
            assert!(!frame_ready(current, current, &desc, true).unwrap());
            desc.Width = 1160;
            desc.Height = 697;
            assert!(frame_ready(current, current, &desc, true).unwrap());
            assert!(frame_ready(current, current, &desc, false).unwrap());
            desc.Format = DXGI_FORMAT_UNKNOWN;
            desc.Width = 1224;
            assert!(frame_ready(current, current, &desc, true).is_err());
        }

        #[test]
        fn matched_output_does_not_resample_a_smaller_window() {
            let (rect, scale, filter) = draw_plan((1920, 1200), (1280, 720), true);
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (320., 240., 1600., 960.)
            );
            assert_eq!(scale, 1.);
            assert_eq!(filter, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
        }

        #[test]
        fn large_display_preserves_aspect_and_uses_cubic_for_upscaling() {
            let (rect, _, filter) = draw_plan((2560, 1440), (1920, 1200), false);
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (128., 0., 2432., 1440.)
            );
            assert_eq!(filter, D2D1_INTERPOLATION_MODE_CUBIC);
        }

        #[test]
        fn exact_pixels_have_no_half_pixel_offset_or_interpolation() {
            let (rect, _, filter) = draw_plan((1921, 1080), (1920, 1080), false);
            assert_eq!(rect.left.fract(), 0.);
            assert_eq!(rect.right - rect.left, 1920.);
            assert_eq!(filter, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
            let (_, _, preview) = draw_plan((480, 270), (1920, 1080), false);
            assert_eq!(preview, D2D1_INTERPOLATION_MODE_LINEAR);
        }

        #[test]
        fn a_matching_texture_cannot_override_a_changed_capture_size() {
            let desc = texture(1160, 697);
            for mirror in [false, true] {
                assert!(frame_ready((1224, 733), (1160, 697), &desc, mirror).is_err());
            }
        }

        #[test]
        fn reject_unexpected_texture_layouts_before_copying_pixels() {
            let size = (640, 480);
            let mut array = texture(640, 480);
            array.ArraySize = 2;
            let mut multisampled = texture(640, 480);
            multisampled.SampleDesc.Count = 4;
            let mut mipmapped = texture(640, 480);
            mipmapped.MipLevels = 2;
            for desc in [array, multisampled, mipmapped] {
                for mirror in [false, true] {
                    assert!(frame_ready(size, size, &desc, mirror).is_err());
                }
            }
        }

        #[test]
        fn matched_output_still_fits_oversized_portrait_windows() {
            let (rect, scale, filter) = draw_plan((1920, 1080), (1440, 2160), true);
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (600., 0., 1320., 1080.)
            );
            assert_eq!(scale, 0.5);
            assert_eq!(filter, D2D1_INTERPOLATION_MODE_LINEAR);
        }

        #[test]
        fn odd_padding_on_a_portrait_display_keeps_native_pixel_boundaries() {
            let (rect, scale, filter) = draw_plan((1081, 1921), (960, 540), true);
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (60., 690., 1020., 1230.)
            );
            assert_eq!(scale, 1.);
            assert_eq!(filter, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
        }
    }
}

struct Owned(HWND);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: only windows created on this thread are wrapped.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: only dispatch messages on this test thread.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    std::thread::sleep(Duration::from_millis(8));
}

fn edge_contrast(e: &engine::Engine) -> Result<u32, String> {
    // Observe only a fresh probe, so a previous presentation cannot be
    // counted again after swapping the interpolation mode.
    for _ in 0..4 {
        pump();
    }
    let probe = engine::Probe::new(e)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        pump();
        if let Some((true, contrast)) = probe.colors(e, EDGE)? {
            return Ok(contrast);
        }
    }
    Err("Synthetic edge was not observed".into())
}

fn surface(
    parent: Option<HWND>,
    [x, y, w, h]: [i32; 4],
    style: WINDOW_STYLE,
    extra: WINDOW_EX_STYLE,
) -> Result<Owned, String> {
    // SAFETY: only owned test windows are passed as parents.
    unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | extra,
            w!("STATIC"),
            PCWSTR::null(),
            style | WS_VISIBLE,
            x,
            y,
            w,
            h,
            parent,
            None,
            None,
            None,
        )
        .map(Owned)
        .map_err(|e| e.to_string())
    }
}

fn popup(bounds: [i32; 4], extra: WINDOW_EX_STYLE) -> Result<Owned, String> {
    surface(None, bounds, WS_POPUP, extra)
}

fn crop_check() -> Result<(), String> {
    // STATIC paints the entire parent dark (SS_BLACKRECT) and one child
    // white (SS_WHITERECT). These windows have no non-client frame.
    let src = surface(
        None,
        [12, 52, 256, 128],
        WS_POPUP | WINDOW_STYLE(4),
        WINDOW_EX_STYLE::default(),
    )?;
    let patch = surface(
        Some(src.0),
        [32, 16, 128, 64],
        WS_CHILD | WINDOW_STYLE(6),
        WINDOW_EX_STYLE::default(),
    )?;
    let dst = popup([12, 218, 400, 200], WINDOW_EX_STYLE::default())?;
    for _ in 0..8 {
        pump();
    }
    let mut e = engine::Engine::new(src.0.0 as isize, dst.0.0 as isize)?;
    let crop = Some([0.125, 0.125, 0.625, 0.625]);
    for invalid in [
        [f32::NAN, 0., 1., 1.],
        [-0.01, 0., 1., 1.],
        [0., 0., 1., 1.01],
        [0.75, 0., 0.25, 1.],
        [0., 0., 1., 0.001],
    ] {
        assert!(e.set_crop(Some(invalid)).is_err());
    }
    e.set_crop(crop)?;
    assert!(e.restart_capture().is_err());
    assert!(e.tick_mirror().is_err());
    assert!(e.repaint().is_err());
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, 0xffffff, None)?;
    assert_eq!(e.dimensions(), (256, 128));
    assert_eq!(e.size(), (128, 64));

    // Change the selection on an already rendered, motionless preview.
    e.set_crop(Some([0.125, 0.125, 0.375, 0.625]))?;
    confirm(&mut e, &probe, 0xffffff, None)?;
    assert_eq!(e.size(), (64, 64));
    e.set_crop(None)?;
    confirm(&mut e, &probe, 0, None)?;
    assert_eq!(e.size(), (256, 128));
    let cubic = edge_contrast(&e)?;
    engine::linear_reference(&e)?;
    let linear = edge_contrast(&e)?;
    println!("Synthetic edge contrast /1000, cubic={cubic} linear={linear}");
    assert!(cubic > linear + 15, "Cubic filter did not sharpen the edge");
    e.set_pixel_match(true);
    e.repaint()?;
    let native = edge_contrast(&e)?;
    assert_eq!(native, 1000, "expected a single aligned pixel transition");
    println!("PASS matching keeps native detail, edge contrast {native}/1000");
    e.set_pixel_match(false);
    e.set_crop(crop)?;
    assert_eq!(e.size(), (0, 0));
    assert!(e.repaint().is_err(), "Uncropped frame was publishable");
    confirm(&mut e, &probe, 0xffffff, None)?;
    println!("PASS invalid bounds, letterboxing, whole-window reset, stale-frame rejection");
    e.set_pointer(Some((0.375, 0.375)));
    confirm(&mut e, &probe, 0xffffff, Some(0xff142e))?;
    e.set_pointer(Some((0.85, 0.375)));
    confirm(&mut e, &probe, 0xffffff, None)?;
    e.stop_capture();
    drop(probe);
    assert!(
        e.set_crop(None).is_err(),
        "Frozen crop unexpectedly widened"
    );
    // SAFETY: remove white from our synthetic source while frozen, and force
    // a real redraw to a different-sized synthetic destination.
    unsafe {
        let _ = ShowWindow(patch.0, SW_HIDE);
        SetWindowPos(dst.0, None, 12, 218, 360, 180, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    e.repaint()?;
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, 0xffffff, None)?;
    println!("PASS isolated crop, edges, pointer, freeze");
    drop(probe);
    drop(e);
    // SAFETY: reopen on our own pair, with a crop that would still fit even
    // if an incorrect implementation ignored the full source size change.
    unsafe {
        let _ = ShowWindow(patch.0, SW_SHOWNOACTIVATE);
    }
    let mut e = engine::Engine::new(src.0.0 as isize, dst.0.0 as isize)?;
    e.set_crop(crop)?;
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, 0xffffff, None)?;
    reject_resize(&mut e, src.0, 272, 144)
}

fn confirm(
    e: &mut engine::Engine,
    probe: &engine::Probe,
    expected: u32,
    pointer: Option<u32>,
) -> Result<(), String> {
    let started = Instant::now();
    let mut last = None;
    while started.elapsed() < Duration::from_secs(4) {
        pump();
        e.tick()?;
        if e.size() == (0, 0) {
            continue;
        }
        if let Some((found, center)) = probe.colors(e, expected)? {
            last = Some((found, center));
            let matches = |rgb: u32| {
                [0, 8, 16]
                    .into_iter()
                    .all(|n: u32| ((center >> n) & 255).abs_diff((rgb >> n) & 255) <= 6)
            };
            let good = pointer.map_or_else(|| !matches(0xff142e) && !matches(0x126bf8), matches);
            if found && good {
                println!(
                    "PASS color {expected:06x} pointer={} center={center:06x}",
                    pointer.is_some()
                );
                return Ok(());
            }
        }
    }
    Err(format!(
        "No expected {expected:06x}, pointer {pointer:?}, last result {last:?}"
    ))
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const std::ffi::c_void, flags: u32) -> i32;
    fn CoUninitialize();
}

struct UiApartment;
impl Drop for UiApartment {
    fn drop(&mut self) {
        // SAFETY: dropped on the UI thread after all owned windows and engines.
        unsafe { CoUninitialize() }
    }
}

fn reveal_when_ready(e: &mut engine::Engine, dst: &Owned) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(4);
    while !e.tick()? {
        if Instant::now() >= deadline {
            return Err("Hidden output did not accept a frame".into());
        }
        pump();
    }
    unsafe {
        let _ = ShowWindow(dst.0, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

fn resume_mirror(
    e: &mut engine::Engine,
    src: &Owned,
    dst: &Owned,
    paint: &mut engine::Solid,
) -> Result<(), String> {
    // SAFETY: manipulate only the two synthetic STATIC windows we own.
    unsafe {
        let _ = ShowWindow(src.0, SW_SHOWMINNOACTIVE);
        assert!(IsIconic(src.0).as_bool());
        SetWindowPos(dst.0, None, 12, 320, 384, 216, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    e.stop_capture();
    assert!(!e.tick_mirror()?);
    assert!(e.restart_capture().is_err(), "Minimized source restarted");
    let probe = engine::Probe::new(e)?;
    let start = Instant::now();
    loop {
        pump();
        assert!(!e.tick_mirror()?);
        if let Some((true, _)) = probe.colors(e, RED)? {
            break;
        }
        if start.elapsed() > Duration::from_secs(3) {
            return Err("Missing held frame while minimized".into());
        }
    }
    println!("PASS minimized source retains red frame after output resize");
    drop(probe);
    unsafe {
        let _ = ShowWindow(src.0, SW_SHOWNOACTIVATE);
        SetWindowPos(dst.0, None, 12, 320, 400, 225, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    paint.paint(src.0, 0x884400)?;
    let probe = engine::Probe::new(e)?;
    // Restoration alone must not restart a deliberately frozen mirror.
    for _ in 0..5 {
        pump();
        assert!(!e.tick_mirror()?);
    }
    e.restart_capture()?;
    assert_eq!(e.size(), (400, 225));
    let wait_for = |e: &mut engine::Engine, rgb, size| -> Result<(), String> {
        let start = Instant::now();
        let mut fresh = false;
        while start.elapsed() < Duration::from_secs(4) {
            pump();
            fresh |= e.tick_mirror()?;
            if fresh
                && e.size() == size
                && let Some((true, actual)) = probe.colors(e, rgb)?
                && actual == rgb
            {
                return Ok(());
            }
        }
        Err(format!(
            "Missing new {rgb:06x} frame at {size:?}, actual {:?} last, {:?} expected, fresh={fresh}",
            e.size(),
            e.dimensions()
        ))
    };
    wait_for(e, 0x884400, (400, 225))?;
    println!("PASS restored source presents a fresh frame, manual freeze never auto-resumes");
    // Test shrink, then enlarge past the pool bounds. Only complete new
    // frames may replace the old front. Portrait output also needs bars.
    for (w, h, rgb) in [(200, 250, GREEN), (400, 225, RED)] {
        // SAFETY: src is our own synthetic STATIC window.
        unsafe {
            SetWindowPos(src.0, None, 12, 52, w, h, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
        }
        paint.paint(src.0, rgb)?;
        wait_for(e, rgb, (w, h))?;
    }
    println!("PASS live mirror shrink and enlarge with complete frame and letterbox");
    Ok(())
}

fn switch_check(layered: bool) -> Result<(), String> {
    let first = popup([12, 52, 400, 225], WINDOW_EX_STYLE::default())?;
    let second = popup([432, 52, 200, 250], WINDOW_EX_STYLE::default())?;
    let dst = popup(
        [12, 320, 400, 225],
        if layered {
            WS_EX_LAYERED | WS_EX_TRANSPARENT
        } else {
            WINDOW_EX_STYLE::default()
        },
    )?;
    let mut a = engine::Solid::new()?;
    let mut b = engine::Solid::new()?;
    a.paint(first.0, RED)?;
    b.paint(second.0, GREEN)?;

    if layered {
        unsafe {
            SetLayeredWindowAttributes(
                dst.0,
                windows::Win32::Foundation::COLORREF(0),
                255,
                LWA_ALPHA,
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for _ in 0..8 {
        pump();
    }
    let hwnd = dst.0.0 as isize;
    // The audience is hidden during its first submission.
    unsafe {
        let _ = ShowWindow(dst.0, SW_HIDE);
    }
    let mut e = engine::Engine::new(first.0.0 as isize, hwnd)?;
    reveal_when_ready(&mut e, &dst)?;
    println!("PASS hidden first submission");
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, RED, None)?;
    engine::check_idle(&mut e)?;
    drop(probe);
    if !layered {
        resume_mirror(&mut e, &first, &dst, &mut a)?;
    }
    let probe = engine::Probe::new(&e)?;
    let snapshot = probe.handles(&e);
    let old = e.size();
    e.suspend();
    drop(a);
    drop(first);
    e.repaint()?;
    assert!(!e.tick()?);
    confirm(&mut e, &probe, RED, None)?;
    assert!(e.switch_source(0).is_err());
    assert!(e.switch_source(hwnd).is_err());
    e.repaint()?;
    assert_eq!(e.size(), old);
    e.switch_source(second.0.0 as isize)?;
    assert_eq!(e.size(), old);
    assert_ne!(e.dimensions(), old);
    e.repaint()?;
    assert_eq!(e.size(), old);
    let deadline = Instant::now() + Duration::from_secs(4);
    while !engine::queue_candidate(&mut e)? {
        if Instant::now() >= deadline {
            return Err("No candidate".into());
        }
        pump();
    }
    engine::check_failed_present(&mut e);
    // Lose a candidate before its first frame. The output must remain the first source.
    unsafe {
        let _ = ShowWindow(second.0, SW_HIDE);
    }
    assert!(e.tick().is_err());
    e.suspend();
    e.repaint()?;
    confirm(&mut e, &probe, RED, None)?;
    unsafe {
        let _ = ShowWindow(second.0, SW_SHOWNOACTIVATE);
    }
    for _ in 0..5 {
        pump();
    }
    e.switch_source(second.0.0 as isize)?;
    let deadline = Instant::now() + Duration::from_secs(4);
    while !engine::queue_candidate(&mut e)? {
        if Instant::now() >= deadline {
            return Err("No candidate".into());
        }
        pump();
    }
    e.repaint()?;
    assert_eq!(e.size(), old);
    loop {
        pump();
        if let Some((true, RED)) = probe.colors(&e, RED)? {
            break;
        }
        if Instant::now() >= deadline {
            return Err("Repaint lost previous dimensions or pixels".into());
        }
    }
    while !e.tick()? {
        assert_eq!(e.size(), old);
        if Instant::now() >= deadline {
            return Err("No second frame".into());
        }
        pump();
    }
    assert_eq!(e.size(), e.dimensions());
    assert_ne!(e.size(), old);
    confirm(&mut e, &probe, GREEN, None)?;
    // A second frame cannot reuse the previous source's differently sized spare.
    b.paint(second.0, BLUE)?;
    confirm(&mut e, &probe, BLUE, None)?;
    b.paint(second.0, GREEN)?;
    confirm(&mut e, &probe, GREEN, None)?;
    assert_eq!(probe.handles(&e), snapshot);
    e.black()?;
    assert_eq!(e.size(), (0, 0));
    assert!(e.repaint().is_err());
    let deadline = Instant::now() + Duration::from_secs(3);
    while !matches!(probe.colors(&e, BLACK_FRAME)?, Some((true, 0))) {
        if Instant::now() >= deadline {
            return Err("Blackout did not clear".into());
        }
        pump();
    }
    drop(probe);
    unsafe {
        let _ = ShowWindow(dst.0, SW_HIDE);
    }
    e.black()?;
    b.paint(second.0, BLUE)?;
    e.switch_source(second.0.0 as isize)?;
    reveal_when_ready(&mut e, &dst)?;
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, BLUE, None)?;
    assert_eq!(probe.handles(&e), snapshot);
    println!(
        "PASS persistent output (layered={layered}), old source closed, failed swap, suspend, black, reopen"
    );
    Ok(())
}

/// Keep all three passes on one UI thread and one COM apartment. Tearing down
/// and recreating the apartment between WGC sessions can crash the next capture.
#[test]
#[ignore = "requires an unlocked Windows desktop and Graphics Capture"]
fn render_paths() -> Result<(), String> {
    // SAFETY: only synthetic windows are created and observed by these probes.
    unsafe {
        SetProcessDpiAwarenessContext(-4);
        if CoInitializeEx(std::ptr::null(), 2) < 0 {
            return Err("STA unavailable".into());
        }
    }
    let _apartment = UiApartment;
    capture_check().map_err(|e| format!("crop and capture: {e}"))?;
    switch_check(true).map_err(|e| format!("layered output: {e}"))?;
    switch_check(false).map_err(|e| format!("mirror output: {e}"))
}

fn capture_check() -> Result<(), String> {
    crop_check()?;
    // Use the same solid-color swap chain as the window-switch tests.
    const INITIAL: u32 = 0x125851;
    const LIVE: u32 = 0x263f74;
    const AFTER_FREEZE: u32 = 0x8d432b;
    let src = popup([12, 52, 480, 320], WINDOW_EX_STYLE::default())?;
    let dst = popup([12, 387, 400, 280], WINDOW_EX_STYLE::default())?;
    let mut paint = engine::Solid::new()?;
    paint.paint(src.0, INITIAL)?;
    for _ in 0..8 {
        pump();
    }
    let begin = Instant::now();
    let mut e = engine::Engine::new(src.0.0 as isize, dst.0.0 as isize)?;
    let ready = begin.elapsed();
    while e.size() == (0, 0) && begin.elapsed() < Duration::from_secs(6) {
        pump();
        e.tick()?;
    }
    if e.size() == (0, 0) {
        return Err("WGC first frame timeout".into());
    }
    println!(
        "device {ready:?}, first present {:?}, frame {:?}",
        begin.elapsed(),
        e.size()
    );
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, INITIAL, None)?;
    drop(probe);
    // Match the real private preview → public HWND hand-off, but never cover
    // a monitor. Confirm that a hidden resize retains the approved frame.
    unsafe {
        let _ = ShowWindow(dst.0, SW_HIDE);
        SetWindowPos(dst.0, None, 12, 387, 440, 260, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    e.repaint()?;
    unsafe {
        let _ = ShowWindow(dst.0, SW_SHOWNOACTIVATE);
    }
    let probe = engine::Probe::new(&e)?;
    confirm(&mut e, &probe, INITIAL, None)?;
    println!("PASS hidden preview hand-off");
    e.set_pointer(Some((0.5, 0.5)));
    confirm(&mut e, &probe, INITIAL, Some(0xff142e))?;
    e.set_pen(0x126bf8, true);
    e.flash_pointer();
    confirm(&mut e, &probe, INITIAL, Some(0x126bf8))?;
    e.set_pointer(None);
    paint.paint(src.0, LIVE)?;
    confirm(&mut e, &probe, LIVE, None)?;
    e.stop_capture();
    // A new source color must remain private until capture resumes.
    paint.paint(src.0, AFTER_FREEZE)?;
    e.repaint()?;
    confirm(&mut e, &probe, LIVE, None)?;
    drop(probe);
    // SAFETY: exercise swapchain recreation only on our test surface.
    unsafe {
        SetWindowPos(dst.0, None, 12, 387, 380, 240, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    e.repaint()?;
    let resized = engine::Probe::new(&e)?;
    confirm(&mut e, &resized, LIVE, None)?;
    drop(resized);
    // SAFETY: hide our synthetic source. Even frozen output must be invalidated.
    unsafe {
        let _ = ShowWindow(src.0, SW_HIDE);
    }
    if e.tick().is_ok() || e.tick_mirror().is_ok() || e.restart_capture().is_ok() {
        return Err("Hidden source still eligible".into());
    }
    println!("PASS freeze, resize, invalidation");
    drop(e);
    if engine::Engine::new(src.0.0 as isize, dst.0.0 as isize).is_ok() {
        return Err("Hidden source accepted".into());
    }
    // SAFETY: re-open on the same owned pair. The color prepared during
    // freeze must be the first live content now.
    unsafe {
        let _ = ShowWindow(src.0, SW_SHOWNOACTIVATE);
    }
    for _ in 0..8 {
        pump();
    }
    let mut e = engine::Engine::new(src.0.0 as isize, dst.0.0 as isize)?;
    let reopened = engine::Probe::new(&e)?;
    confirm(&mut e, &reopened, AFTER_FREEZE, None)?;
    drop(reopened);
    reject_resize(&mut e, src.0, 440, 300)
}

fn reject_resize(e: &mut engine::Engine, src: HWND, w: i32, h: i32) -> Result<(), String> {
    // SAFETY: changing only the synthetic source invalidates its frame pool.
    unsafe {
        SetWindowPos(src, None, 12, 52, w, h, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    let timeout = Instant::now();
    while timeout.elapsed() < Duration::from_secs(3) {
        pump();
        if let Err(why) = e.tick() {
            if why.contains("8007000D") {
                println!("PASS reopen, source size rejection");
                return Ok(());
            }
            return Err(why);
        }
    }
    Err("Missing source size invalidation".into())
}
