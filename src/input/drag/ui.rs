//! Artwork for the passive move portal. Layout and hit tests share Map::cards.
use super::*;
use crate::ui::draw::{Canvas, WHITE};

fn inset([l, t, r, b]: R, n: i32) -> R {
    [l + n, t + n, r - n, b - n]
}

fn gate(c: &mut Canvas, map: &Map) {
    c.gradient(
        [0, 0, GATE_WIDTH + 1, GATE_HEIGHT + 1],
        0x366cfa,
        0x173fcb,
        0,
    );
    crate::ui::art::logo(c, [9, 5, 40, 36]);
    c.txt([42, 0, 79, 41], "投放", 15, WHITE, true, true);
    c.glyph(
        [79, 1, 99, 42],
        if map.panel[2] <= map.gate[0] {
            "\u{e76b}"
        } else if map.panel[0] >= map.gate[2] {
            "\u{e76c}"
        } else if map.panel[1] < map.gate[1] {
            "\u{e70e}"
        } else {
            "\u{e70d}"
        },
        12,
        0xeaf3ff,
    );
}
struct Theme {
    paper: u32,
    ink: u32,
    muted: u32,
    idle: u32,
    line: u32,
    soft: u32,
    link: u32,
    tint: u32,
    rim: u32,
    disabled: u32,
    sheet: u32,
    bar: u32,
    axis: u32,
    active: u32,
}
impl Theme {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                paper: 0x192333,
                ink: 0xf3f7ff,
                muted: 0xb3c3db,
                idle: 0x263448,
                line: 0x34445a,
                soft: 0x212e42,
                link: 0xa7c6ff,
                tint: 0x283f67,
                rim: 0x577fc0,
                disabled: 0x8293ad,
                sheet: 0x596b86,
                bar: 0x405470,
                axis: 0x93a9c9,
                active: 0x3879fa,
            }
        } else {
            Self {
                paper: 0xffffff,
                ink: 0x11213d,
                muted: 0x566782,
                idle: 0xf0f4f9,
                line: 0xe0e8f3,
                soft: 0xf6f9fe,
                link: 0x1c51d5,
                tint: 0xe8f0ff,
                rim: 0x9dbbfa,
                disabled: 0x8593a8,
                sheet: 0xfafcff,
                bar: 0xdfe7f3,
                axis: 0xa2b1c6,
                active: 0x2259e9,
            }
        }
    }
}

// Schematic only: display the shape of the placement without reading any
// pixels from the user's window. The taskbar stays visible on maximize.
fn desktop_tile(c: &mut Canvas, rect: R, layout: u8, vertical: bool, hot: bool, theme: &Theme) {
    let [l, t, r, b] = rect;
    let (w, h) = (r - l, b - t);
    let x = (l + r) / 2;
    let base = b - (h / 8).clamp(6, 12);
    let tray = if hot { 0x84abff } else { theme.bar };
    c.round([l + 2, base, r - 2, b - 2], tray, 2);
    let dot = ((b - base) / 2).clamp(3, 6);
    let cy = (base + b - 1) / 2;
    for i in -1..=1 {
        let center = x + i * (dot + 3);
        let color = match (hot, i) {
            (true, 0) => 0x123faf,
            (true, _) => 0xdde9ff,
            (false, 0) => theme.axis,
            _ => theme.idle,
        };
        let size = if layout == 4 && i == 0 { dot + 2 } else { dot };
        let top = cy - size / 2;
        let cell = [center - size / 2, top, center - size / 2 + size, top + size];
        if layout == 4 && i == 0 {
            c.round(inset(cell, -2), WHITE, 3);
        }
        c.round(cell, color, 2);
    }
    if layout == 4 {
        return;
    }
    let y = (t + base) / 2;
    let zone = match (layout, vertical) {
        (1, _) => [l + 3, t + 3, r - 3, base - 2],
        (2, false) => [l + 3, t + 3, x - 1, base - 2],
        (3, false) => [x + 1, t + 3, r - 3, base - 2],
        (2, true) => [l + 3, t + 3, r - 3, y - 1],
        (3, true) => [l + 3, y + 1, r - 3, base - 2],
        _ => [l + w / 5, t + h / 7, r - w / 5, base - h / 8],
    };
    let [a, d, e, f] = zone;
    if e - a < 14 || f - d < 10 {
        return;
    }
    let (stroke, paper, title, rule, detail) = if hot {
        (0x1c47c1, WHITE, 0xdce8ff, 0x5b87fe, 0xc6d7fe)
    } else {
        (theme.axis, theme.sheet, theme.bar, theme.axis, theme.bar)
    };
    c.round(zone, stroke, 4);
    c.round(inset(zone, 1), paper, 3);
    let cap = ((f - d) / 5).clamp(3, 10);
    c.round([a + 1, d + 1, e - 1, d + cap], title, 2);
    let padding = ((e - a) / 8).clamp(3, 14);
    let width = e - a - 2 * padding;
    let thick = ((f - d) / 17).clamp(1, 3);
    let step = ((f - d - cap) / 5).clamp(3, 10);
    for (i, n) in [60, 100, 80].into_iter().enumerate() {
        let pos = d + cap + (i as i32 + 1) * step;
        if pos + thick >= f - 2 {
            break;
        }
        c.round(
            [a + padding, pos, a + padding + width * n / 100, pos + thick],
            if i == 0 { rule } else { detail },
            1,
        );
    }
}

