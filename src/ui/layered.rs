//! Per-pixel alpha surfaces for the launcher and passive drag controls.
//! The hit test geometry stays in physical content coordinates, independent
//! of the extra pixels around the window used for the drop shadow.
use crate::platform::win::{CreateCompatibleDC, DeleteDC, DeleteObject, H, R, SelectObject};
use std::ptr::null_mut;

fn margin(radius: i32) -> i32 {
    (radius.saturating_mul(3) / 4).clamp(6, 24)
}
#[cfg(test)]
pub fn outer([l, t, r, b]: R, radius: i32) -> R {
    let p = margin(radius);
    [
        l.saturating_sub(p),
        t.saturating_sub(p),
        r.saturating_add(p),
        b.saturating_add(p),
    ]
}

#[link(name = "user32")]
unsafe extern "system" {
    fn UpdateLayeredWindow(
        hwnd: H,
        dst: H,
        pos: *const [i32; 2],
        size: *const [i32; 2],
        dc: H,
        src: *const [i32; 2],
        key: u32,
        blend: *const [u8; 4],
        flags: u32,
    ) -> i32;
    fn GetWindowThreadProcessId(hwnd: H, pid: *mut u32) -> u32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBSection(
        dc: H,
        info: *const [u32; 11],
        usage: u32,
        data: *mut *mut u32,
        file: H,
        offset: u32,
    ) -> H;
    fn SetViewportOrgEx(dc: H, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    fn GdiFlush() -> i32;
}

struct Buffer {
    dc: H,
    bitmap: H,
    original: H,
}
impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: The DC is private to this frame. Delete the DC before
        // releasing its bitmap, including on early return and panics.
        unsafe {
            if self.original != 0 && self.original != -1 {
                SelectObject(self.dc, self.original);
            }
            DeleteDC(self.dc);
            if self.bitmap != 0 {
                DeleteObject(self.bitmap);
            }
        }
    }
}

/// Rasterize the opaque content once. GDI's viewport keeps the drawing
/// callback in local coordinates; the compositor alone handles the margins.
pub fn present(hwnd: H, rect: R, radius: i32, draw: impl FnOnce(H)) -> bool {
    submit(hwnd, rect, margin(radius), draw, |pixels, w, h| {
        composite(pixels, w, h, radius)
    })
}

/// The icon supplies its own coverage. The drag panel's rounded-rectangle
/// compositor would make its transparent corners opaque.
pub fn present_pin(hwnd: H, rect: R, loan: bool, edge: Option<u8>) -> bool {
    let [l, t, r, b] = rect;
    let Some(side) = r.checked_sub(l) else {
        return false;
    };
    if !(1..=512).contains(&side) || b.checked_sub(t) != Some(side) {
        return false;
    }
    submit(
        hwnd,
        rect,
        0,
        |_| {},
        |pixels, w, _| crate::ui::pin_art::raster(pixels, w as usize, loan, edge),
    )
}

fn submit(
    hwnd: H,
    rect: R,
    pad: i32,
    draw: impl FnOnce(H),
    finish: impl FnOnce(&mut [u32], i32, i32),
) -> bool {
    let [l, t, r, b] = rect;
    let (Some(w), Some(h)) = (r.checked_sub(l), b.checked_sub(t)) else {
        return false;
    };
    // Gates and maps are small, even with 800% display scaling. Bound both
    // axes before multiplying them or handing a byte count to GDI.
    if hwnd == 0
        || !(1..=4096).contains(&w)
        || !(1..=4096).contains(&h)
        || l < i32::MIN + pad
        || t < i32::MIN + pad
        || r > i32::MAX - pad
        || b > i32::MAX - pad
    {
        return false;
    }
    let (x, y) = (l - pad, t - pad);
    let (cols, rows) = (w + 2 * pad, h + 2 * pad);
    // SAFETY: All arguments live for this call. This is a top-down 32bpp
    // BI_RGB DIB, one plane, with no palette or row padding.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid != std::process::id() {
            return false;
        }
        let dc = CreateCompatibleDC(0);
        if dc == 0 {
            return false;
        }
        let mut buf = Buffer {
            dc,
            bitmap: 0,
            original: 0,
        };
        let info = [
            40,
            cols as u32,
            (-rows) as u32,
            (32 << 16) | 1,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let mut bits = null_mut();
        buf.bitmap = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
        if buf.bitmap == 0 || bits.is_null() {
            return false;
        }
        buf.original = SelectObject(dc, buf.bitmap);
        if buf.original == 0
            || buf.original == -1
            || SetViewportOrgEx(dc, pad, pad, null_mut()) == 0
        {
            return false;
        }
        let len = (cols * rows) as usize;
        // Callers may paint only part of the content. Never publish
        // uninitialized scanlines, even on a partial drawing failure.
        bits.write_bytes(0, len);
        draw(dc);
        if SetViewportOrgEx(dc, 0, 0, null_mut()) == 0 || GdiFlush() == 0 {
            return false;
        }
        // GDI has finished writing. No Rust borrow survives the next call.
        finish(std::slice::from_raw_parts_mut(bits, len), w, h);
        // ULW_ALPHA with AC_SRC_OVER, full opacity and AC_SRC_ALPHA.
        UpdateLayeredWindow(
            hwnd,
            0,
            &[x, y],
            &[cols, rows],
            dc,
            &[0, 0],
            0,
            &[0, 0, 255, 1],
            2,
        ) != 0
    }
}

