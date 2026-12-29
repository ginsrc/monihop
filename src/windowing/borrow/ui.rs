//! Compact native edge picker. One logical hit map drives paint, clicks and pull release.
use super::*;
use crate::windowing::borrow_policy::WIDTH;

const ROW: i32 = 54;
pub(super) const PER: usize = 5;
pub(super) const BAR: i32 = 302;
pub(super) const PEEK: i32 = 294;
pub(super) const PREVIEW_HEIGHT: i32 = 201;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Item(usize),
    Layout(u8),
    Prev,
    Next,
    Preferences,
    Pref(Setting),
    Panel,
    Grip(bool),
    Bind(Hotkey),
    Clear(Hotkey),
    Reset(Hotkey),
    Relative(bool),
    Close,
    Back,
    Keep,
}

pub(super) fn items(b: &Borrow) -> usize {
    b.list.len().saturating_sub(b.offset).min(PER)
}
pub(super) fn height(b: &Borrow) -> i32 {
    if b.settings {
        return crate::input::shortcut_policy::HEIGHT;
    }
    44 + ROW * (b.list.len().clamp(1, PER) as i32) + if b.list.len() > PER { 34 } else { 0 } + 52
}
fn hits(b: &Borrow, bar: bool) -> Vec<(Hit, R)> {
    if bar {
        return vec![
            (Hit::Keep, [124, 6, 207, 44]),
            (Hit::Back, [212, 6, 296, 44]),
        ];
    }
    if b.settings {
        return settings::controls(b);
    }
    let mut v = vec![(Hit::Close, [219, 6, 251, 38])];
    v.push((Hit::Preferences, [183, 6, 217, 38]));
    for i in 0..items(b) {
        let y = 42 + i as i32 * ROW;
        v.push((Hit::Item(b.offset + i), [8, y, 248, y + 52]));
    }
    let end = height(b);
    if b.list.len() > PER {
        if b.offset > 0 {
            v.push((Hit::Prev, [10, end - 87, 85, end - 54]))
        }
        if b.offset + PER < b.list.len() {
            v.push((Hit::Next, [171, end - 87, 246, end - 54]))
        }
    }
    for i in 0..3u8 {
        let x = 10 + i as i32 * 79;
        v.push((Hit::Layout(i), [x, end - 44, x + 77, end - 8]));
    }
    v
}
pub(super) fn hit(b: &Borrow, bar: bool, x: i32, y: i32) -> Option<Hit> {
    let h = if bar { b.bar } else { b.menu };
    let scale = client(h)[2] as f32
        / if bar {
            BAR
        } else if b.settings {
            crate::input::shortcut_policy::WIDTH
        } else {
            WIDTH
        } as f32;
    hits(b, bar)
        .into_iter()
        .find(|(_, r)| contains(px(scale, *r), x, y))
        .map(|(id, _)| id)
}
pub(super) fn paint(a: &App, h: H, dc: H) {
    let b = &a.borrow;
    if h == b.menu && b.settings {
        return settings::paint(a, dc);
    }
    let bar = h == b.bar;
    let grip = h == b.grip;
    let preview = h == b.peek;
    let w = if grip {
        20
    } else if bar {
        BAR
    } else if preview {
        PEEK
    } else {
        WIDTH
    };
    let mut c = Canvas::start_width(h, dc, None, w);
    let dark = a.quick.dark;
    let (paper, ink, sub, soft, link, line) = if dark {
        (0x202733, 0xecf3ff, 0xb4c2d5, 0x273f6d, 0x9bc0ff, 0x3c4a60)
    } else {
        (WHITE, INK, FAINT, PALE, BLUE, BORDER)
    };
    let tall = (client(h)[3] as f32 / c.scale).ceil() as i32;
    let r = [0, 0, w + 1, tall + 1];
    c.round(r, paper, 0);
    if grip {
        let sliding = b.pulling.as_ref().is_some_and(|g| g.pull.sliding);
        if sliding {
            c.gradient(r, 0x2566e8, 0x12388c, 0);
            c.glyph([0, 3, w, 24], "\u{e70e}", 11, WHITE);
            c.glyph([0, tall - 24, w, tall - 3], "\u{e70d}", 11, WHITE);
            for y in [tall / 2 - 3, tall / 2 + 1] {
                c.round([5, y, w - 5, y + 2], WHITE, 1);
            }
        } else {
            c.gradient(r, 0x3378fa, 0x1551d3, 0);
            for y in [11, tall - 13] {
                for x in [5, 9, 13] {
                    c.round([x, y, x + 2, y + 2], 0xb7d4ff, 1);
                }
            }
            c.glyph(
                [0, 0, w, tall],
                if b.right { "\u{e76b}" } else { "\u{e76c}" },
                13,
                WHITE,
            );
        }
    } else if preview {
        c.txt([13, 3, 230, 34], &b.peek_name, 13, ink, true, false);
        c.txt([231, 3, w - 10, 34], "借看", 12, link, true, true);
        c.round([7, 35, w - 7, PREVIEW_HEIGHT - 7], 0x101d32, 7);
        if b.thumb == 0 {
            c.txt(
                [10, 40, w - 10, 180],
                "此窗口没有可用预览",
                13,
                0xcad9f2,
                false,
                true,
            )
        }
    } else {
        let bottom = height(b);
        if bar {
            if let Some(loan) = &a.loan {
                let win = loan.borrowed_window();
                let icon = [10, 13, 34, 37];
                if !c.app_icon(win.hwnd, icon) {
                    c.glyph(icon, "\u{e737}", 17, link)
                }
                c.txt([40, 3, 123, 26], &a.label(win), 13, ink, true, false);
                c.txt(
                    [40, 25, 124, 45],
                    &format!("借自{}", b.origin),
                    11,
                    sub,
                    false,
                    false,
                );
            }
        } else {
            c.txt(
                [15, 4, 181, 41],
                &format!("借到{}", b.destination),
                15,
                ink,
                true,
                false,
            );
            if b.list.is_empty() {
                c.txt(
                    [10, 42, 246, 93],
                    "其他屏幕暂无可借窗口",
                    13,
                    sub,
                    false,
                    true,
                )
            }
            if b.list.len() > PER {
                c.txt(
                    [86, bottom - 87, 170, bottom - 54],
                    &format!("{} / {}", 1 + b.offset / PER, b.list.len().div_ceil(PER)),
                    12,
                    sub,
                    false,
                    true,
                )
            }
            c.round([14, bottom - 51, 242, bottom - 50], line, 0);
        }
        for (id, rect) in hits(b, bar) {
            let hot = b.hot == Some(id);
            let chosen = match id {
                Hit::Layout(i) => b.keys.layout() == i,

                _ => false,
            };
            let strong = id == Hit::Back;
            if strong {
                c.round(rect, if hot { 0x1348b9 } else { BLUE }, 8)
            } else if hot || chosen {
                c.round(rect, soft, 8)
            }
            let color = if strong {
                WHITE
            } else if hot || chosen || id == Hit::Keep {
                link
            } else {
                sub
            };
            let [l, t, r, d] = rect;
            match id {
                Hit::Item(i) => {
                    let row = &b.list[i];
                    let icon = [l + 11, t + 12, l + 39, t + 40];
                    if !c.app_icon(row.win.hwnd, icon) {
                        c.round(icon, BLUE, 6);
                        c.glyph(icon, "\u{e737}", 18, WHITE)
                    }
                    c.txt(
                        [l + 49, t + 4, r - 23, t + 28],
                        &row.app,
                        14,
                        if hot { link } else { ink },
                        true,
                        false,
                    );
                    c.txt(
                        [l + 49, t + 27, r - 20, d - 4],
                        &row.hint,
                        12,
                        sub,
                        false,
                        false,
                    );
                    c.glyph([r - 25, t, r - 5, d], "\u{e76c}", 11, color);
                }
                Hit::Preferences => c.glyph(rect, "\u{e713}", 16, color),
                Hit::Close => c.glyph(rect, "\u{e8bb}", 13, color),
                Hit::Back => {
                    c.glyph([l + 7, t, l + 31, d], "\u{e7a7}", 15, WHITE);
                    c.txt([l + 30, t, r - 8, d], "送回", 14, WHITE, true, true)
                }
                _ => {
                    let label = match id {
                        Hit::Prev => "上一页",
                        Hit::Next => "下一页",

                        Hit::Keep => "留在这里",
                        Hit::Layout(i) => ["靠侧", "居中", "最大化"][i as usize],
                        _ => continue,
                    };
                    c.txt(rect, label, 13, color, chosen, true)
                }
            }
        }
    }
    c.finish(dc);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controls_do_not_overlap() {
        for settings in [true, false] {
            let b = Borrow {
                settings,
                ..Borrow::default()
            };
            for bar in [true, false] {
                let zones = hits(&b, bar);
                for (i, (_, r)) in zones.iter().enumerate() {
                    assert!(
                        r[0] >= 0
                            && r[2]
                                <= if bar {
                                    BAR
                                } else if settings {
                                    crate::input::shortcut_policy::WIDTH
                                } else {
                                    WIDTH
                                }
                    );
                    assert!(r[1] >= 0 && r[3] <= if bar { 50 } else { height(&b) });
                    assert!(
                        zones
                            .iter()
                            .skip(i + 1)
                            .all(|(_, other)| physically_separate(*r, *other))
                    );
                }
            }
        }
    }
}