fn card(c: &mut Canvas, run: &Run, i: usize, rect: R, captions: bool, theme: &Theme) {
    let m = &run.motion;
    let [l, t, r, b] = rect;
    let (x, y) = ((l + r) / 2, (t + b) / 2);
    let (w, h) = (r - l, b - t);
    let origin = i == m.source;
    let hover = matches!(m.view,View::Map(Some(n),_) if n==i);
    let active = (m.selected == Some(i) && hover && m.layout != Some(0))
        || matches!(m.view,View::Map(Some(n),true) if n==i);
    let screen = &m.screens[i];
    let [left, top, right, bottom] = screen.area;
    let portrait = bottom - top > right - left;
    let stroke = if active || hover {
        theme.active
    } else if origin {
        theme.line
    } else {
        theme.rim
    };
    let fg = if origin { theme.muted } else { theme.link };
    let screen_title = crate::app::screen_name(i, screen);
    if captions && w >= 91 && h >= 55 {
        use crate::ui::art::{Face, monitor};
        let layout = m.layout.filter(|id| hover && m.supported(*id)).unwrap_or(0);
        let source = u8::from(run.source.as_ref().is_some_and(Window::drag_maximized));
        let ghost = if layout == 0 { source } else { layout };
        let face = if origin {
            Face::Window(run.hwnd, source)
        } else {
            Face::Target(
                if active {
                    layout_name(layout, screen)
                } else {
                    "送到这里"
                },
                hover.then_some(ghost),
            )
        };
        monitor(c, rect, screen.primary, active || hover, face);
        c.txt([l, b + 11, r, b + 33], &screen_title, 13, fg, true, true);
        let detail = if origin {
            "当前窗口".into()
        } else {
            format!("{} × {}", right - left, bottom - top)
        };
        c.txt(
            [l, b + 32, r, b + 50],
            &detail,
            12,
            theme.muted,
            false,
            true,
        );
        return;
    }
    let is_small = !captions && h < 79 && w >= 124;
    let round = if captions { 11 } else { 8 };
    c.round(rect, stroke, round);
    let bezel = if captions { 4 } else { 2 };
    let inner = inset(rect, bezel);
    if active {
        c.gradient(inner, 0x4a84ff, 0x1c49ce, round - bezel);
    } else {
        c.round(
            inner,
            if origin { theme.idle } else { theme.tint },
            round - bezel,
        );
    }
    if h >= 60 {
        let stem = (w / 8).clamp(10, 19);
        c.round([x - 4, b - 1, x + 4, b + 5], stroke, 0);
        c.round([x - stem, b + 4, x + stem, b + 6], stroke, 1);
    }
    let mut layout = if hover {
        m.layout.filter(|id| m.supported(*id)).unwrap_or(0)
    } else {
        0
    };
    if layout == 0 && run.source.as_ref().is_some_and(Window::drag_maximized) {
        layout = 1;
    }
    let face = if captions {
        inner
    } else if is_small {
        let w = ((h - 14) * 3 / 2).min(w / 2 - 5);
        [l + 7, y - (h - 14) / 2, l + 7 + w, y + (h - 14) / 2]
    } else {
        [l + 3, t + 3, r - 3, b - 24]
    };
    if origin || hover {
        desktop_tile(c, face, layout, portrait, active, theme);
    } else {
        let a = (face[0] + face[2]) / 2;
        let b = (face[1] + face[3]) / 2;
        let size = if captions { 18 } else { 12 };
        c.round([a - size, b - size, a + size, b + size], theme.paper, size);
        c.glyph(
            [a - size, b - size, a + size, b + size],
            "\u{e8a7}",
            size,
            theme.link,
        );
    }
    let font = if w >= 116 { 14 } else { 12 };
    if captions {
        c.txt([l, b + 11, r, b + 33], &screen_title, font, fg, true, true);
        let detail = if origin {
            "当前窗口".into()
        } else {
            format!("{} × {}", right - left, bottom - top)
        };
        c.txt(
            [l, b + 33, r, b + 50],
            &detail,
            if w < 110 { 11 } else { 12 },
            theme.muted,
            false,
            true,
        );
    } else {
        let row = if is_small {
            [face[2] + 1, t, r - 3, b]
        } else {
            [l + 2, b - 26, r - 2, b - 3]
        };
        c.txt(
            row,
            &screen_title,
            12,
            if active { WHITE } else { fg },
            true,
            true,
        );
    }
}