// Signed distance to a rounded corner given distances to its tangent lines.
#[inline]
fn distance(dx: f32, dy: f32, r: f32) -> f32 {
    if dx <= 0. || dy <= 0. {
        dx.max(dy) - r
    } else {
        (dx * dx + dy * dy).sqrt() - r
    }
}
fn composite(pixels: &mut [u32], w: i32, h: i32, radius: i32) {
    let pad = margin(radius);
    let rad = radius.clamp(0, w.min(h) / 2);
    let width = w + 2 * pad;
    let height = h + 2 * pad;
    let u = pad as f32;
    let r = rad as f32;
    for (y, row) in pixels.chunks_exact_mut(width as usize).enumerate() {
        let y = y as i32;
        let dy = pad + rad - y.min(height - 1 - y);
        // Cover the center pixel of odd-width shadow rows too. It is
        // fully outside the body, so the two mirrored writes are identical.
        let edge = if dy > rad {
            (width + 1) / 2
        } else if dy > 0 {
            pad + rad
        } else {
            pad
        };
        if dy <= rad {
            // Body: identical color, one linear alpha pass. Only the border
            // and shadow need floating-point distance evaluation.
            for p in &mut row[edge as usize..(width - edge) as usize] {
                *p |= 0xff000000;
            }
        }
        let dy = dy as f32 - 0.5;
        let shade_y = y as f32 - u * 0.17;
        let sy = (pad + rad) as f32 - shade_y.min((height - 1) as f32 - shade_y) - 0.5;
        for i in 0..edge {
            let dx = (pad + rad - i) as f32 - 0.5;
            let alpha = ((0.5 - distance(dx, dy, r)).clamp(0., 1.) * 255.).round() as u32;
            let spread = (1. - distance(dx, sy, r).max(0.) / (u * 0.81)).max(0.);
            let shade = (spread * spread * 62.).round() as u32;
            let behind = shade * (255 - alpha) / 255;
            let base = (alpha + behind) << 24
                | (behind * 16 / 255) << 16
                | (behind * 30 / 255) << 8
                | (behind * 64 / 255);
            for x in [i, width - i - 1] {
                let p = &mut row[x as usize];
                let c = *p;
                *p = if alpha == 255 {
                    c | 0xff000000
                } else if alpha == 0 {
                    base
                } else {
                    let channel = |v: u32| ((v & 255) * alpha + 127) / 255;
                    base + (channel(c >> 16) << 16) + (channel(c >> 8) << 8) + channel(c)
                };
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shadow_bounds_use_physical_pixels_even_at_negative_origins() {
        assert_eq!(outer([-990, -20, -890, 20], 20), [-1005, -35, -875, 35]);
        assert_eq!(outer([1, 1, 41, 31], 1), [-5, -5, 47, 37]);
    }
    #[test]
    fn antialias_preserves_the_center_and_premultiplies_edges() {
        let mut px = vec![0x00f06a2d; 130 * 70];
        composite(&mut px, 100, 40, 20);
        assert_eq!(px[35 * 130 + 65], 0xfff06a2d);
        assert_eq!(px[0], 0);
        assert!(px[56 * 130 + 65] >> 24 > 0);
        assert!(px[56 * 130 + 65] >> 24 > px[13 * 130 + 65] >> 24);
        assert!(px.iter().any(|p| (90..240).contains(&(p >> 24))));
        assert!(
            px.iter()
                .all(|p| [0, 8, 16].iter().all(|&k| ((p >> k) & 255) <= p >> 24))
        );
    }
    #[test]
    fn rejects_invalid_target_before_drawing() {
        assert!(!present(0, [0, 0, 100, 40], 20, |_| panic!(
            "invalid target"
        )));
    }
    #[test]
    #[ignore = "Updates an invisible layered window owned by the test thread"]
    fn layered_update_preserves_visibility_focus_and_position() {
        use crate::platform::win::*;
        let fg = unsafe { GetForegroundWindow() };
        let rect = [100, 100, 208, 142];
        let h = create("STATIC", "", 0x80000000, 0x080800a0, rect, 0);
        assert_ne!(h, 0);
        struct DropWindow(H);
        impl Drop for DropWindow {
            fn drop(&mut self) {
                destroy(self.0)
            }
        }
        let _guard = DropWindow(h);
        assert!(!present(h, [0, 0, 0, 42], 20, |_| panic!("empty size")));
        assert!(!present(h, [i32::MIN, 0, i32::MAX, 42], 20, |_| panic!(
            "overflow"
        )));
        assert!(present(h, rect, 20, |dc| unsafe {
            assert_ne!(FillRect(dc, &[0, 0, 108, 42], GetStockObject(0)), 0);
        }));
        assert_eq!(winrect(h), outer(rect, 20));
        assert!(!viewable(h));
        assert_ne!(unsafe { GetForegroundWindow() }, h);
        assert_ne!(fg, h);
    }
}
