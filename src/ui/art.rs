//! Shared visual controls, measured in logical pixels.
use crate::platform::win::{H, R};
use crate::ui::draw::{BLUE, Canvas, WHITE, px};
use std::cell::RefCell;

/// Faces are painted inside the bezel, never across adjacent targets.
#[derive(Copy, Clone)]
pub enum Face<'a> {
    Window(H, u8),
    Target(&'a str, Option<u8>),
    Passive(&'a str),
    Pointer,
    Empty,
}

fn inset([l, t, r, b]: R, n: i32) -> R {
    [l + n, t + n, r - n, b - n]
}
fn mix(a: u32, b: u32, f: f32) -> u32 {
    let f = (f.clamp(0., 1.) * 256. + 0.5) as u32;
    let rb = 0xff00ff;
    ((((a & rb) * (256 - f) + (b & rb) * f) >> 8) & rb)
        | ((((a & 0xff00) * (256 - f) + (b & 0xff00) * f) >> 8) & 0xff00)
}
fn preview([l, t, r, b]: R, layout: u8) -> R {
    let (w, h) = (r - l, b - t);
    let m = (w.min(h) / 40).max(1);
    let (cx, cy) = (l + w / 2, t + h / 2);
    match layout {
        1 => [l + m, t + m, r - m, b - m],
        2 if h > w => [l + m, t + m, r - m, cy],
        3 if h > w => [l + m, cy, r - m, b - m],
        2 => [l + m, t + m, cx, b - m],
        3 => [cx, t + m, r - m, b - m],
        4 => [l + w / 3, t + 7 * h / 8, r - w / 3, b - m],
        _ => [l + w / 6, t + h / 6, r - w / 6, b - h / 6],
    }
}

// Original 360 x 200 vector design. Each row is a pair of connected cubic
// Bezier curves; the quadratic tails are expressed in cubic form.
const WAVES: [[f32; 14]; 5] = [
    [
        0., 94., 120., 122., 124., 25., 222., 47., 320., 69., 320., 25., 374., 5.,
    ],
    [
        0., 180., 54., 165., 83., 90., 177., 96., 271., 102., 288., -16., 383., 18.,
    ],
    [
        0., 142., 130., 34., 156., 215., 291., 74., 330.33, 40.67, 360.67, 32.67, 382., 50.,
    ],
    [
        0., 190., 138., 23., 200., 208., 380., 63., 380., 63., 380., 63., 380., 63.,
    ],
    [
        0., 200., 100., 120., 172., 200., 264., 143., 308.67, 111.67, 347.33, 109., 380., 135.,
    ],
];
fn wave(x: f32, curve: [f32; 14]) -> f32 {
    let p = if x <= curve[6] {
        &curve[..8]
    } else {
        &curve[6..]
    };
    let coord = |i: usize, t: f32| {
        let u = 1. - t;
        p[i] * u * u * u
            + 3. * p[i + 2] * u * u * t
            + 3. * p[i + 4] * u * t * t
            + p[i + 6] * t * t * t
    };
    // Every x coordinate is monotonic. Resolve one height per pixel column.
    let (mut a, mut b) = (0., 1.);
    for _ in 0..13 {
        let t = (a + b) * 0.5;
        if coord(0, t) < x { a = t } else { b = t }
    }
    coord(1, (a + b) * 0.5)
}
const GRADIENTS: [([usize; 3], f32, f32); 6] = [
    ([0, 1, 2], 0.8, 0.),
    ([7, 1, 2], 0.8, 5.),
    ([5, 6, 3], 0.28, 11.),
    ([7, 2, 3], 0.2, 37.),
    ([5, 4, 3], 0.1, 63.),
    ([1, 2, 3], 0.9, 116.),
];
fn wallpaper(w: i32, h: i32, primary: bool) -> Vec<u32> {
    let colors = if primary {
        [
            0xc5f3fc, 0x56cdeb, 0x197ac9, 0x144896, 0x2d8fe0, 0xc3f8ff, 0x00bfc8, 0x89f8f2,
        ]
    } else {
        [
            0x98dfff, 0x449dff, 0x3944dd, 0x16289d, 0x4c44ec, 0xb3b5ff, 0x1480fb, 0x75eaff,
        ]
    };
    let mut data = vec![0; (w * h) as usize];
    let aa = 200. / h as f32;
    for col in 0..w {
        let x = (col as f32 + 0.5) / w as f32;
        let sx = if primary { 1. - x } else { x };
        let borders = WAVES.map(|curve| wave(sx * 360., curve));
        let color = |i: usize, y: f32| {
            let ([a, b, c], dx, min_y) = GRADIENTS[i];
            let ratio = if i == 0 { x } else { sx };
            let f = (ratio * dx + (y - min_y) / (210. - min_y)) / (dx * dx + 1.);
            if f < 0.54 {
                mix(colors[a], colors[b], f / 0.54)
            } else {
                mix(colors[b], colors[c], (f - 0.54) / 0.46)
            }
        };
        for row in 0..h {
            let y = (row as f32 + 0.5) * aa;
            let mut v = color(0, y);
            for (i, &border) in borders.iter().enumerate() {
                let d = (y - border) / aa;
                if d < -0.5 {
                    continue;
                }
                let upper = color(i + 1, y);
                v = if d >= 0.5 {
                    upper
                } else {
                    mix(v, upper, d + 0.5)
                };
                if d.abs() < 1. {
                    v = mix(v, WHITE, 0.20 * (1. - d.abs()))
                }
            }
            data[(row * w + col) as usize] = v;
        }
    }
    data
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pattern {
    Map(bool),
    Wall { primary: bool, ghost: Option<u8> },
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    w: i32,
    h: i32,
    dpi: i32,
    pattern: Pattern,
}
impl Key {
    fn pixels(self) -> Vec<u32> {
        let Key { w, h, dpi, pattern } = self;
        match pattern {
            Pattern::Map(dark) => {
                let (bg, fg) = if dark {
                    (0x191d26, 0x30394a)
                } else {
                    (0xf6f8fc, 0xd9e2f2)
                };
                let mut data = vec![bg; (w * h) as usize];
                let pitch = (13 * dpi / 96).max(6);
                let dot = (dpi / 96).clamp(1, 3);
                for y in (h / 2 % pitch..h - dot).step_by(pitch as usize) {
                    for x in (w / 2 % pitch..w - dot).step_by(pitch as usize) {
                        for j in 0..dot {
                            for i in 0..dot {
                                data[((y + j) * w + x + i) as usize] = fg
                            }
                        }
                    }
                }
                data
            }
            Pattern::Wall { primary, ghost } => {
                let mut data = wallpaper(w, h, primary);
                if let Some(layout) = ghost {
                    let [l, t, r, b] = preview([0, 0, w, h], layout);
                    let edge = (dpi / 72).max(1);
                    let pitch = (dpi / 18).max(2);
                    for y in t..b {
                        for x in l..r {
                            let line = ((x - l < edge || r - x <= edge)
                                && (y - t) % pitch <= pitch / 2)
                                || ((y - t < edge || b - y <= edge)
                                    && (x - l) % pitch <= pitch / 2);
                            let at = (y * w + x) as usize;
                            data[at] = mix(data[at], WHITE, if line { 0.95 } else { 0.19 });
                        }
                    }
                }
                data
            }
        }
    }
}
// Cache only generated backgrounds; never keep icons or captured pixels.
// The UI thread owns the cache; moving between monitors cannot grow it
// without bound. No GDI resources survive a paint.
thread_local! {
    static SURFACES: RefCell<Vec<(Key,Vec<u32>)>> = const {RefCell::new(Vec::new())};
}
fn paint_pattern(c: &mut Canvas, area: R, radius: i32, pattern: Pattern) -> bool {
    let rect @ [l, t, r, b] = px(c.scale, area);
    let (w, h) = (r - l, b - t);
    if w < 4 || h < 4 || w.checked_mul(h).is_none_or(|n| n > 1_500_000) {
        return false;
    }
    let key = Key {
        w,
        h,
        dpi: (96. * c.scale).round() as i32,
        pattern,
    };
    SURFACES.with_borrow_mut(|cache| {
        let index = cache.iter().position(|item| item.0 == key);
        let item = if let Some(i) = index {
            cache.remove(i)
        } else {
            let mut used = cache.iter().map(|p| p.1.len()).sum::<usize>();
            while cache.len() >= 12 || used + (w * h) as usize > 2_000_000 {
                used -= cache.remove(0).1.len();
            }
            (key, key.pixels())
        };
        let ok = c.raster(rect, &item.1, (radius as f32 * c.scale).round() as i32);
        cache.push(item);
        ok
    })
}
/// Frame excludes the 10-DIP pedestal. A selection halo extends 4 DIPs
/// outward and does not change the content's position or hit rectangle.
pub fn monitor(c: &mut Canvas, frame: R, primary: bool, highlight: bool, face: Face<'_>) {
    let [l, t, r, b] = frame;
    let (w, h, cx, cy) = (r - l, b - t, (l + r) / 2, (t + b) / 2);
    if w < 12 || h < 12 {
        return;
    }
    let small = w < 175 || h < 100;
    let radius = if small { 6 } else { 8 };
    let edge = if small { 2 } else { 3 };
    let dark = c.dark();
    // Foregrounds in the miniature desktop have their own contrast pair.
    c.set_dark(false);
    let pedestal = (w / 7).clamp(6, 27);
    let stem = pedestal / 3;
    c.gradient([cx - stem, b - 1, cx + stem, b + 9], 0x748198, 0xc1cbdc, 1);
    c.round([cx - pedestal, b + 8, cx + pedestal, b + 10], 0x9eaec5, 1);
    if highlight {
        c.round(
            inset(frame, -4),
            if dark { 0x93b7ff } else { BLUE },
            radius + 4,
        );
        c.round(
            inset(frame, -2),
            if dark { 0x20242e } else { WHITE },
            radius + 2,
        );
    } else {
        let shadow = if dark { 0x151921 } else { 0xe0e7f2 };
        c.round([l - 1, t + 1, r + 1, b + 2], shadow, radius + 1);
    }
    c.round(frame, 0x243249, radius);
    let content = inset(frame, edge);
    let ghost = if let Face::Target(_, p) = face {
        p
    } else {
        None
    };
    if !paint_pattern(c, content, radius - edge, Pattern::Wall { primary, ghost }) {
        c.gradient(
            content,
            0x87cfff,
            if primary { 0x197ac9 } else { 0x3944dd },
            radius - edge,
        );
    }
    match face {
        Face::Window(hwnd, layout) => {
            let window @ [x, y, end, bottom] = preview(content, layout);
            let (ww, hh) = (end - x, bottom - y);
            if ww > 0 && hh > 0 {
                c.round(window, WHITE, 5);
                if ww > 14 && hh > 14 {
                    let bar = (hh / 6).clamp(4, 15);
                    c.round(inset(window, 1), 0xe1e9f7, 4);
                    c.round([x + 1, y + bar, end - 1, bottom - 1], 0xf5f9ff, 4);
                    c.round([x + 1, y + bar, end - 1, y + bar + 3], 0xf5f9ff, 0);
                    if ww >= 32 && bar >= 7 {
                        let dy = y + bar / 2 - 1;
                        for dx in [6, 12, 18] {
                            c.round([x + dx, dy, x + dx + 3, dy + 3], 0x94a4be, 2)
                        }
                    }
                    let icon = (ww * 29 / 100).clamp(9, 34).min(hh - bar - 2);
                    let ix = x + (ww - icon) / 2;
                    let iy = y + bar + (hh - bar - icon) / 2;
                    let dst = [ix, iy, ix + icon, iy + icon];
                    if !c.app_icon(hwnd, dst) {
                        c.glyph(dst, "\u{e737}", icon - 1, BLUE)
                    }
                }
            }
        }
        Face::Target(label, _) | Face::Passive(label) if !label.is_empty() => {
            let passive = matches!(face, Face::Passive(_));
            let font = if small { 12 } else { 13 };
            let width = label
                .chars()
                .map(|v| if v.is_ascii() { 7 } else { font })
                .sum::<i32>();
            let draw_half = ((width + if small { 18 } else { 25 }) / 2).min((w - 8) / 2);
            let high = if small { 13 } else { 16 }.min((h - 6) / 2);
            let pill = [cx - draw_half, cy - high, cx + draw_half, cy + high];
            let (bg, fg) = if passive {
                (0x1b3969, WHITE)
            } else if highlight {
                (BLUE, WHITE)
            } else {
                (0xf9fbff, 0x1549c7)
            };
            if draw_half >= 8 && high >= 7 {
                c.round(pill, bg, high);
                c.txt(pill, label, font, fg, true, true);
            }
        }
        Face::Pointer => {
            let radius = (w.min(h) / 4).clamp(4, 16);
            let circle = [cx - radius, cy - radius, cx + radius, cy + radius];
            c.round(circle, WHITE, radius);
            c.round(inset(circle, 2), 0x1b54c9, radius - 2);
            if radius > 7 {
                c.glyph(circle, "\u{e7c9}", radius, WHITE)
            }
        }
        _ => {}
    }
    c.set_dark(dark);
}
pub fn logo(c: &mut Canvas, frame: R) {
    let [l, t, r, b] = frame;
    let side = ((r - l).min(b - t) as f32 * c.scale).round() as i32;
    c.draw_icon(crate::platform::win::brand_icon(side), frame);
}

/// Layout codes match the drop handler (0 keep, 1 maximize, 2/3 halves,
/// 4 minimize); 5/6 supply portrait thumbnails for the same two halves.
pub fn layout_icon(c: &mut Canvas, frame: R, layout: u8, color: u32) {
    let [l, t, r, b] = frame;
    let dark = c.dark();
    let color = if dark {
        if color == BLUE { 0x93b7ff } else { 0xaebad0 }
    } else {
        color
    };
    c.set_dark(false);
    let surface = if dark { 0x20242e } else { WHITE };
    let tint = mix(surface, color, 0.36);
    let rect = if r - l <= b - t + 2 {
        [l, t + 2, r, b - 2]
    } else {
        frame
    };
    let [x, y, end, bottom] = inset(rect, 2);
    let (cx, cy) = ((x + end) / 2, (y + bottom) / 2);
    c.round(rect, color, 3);
    c.round(inset(rect, 1), surface, 2);
    match layout {
        1 => c.round([x, y, end, bottom], tint, 1),
        2 => c.round([x, y, cx, bottom], tint, 1),
        3 => c.round([cx, y, end, bottom], tint, 1),
        4 => c.round([x + 2, bottom - 2, end - 2, bottom], color, 1),
        5 => c.round([x, y, end, cy], tint, 1),
        6 => c.round([x, cy, end, bottom], tint, 1),
        _ => {
            let sub = [x + 2, y + 1, end - 2, bottom - 1];
            c.round(sub, color, 2);
            c.round(inset(sub, 1), tint, 1)
        }
    }
    c.set_dark(dark)
}
pub fn map_bg(c: &mut Canvas, frame: R) {
    if !paint_pattern(c, frame, 12, Pattern::Map(c.dark())) {
        c.round(frame, 0xf6f8fc, 12);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_use_the_requested_half_and_never_escape_the_panel() {
        let a = [13, 20, 213, 125];
        let [left, _, edge, _] = preview(a, 2);
        let [start, _, right, _] = preview(a, 3);
        assert!(left > 13 && edge <= 113 && start >= 113 && right < 213);
        let p = [11, 12, 133, 245];
        assert!(preview(p, 2)[3] <= 128 && preview(p, 3)[1] >= 128);
        assert!(preview(a, 4)[1] > 110);
    }
    #[test]
    fn monitor_surfaces_use_different_colorways() {
        let a = wallpaper(144, 90, true);
        let b = wallpaper(144, 90, false);
        assert_eq!(a.len(), 144 * 90);
        assert_ne!(a[108], b[108]);
        assert!(a.iter().all(|c| *c <= 0xffffff));
    }
}