fn layout_icon(c: &mut Canvas, x: i32, y: i32, layout: u8, vertical: bool, fg: u32, bg: u32) {
    let border = [x - 12, y - 9, x + 12, y + 9];
    if layout == 4 {
        c.glyph([x - 14, y - 12, x + 14, y + 9], "\u{e74b}", 15, fg);
        c.round([x - 9, y + 6, x + 9, y + 8], fg, 1);
        return;
    }
    c.round(border, fg, 3);
    c.round(inset(border, 1), bg, 2);
    let mut fill = inset(border, 3);
    if layout != 1 {
        let axis = usize::from(vertical);
        let mid = if vertical { y } else { x };
        if layout == 2 {
            fill[axis + 2] = mid;
        } else {
            fill[axis] = mid;
        }
    }
    c.round(fill, fg, 1);
}

fn panel(c: &mut Canvas, run: &Run, map: &Map, dark: bool) {
    let m = &run.motion;
    let theme = Theme::new(dark);
    let View::Map(target, ready) = m.view else {
        return;
    };
    let local = |[l, t, r, b]: R| {
        let dip = |px: i32| (px * 96 + m.dpi as i32 / 2) / m.dpi as i32;
        [
            dip(l - map.panel[0]),
            dip(t - map.panel[1]),
            dip(r - map.panel[0]),
            dip(b - map.panel[1]),
        ]
    };
    let width = MAP_WIDTH;
    let height = local(map.panel)[3];
    c.round([0, 0, width + 1, height + 2], theme.paper, 0);
    if run.hwnd == 0 || !c.app_icon(run.hwnd, [18, 14, 44, 40]) {
        c.gradient([16, 12, 46, 42], 0x4176ff, 0x1f4bdb, 9);
        c.round([21, 25, 33, 36], 0xa7ccff, 3);
        c.round([23, 27, 31, 34], 0x315fe5, 1);
        c.round([28, 18, 41, 30], WHITE, 3);
        c.round([30, 20, 39, 28], 0x315fe5, 2);
    }
    c.txt([55, 4, 235, 50], &run.label, 15, theme.ink, true, false);
    let screen = target.unwrap_or(usize::from(m.source == 0));
    let dest = &m.screens[screen];
    let [l, t, r, b] = dest.area;
    let vertical = b - t > r - l;
    let enabled = target.is_some() && m.selected == target;
    let invalid = m.layout.is_some_and(|v| !m.supported(v));
    let tip = if ready {
        format!("松手 · {}", layout_name(m.layout.unwrap_or(0), dest))
    } else if target.is_none() {
        "滑入目标屏".into()
    } else if invalid {
        "窗口不支持".into()
    } else if m.layout.is_none() {
        "滑入布局选项".into()
    } else {
        "移入选择".into()
    };
    let (fg, bg) = if ready {
        (theme.link, theme.tint)
    } else {
        (theme.muted, theme.idle)
    };
    let left = width
        - 16
        - (tip
            .chars()
            .map(|c| if c.is_ascii() { 4 } else { 12 })
            .sum::<i32>()
            + 37);
    c.round([left, 13, width - 16, 41], bg, 14);
    if ready {
        c.glyph([left + 6, 13, left + 28, 41], "\u{e73e}", 13, fg);
    } else {
        c.round([left + 12, 24, left + 18, 30], fg, 3);
    }
    c.txt([left + 24, 13, width - 25, 41], &tip, 12, fg, true, true);
    c.round([16, 53, width - 16, 54], theme.line, 0);
    for (i, &rect) in map.cards.iter().enumerate() {
        card(c, run, i, local(rect), map.captions, &theme)
    }
    for &(id, rect) in &map.slots {
        let rect = local(rect);
        let [l, t, r, b] = rect;
        let selected = enabled && m.layout == Some(id) && m.supported(id);
        let (edge, paper, ink) = if selected && ready {
            (theme.active, theme.active, WHITE)
        } else if selected {
            (theme.active, theme.tint, theme.link)
        } else if !enabled || !m.supported(id) {
            (theme.line, theme.soft, theme.disabled)
        } else {
            (theme.line, theme.soft, theme.ink)
        };
        if id == 4 {
            c.round([l - 9, t + 12, l - 8, b - 12], theme.line, 0);
        }
        c.round(rect, edge, 10);
        c.round(inset(rect, 1), paper, 9);
        layout_icon(c, (l + r) / 2, t + 19, id, vertical, ink, paper);
        c.txt(
            [l, t + 30, r, b - 4],
            layout_name(id, dest),
            13,
            ink,
            selected,
            true,
        );
    }
}

fn return_zone(c: &mut Canvas, zone: ReturnZone, ready: bool, name: &str, dark: bool) {
    let theme = Theme::new(dark);
    let body = [0, 0, RETURN_WIDTH + 1, RETURN_HEIGHT + 1];
    let (ink, muted, button, arrow) = if ready {
        c.gradient(body, 0x316df5, 0x1747c9, 0);
        (WHITE, 0xe0edff, WHITE, 0x1c51d5)
    } else {
        c.round(body, theme.active, 0);
        c.round(inset(body, 2), theme.paper, 16);
        (theme.link, theme.muted, theme.tint, theme.link)
    };
    c.round([25, 13, 63, 51], button, 19);
    let glyph = match zone.edge {
        Edge::Left => "\u{e76b}",
        Edge::Right => "\u{e76c}",
        Edge::Top => "\u{e70e}",
        Edge::Bottom => "\u{e70d}",
    };
    c.glyph([25, 13, 63, 51], glyph, 19, arrow);
    c.txt(
        [1, 54, 87, 81],
        if ready { "松手送回" } else { "送回" },
        16,
        ink,
        true,
        true,
    );
    c.txt([1, 81, 87, 103], name, 12, muted, false, true);
}

pub(super) fn draw(out: H, rect: R, run: &Run, dark: bool) {
    let m = &run.motion;
    let width = match m.view {
        View::Gate => GATE_WIDTH,
        View::Map(..) => MAP_WIDTH,
        View::Return(..) => RETURN_WIDTH,
        View::End => return,
    };
    let mut c = Canvas::for_bitmap(out, rect[2] - rect[0], rect[3] - rect[1], width, None);
    match (m.view, &m.map) {
        (View::Return(zone, ready), _) => {
            let name = crate::app::screen_name(zone.target, &m.screens[zone.target]);
            return_zone(&mut c, zone, ready, &name, dark)
        }
        (View::Gate, Some(map)) => gate(&mut c, map),
        (View::Map(..), Some(map)) => panel(&mut c, run, map, dark),
        _ => (),
    }
    c.finish(out);
}
