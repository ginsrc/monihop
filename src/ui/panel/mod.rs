//! The main desk, selection sheet and presenter strip share one controller.
//! All hit rectangles, including display targets, use the same scale as paint.
pub(crate) mod geometry;
use crate::app::*;
use crate::platform::desktop;
use crate::platform::desktop::Window;
use crate::platform::win::*;
use crate::presentation::policy::Output;
use crate::ui::art;
use crate::ui::art::Face;
use crate::ui::draw::*;
use crate::ui::overlay::anchor as quick_anchor;
use crate::ui::panel::geometry as panel_geometry;
use Action::*;

const LEFT: i32 = 173;
const RIGHT: i32 = 683;
const NAV: [(u8, &str, &str); 4] = [
    (0, "\u{e8a7}", "送窗口"),
    (1, "\u{e8ab}", "借窗口"),
    (2, "\u{e962}", "跳鼠标"),
    (3, "\u{e7f4}", "演示"),
];
const FOOT: i32 = 498;
fn frame(c: &mut Canvas, [l, t, r, b]: R, bg: u32, stroke: u32, rad: i32) {
    c.round([l, t, r, b], stroke, rad);
    c.round([l + 1, t + 1, r - 1, b - 1], bg, rad - 1);
}
fn symbol(c: &mut Canvas, x: i32, y: i32, action: Action, ico: &str, active: bool) {
    let rc = [x, y, x + 32, y + 32];
    let hot = c.hover() == Some(action) || active;
    if hot {
        c.round(rc, PALE, 7)
    }
    c.glyph(rc, ico, 15, if hot { BLUE } else { FAINT });
    c.add(rc, action)
}
fn toggle(c: &mut Canvas, rc: R, name: &str, id: Action, on: bool, enabled: bool) {
    let [l, t, r, b] = rc;
    let m = (t + b) / 2;
    let hot = c.hover() == Some(id);
    let fg = if !enabled {
        0x8390a1
    } else if hot {
        BLUE
    } else {
        FAINT
    };
    c.txt([l, t, r - 38, b], name, 13, fg, false, false);
    c.round(
        [r - 32, m - 9, r, m + 10],
        if on { BLUE } else { 0xb9c6d9 },
        10,
    );
    let x = if on { r - 16 } else { r - 29 };
    c.round([x, m - 6, x + 13, m + 7], 0xfefefe, 7);
    if enabled {
        c.add(rc, id)
    }
}
fn strip(c: &mut Canvas, rect: R, choices: &[(&str, Action, bool)]) {
    let [l, t, r, b] = rect;
    c.round(rect, 0xf0f4fa, 10);
    let len = choices.len() as i32;
    for (i, &(name, cmd, on)) in choices.iter().enumerate() {
        let x = |k: usize| l + 3 + (r - l - 6) * k as i32 / len;
        let rc = [x(i), t + 3, x(i + 1) - 1, b - 3];
        if on {
            frame(c, rc, WHITE, BORDER, 7)
        }
        let color = if on || c.hover() == Some(cmd) {
            BLUE
        } else {
            FAINT
        };
        c.txt(rc, name, 13, color, on, true);
        c.add(rc, cmd);
    }
}
fn icon(c: &mut Canvas, w: &Window, x: i32, y: i32, size: i32) {
    let r = [x, y, x + size, y + size];
    if !c.app_icon(w.hwnd, r) {
        c.round(r, PALE, 5);
        c.glyph(r, "\u{e8a5}", size - 7, BLUE);
    }
}
impl App {
    pub(crate) fn presentation_status(&self) -> (&'static str, u32) {
        if self.direct_pending() {
            return ("连接中", BLUE);
        }
        if self.auto_paused() {
            return ("已保持", 0x965500);
        }
        match self.gate.output {
            Output::Live(_) => ("投屏中", GREEN),
            Output::Frozen(_) => ("已冻结", 0x965500),
            _ if self.prep.is_some() => ("预览中", BLUE),
            Output::Black => ("已遮屏", 0x965500),
            Output::Idle => ("未投屏", FAINT),
        }
    }
    pub(crate) fn paint(&mut self, dc: H) {
        let mut c = if self.compact {
            Canvas::start_width(self.hwnd, dc, self.over, 520)
        } else {
            Canvas::start(self.hwnd, dc, self.over)
        };
        c.set_dark(self.pref_dark());
        if self.compact {
            self.presenter_bar(&mut c)
        } else {
            self.chrome(&mut c);
            if self.picker_open && self.prep.is_none() && !self.is_projecting() {
                self.picker(&mut c)
            } else if self.mode == 3 && (self.active() || self.prep.is_some()) {
                self.presenter(&mut c)
            } else {
                match self.mode {
                    0 => self.send_page(&mut c),
                    1 => self.loan_page(&mut c),
                    2 => self.jump_page(&mut c),
                    _ => self.start_page(&mut c),
                }
            }
            self.footnote(&mut c);
        }
        self.hits = c.finish(dc)
    }
    fn chrome(&self, c: &mut Canvas) {
        c.round([0, 0, WIDTH + 1, HEIGHT + 1], WHITE, 0);
        c.round([0, 0, 150, HEIGHT + 1], 0xf6f8fc, 0);
        c.round([149, 0, 150, HEIGHT + 1], BORDER, 0);
        art::logo(c, [16, 20, 46, 50]);
        c.txt([53, 16, 146, 54], "MoniHop", 18, INK, true, false);
        let busy = self.active() || self.prep.is_some();
        for (i, ico, name) in NAV {
            let y = 76 + i as i32 * 49;
            let rect = [11, y, 139, y + 43];
            let active = self.mode == i;
            let disabled = (busy && i != 3) || (self.loan.is_some() && matches!(i, 0 | 3));
            let fg = if active {
                BLUE
            } else if disabled {
                0x96a5ba
            } else {
                FAINT
            };
            if active || c.hover() == Some(Mode(i)) {
                c.round(rect, if active { PALE } else { 0xeef2f9 }, 9)
            }
            if active {
                c.round([11, y + 12, 15, y + 31], BLUE, 2)
            }
            c.glyph([20, y, 44, y + 43], ico, 17, fg);
            c.txt([55, y, 134, y + 43], name, 14, fg, active, false);
            if !self.is_projecting() {
                c.add(rect, Mode(i));
            }
        }
        if !self.is_projecting() {
            let r = [12, 437, 138, 477];
            if c.hover() == Some(Settings) {
                c.round(r, PALE, 7)
            }
            c.glyph([21, 437, 45, 477], "\u{e713}", 17, FAINT);
            c.txt([55, 437, 136, 477], "设置", 14, FAINT, false, false);
            c.add(r, Settings);
        }
        c.round([19, 484, 132, 485], BORDER, 0);
        c.round(
            [24, 505, 32, 513],
            if self.screens.len() > 1 { GREEN } else { FAINT },
            4,
        );
        c.txt(
            [40, 491, 145, 527],
            &format!("已连接 {} 块屏幕", self.screens.len()),
            12,
            FAINT,
            false,
            false,
        );
        let title = if self.picker_open {
            "选择窗口"
        } else if self.reviewing() && self.strategy == Strategy::Crop {
            "框选展示范围"
        } else if self.prep.is_some() {
            "本机预览"
        } else if self.active() {
            "演示控制"
        } else if self.loan.is_some() && self.mode == 1 {
            "正在借用"
        } else {
            ["选择目标屏幕", "选择接收屏幕", "跳转到屏幕", "选择会议屏幕"][self.mode as usize]
        };
        if self.picker_open {
            symbol(c, 167, 16, WindowMenu, "\u{e72b}", false)
        }
        c.txt(
            [if self.picker_open { 203 } else { LEFT }, 12, 377, 53],
            title,
            18,
            INK,
            true,
            false,
        );
        if !busy && !self.picker_open {
            symbol(c, 468, 16, Refresh, "\u{e72c}", false);
        } else if self.prep.is_some() || self.picker_open && busy {
            let (label, color) = self.presentation_status();
            c.status(397, 20, label, color);
        }
        if self.prep.is_none() && !self.picker_open {
            c.link([503, 15, 604, 49], Simple, "\u{e73f}", "简约面板", false)
        }
        c.round([612, 23, 613, 42], BORDER, 0);
        symbol(
            c,
            621,
            16,
            Pin,
            if self.pinned { "\u{e77a}" } else { "\u{e718}" },
            self.pinned,
        );
        symbol(
            c,
            655,
            16,
            if self.picker_open {
                WindowMenu
            } else if self.prep.is_some() {
                Cancel
            } else {
                Hide
            },
            "\u{e8bb}",
            false,
        );
    }
    fn footnote(&self, c: &mut Canvas) {
        c.round([LEFT, FOOT, RIGHT, FOOT + 1], BORDER, 0);
        if self.project_return.is_some() || self.smart_returns.pending() {
            c.txt(
                [LEFT, 500, 550, 533],
                "原位置尚未恢复，请确认原屏仍连接。",
                12,
                RED,
                false,
                false,
            );
            c.button([564, 502, RIGHT, 531], RetryReturn, "重试取回", 2);
        } else {
            let error = self.preview_failed
                || [
                    "失败",
                    "不能",
                    "请先",
                    "失效",
                    "已断开",
                    "无法",
                    "未能",
                    "不可用",
                ]
                .iter()
                .any(|p| self.note.contains(p));
            let fg = if error { RED } else { FAINT };
            c.glyph(
                [LEFT, 499, 192, 533],
                if error { "\u{e7ba}" } else { "\u{e946}" },
                13,
                fg,
            );
            c.txt([199, 499, RIGHT, 533], &self.note, 12, fg, false, false);
        }
    }
    fn window_card(&self, c: &mut Canvas) {
        let rc = [LEFT, 63, RIGHT, 119];
        let hot = c.hover() == Some(WindowMenu);
        frame(
            c,
            rc,
            if hot { BG } else { WHITE },
            if hot { 0xc0d0ee } else { BORDER },
            11,
        );
        if let Some(w) = self.entry() {
            icon(c, w, 187, 77, 28);
            let location = desktop::monitor(w, &self.screens)
                .map(|n| screen_name(n, &self.screens[n]))
                .unwrap_or_default();
            let state = if desktop::minimized(w) {
                "已最小化".into()
            } else if w.drag_maximized() {
                "最大化".into()
            } else {
                format!("窗口 {:02}", self.selection + 1)
            };
            let label = self.label(w);
            let x = (226
                + label
                    .chars()
                    .map(|v| if v.is_ascii() { 9 } else { 16 })
                    .sum::<i32>()
                + 12)
                .min(436);
            c.txt([226, 64, x - 6, 119], &label, 15, INK, true, false);
            c.txt(
                [x, 64, 582, 119],
                &format!("{location} · {state}"),
                12,
                FAINT,
                false,
                false,
            );
        } else {
            c.glyph([184, 65, 216, 117], "\u{e8a5}", 20, BLUE);
            c.txt(
                [226, 65, 593, 117],
                if self.mode == 3 {
                    "选择要演示的窗口"
                } else {
                    "选择要移动的窗口"
                },
                15,
                INK,
                true,
                false,
            );
        }
        c.txt(
            [596, 65, 649, 117],
            if self.entry().is_none() {
                "选择"
            } else {
                "换窗口"
            },
            13,
            if hot { BLUE } else { FAINT },
            false,
            true,
        );
        c.glyph([650, 65, 677, 117], "\u{e70d}", 12, FAINT);
        c.add(rc, WindowMenu)
    }
    fn monitor_map(&self, c: &mut Canvas, area: R) {
        art::map_bg(c, area);
        if self.screens.is_empty() {
            c.txt(area, "没有独立显示器，请检查连接。", 14, FAINT, false, true);
            return;
        }
        let physical = self.screens.iter().map(|s| s.area).collect::<Vec<_>>();
        let boxes = panel_geometry::fit(&physical, area);
        let src = self
            .entry()
            .and_then(|w| desktop::monitor(w, &self.screens));
        let pointer = quick_anchor::at(&self.screens, cursor());
        let fallback = boxes.is_none();
        let donor = self
            .screens
            .iter()
            .enumerate()
            .find(|(i, _)| *i != self.target)
            .map(|(_, s)| s);
        let receiving_left = self
            .screens
            .get(self.target)
            .zip(donor)
            .is_some_and(|(here, from)| here.area[0] + here.area[2] > from.area[0] + from.area[2]);
        let start = if fallback {
            self.screen_page
                .min(self.screens.len().saturating_sub(1) / 4)
                * 4
        } else {
            0
        };
        for (i, m) in self.screens.iter().enumerate().skip(start).take(4) {
            let selected = self.target == i;
            let valid =
                !m.id.is_empty() && self.screens.iter().filter(|s| s.id == m.id).count() == 1;
            let disabled = !valid
                || match self.mode {
                    0 => src == Some(i) || self.loan.is_some(),
                    1 => self.loan.is_some(),
                    3 => i == self.local(),
                    _ => false,
                };
            let click = if self.mode == 0 && self.entry().is_none() {
                WindowMenu
            } else {
                Target(i)
            };
            let hot = !disabled && c.hover() == Some(Target(i));
            let title = screen_name(i, m);
            let [l, t, r, b] = m.area;
            let meeting = selected && matches!(self.mode, 1 | 3);
            let current = src == Some(i) && self.mode == 0;
            let label = if !valid {
                "无法识别"
            } else {
                match self.mode {
                    0 if current => "当前窗口",
                    0 if self.entry().is_none() => "先选窗口",
                    0 => "送到这里",
                    1 if selected => "接收屏",
                    1 if self.loan.is_some() => "原屏幕",
                    1 => "借到这里",
                    2 if pointer == Some(i) => "指针位置",
                    2 => "跳到这里",
                    _ if disabled => "操作屏",
                    _ if selected => "会议屏",
                    _ => "选择会议屏",
                }
            };
            if let Some(rects) = boxes.as_ref() {
                let rc = rects[i];
                let face = if !valid {
                    Face::Passive(label)
                } else if current {
                    let w = self.entry().unwrap();
                    Face::Window(w.hwnd, if w.drag_maximized() { 1 } else { 0 })
                } else if self.mode == 2 && pointer == Some(i) {
                    Face::Pointer
                } else if self.mode == 1 && selected && self.loan.is_some() {
                    Face::Window(self.loan.as_ref().unwrap().borrowed_window().hwnd, 0)
                } else if disabled || self.mode == 0 && self.entry().is_none() {
                    Face::Passive(label)
                } else {
                    Face::Target(
                        label,
                        if self.mode == 0 && (hot || self.layout != 0) {
                            Some(self.layout)
                        } else if self.mode == 1 && selected {
                            Some(match self.borrow.keys.layout() {
                                0 => {
                                    if receiving_left {
                                        2
                                    } else {
                                        3
                                    }
                                }
                                2 => 1,
                                _ => 0,
                            })
                        } else {
                            None
                        },
                    )
                };
                art::monitor(c, rc, m.primary, hot || meeting, face);
                let y = rc[3] + 13;
                let caption = if current && rc[2] - rc[0] >= 128 {
                    format!("{title} · 当前窗口")
                } else {
                    title
                };
                c.txt(
                    [rc[0] - 2, y, rc[2] + 2, y + 22],
                    &caption,
                    13,
                    if hot || meeting { BLUE } else { INK },
                    true,
                    true,
                );
                c.txt(
                    [rc[0] - 5, y + 21, rc[2] + 5, y + 39],
                    &format!("{} × {}", r - l, b - t),
                    12,
                    FAINT,
                    false,
                    true,
                );
                if !disabled {
                    c.add([rc[0] - 3, rc[1] - 4, rc[2] + 3, y + 39], click)
                }
            } else {
                let j = (i - start) as i32;
                let x = area[0] + 14 + j % 2 * 243;
                let y = area[1] + 12 + j / 2 * 65;
                let rc = [x, y, x + 232, y + 55];
                frame(
                    c,
                    rc,
                    if hot || meeting { PALE } else { WHITE },
                    if hot || meeting { BLUE } else { BORDER },
                    9,
                );
                c.glyph([x + 4, y, x + 43, y + 55], "\u{e7f4}", 18, BLUE);
                c.label(
                    x + 47,
                    y + 4,
                    x + 227,
                    &format!("{title} · {label}"),
                    INK,
                    true,
                );
                c.label(
                    x + 47,
                    y + 26,
                    x + 227,
                    &format!("{} × {}", r - l, b - t),
                    FAINT,
                    false,
                );
                if !disabled {
                    c.add(rc, click)
                }
            }
        }
        if fallback && self.screens.len() > 4 {
            let y = area[3];
            c.link(
                [545, y - 35, 678, y - 3],
                ScreenPage,
                "\u{e72a}",
                "更多显示器",
                false,
            )
        }
    }

    fn send_page(&self, c: &mut Canvas) {
        self.window_card(c);
        self.monitor_map(c, [LEFT, 132, RIGHT, 357]);
        c.txt([LEFT, 363, 324, 399], "投放布局", 14, INK, true, false);
        toggle(
            c,
            [589, 367, RIGHT, 398],
            "鼠标同行",
            Follow,
            self.follow,
            true,
        );
        let portrait = self
            .screens
            .iter()
            .enumerate()
            .find(|(idx, _)| {
                Some(*idx)
                    != self
                        .entry()
                        .and_then(|w| desktop::monitor(w, &self.screens))
            })
            .is_some_and(|(_, m)| m.work[3] - m.work[1] > m.work[2] - m.work[0]);
        for (i, (code, name)) in [
            (0, "保持"),
            (2, if portrait { "上半屏" } else { "左半屏" }),
            (1, "最大化"),
            (3, if portrait { "下半屏" } else { "右半屏" }),
            (4, "最小化"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = LEFT + 104 * i as i32;
            let rc = [x, 400, x + 94, 460];
            let on = self.layout == code;
            let hot = c.hover() == Some(Layout(code));
            let enabled = self
                .entry()
                .is_none_or(|w| w.resizable || matches!(code, 0 | 4));
            let fg = if !enabled {
                0x95a3b6
            } else if on || hot {
                BLUE
            } else {
                FAINT
            };
            frame(
                c,
                rc,
                if on {
                    PALE
                } else if hot {
                    BG
                } else {
                    WHITE
                },
                if on || hot { BLUE } else { BORDER },
                10,
            );
            art::layout_icon(
                c,
                [x + 36, 408, x + 58, 426],
                if portrait && matches!(code, 2 | 3) {
                    code + 3
                } else {
                    code
                },
                fg,
            );
            c.txt([x, 429, x + 94, 456], name, 13, fg, on, true);
            if enabled {
                c.add(rc, Layout(code))
            }
        }
        c.link(
            [LEFT, 464, LEFT + 100, 494],
            Recall,
            "\u{e72b}",
            "拉到这里",
            false,
        );
        if self.undo.is_some() {
            c.link(
                [552, 464, RIGHT, 494],
                Undo,
                "\u{e7a7}",
                "撤销上次移动",
                false,
            )
        }
    }
    fn list_row(&self, c: &mut Canvas, index: usize, y: i32, h: i32, borrow: bool) {
        let Some(w) = self.list.get(index) else {
            return;
        };
        let selected = self
            .entry()
            .is_some_and(|current| desktop::same_window(w, current));
        let id = if borrow {
            if selected { Go } else { BorrowAt(index) }
        } else {
            Select(index)
        };
        let rc = [179, y, 677, y + h];
        let hot = c.hover() == Some(id);
        if hot || selected && !borrow {
            c.round(rc, if hot { BG } else { PALE }, 8)
        }
        icon(c, w, 190, y + h / 2 - 11, 22);
        c.txt(
            [223, y, 441, y + h],
            &self.label(w),
            14,
            if selected && !borrow { BLUE } else { INK },
            true,
            false,
        );
        let loc = desktop::monitor(w, &self.screens)
            .map(|n| screen_name(n, &self.screens[n]))
            .unwrap_or_default();
        let state = if desktop::minimized(w) {
            "最小化"
        } else if w.drag_maximized() {
            "最大化"
        } else {
            "普通"
        };
        c.txt(
            [450, y, 640, y + h],
            &format!("{loc} · {state}   {:02}", index + 1),
            12,
            FAINT,
            false,
            true,
        );
        if borrow || selected {
            c.glyph(
                [642, y, 669, y + h],
                if borrow { "\u{e8ab}" } else { "\u{e73e}" },
                14,
                BLUE,
            )
        }
        c.add(rc, id)
    }
    fn paging(&self, c: &mut Canvas, y: i32, n: usize) {
        let pages = n.div_ceil(3).max(1);
        if pages > 1 {
            symbol(c, 554, y, Back, "\u{e76b}", false);
            c.txt(
                [584, y, 651, y + 32],
                &format!("{} / {pages}", self.page.min(pages - 1) + 1),
                12,
                FAINT,
                false,
                true,
            );
            symbol(c, 651, y, Next, "\u{e76c}", false);
        }
    }
    fn picker(&self, c: &mut Canvas) {
        c.txt(
            [LEFT, 68, 343, 103],
            &format!("已打开的窗口  ·  {}", self.list.len()),
            14,
            INK,
            true,
            false,
        );
        if self.mode == 3 {
            c.link(
                [349, 68, 461, 104],
                FindBrowser,
                "\u{e774}",
                "找浏览器",
                false,
            )
        }
        c.link([465, 68, 548, 104], Refresh, "\u{e72c}", "刷新", false);
        self.paging(c, 70, self.list.len());
        frame(c, [LEFT, 112, RIGHT, 310], WHITE, BORDER, 12);
        if self.list.is_empty() {
            c.txt(
                [LEFT, 130, RIGHT, 277],
                "当前没有可用窗口，请先打开应用。",
                14,
                FAINT,
                false,
                true,
            )
        }
        for j in 0..3 {
            self.list_row(c, self.page * 3 + j, 118 + 62 * j as i32, 59, false);
        }
        c.button([533, 324, RIGHT, 361], WindowMenu, "返回", 0);
        if self.active() {
            self.audience_line(c, 375);
            self.on_air_actions(c);
        } else {
            c.txt(
                [LEFT, 408, RIGHT, 454],
                if self.mode == 3 {
                    "只选择窗口不会开始投屏。"
                } else {
                    "选择后，点击屏幕图中的目标屏即可送出。"
                },
                13,
                FAINT,
                false,
                false,
            );
        }
    }
    fn loan_page(&self, c: &mut Canvas) {
        self.monitor_map(c, [LEFT, 65, RIGHT, 274]);
        if let Some(loan) = self.loan.as_ref() {
            let w = loan.borrowed_window();
            c.round([LEFT, 300, RIGHT, 381], BG, 11);
            icon(c, w, 194, 324, 32);
            c.txt([241, 310, 667, 343], &self.label(w), 16, INK, true, false);
            let from = loan
                .origin_id()
                .and_then(|id| self.screens.iter().enumerate().find(|(_, m)| m.id == id))
                .map(|(i, m)| screen_name(i, m))
                .unwrap_or("原屏暂未连接".into());
            c.txt(
                [241, 344, 665, 371],
                &format!("借自 {from} · 编辑内容会保留"),
                12,
                FAINT,
                false,
                false,
            );
            c.button([LEFT, 412, 418, 461], Keep, "留在这里", 0);
            c.button([430, 412, RIGHT, 461], Return, "送回原位", 1);
            return;
        }
        c.txt([LEFT, 286, 365, 324], "借入布局", 14, INK, true, false);
        let layout = self.borrow.keys.layout();
        strip(
            c,
            [388, 286, RIGHT, 324],
            &[
                ("靠侧", BorrowLayout(0), layout == 0),
                ("居中", BorrowLayout(1), layout == 1),
                ("最大化", BorrowLayout(2), layout == 2),
            ],
        );
        let options = self.borrow_indices();
        let to = self
            .screens
            .get(self.target)
            .map(|m| screen_name(self.target, m))
            .unwrap_or_default();
        c.txt(
            [LEFT, 328, 527, 360],
            &format!("借到{to}   ·   {} 扇窗口", options.len()),
            14,
            INK,
            true,
            false,
        );
        self.paging(c, 327, options.len());
        frame(c, [LEFT, 362, RIGHT, 490], WHITE, BORDER, 10);
        if options.is_empty() {
            c.txt(
                [180, 378, 676, 465],
                "其他屏幕没有可借窗口，请先还原应用。",
                13,
                FAINT,
                false,
                true,
            )
        }
        for (j, &i) in options
            .iter()
            .skip(self.page.min(options.len().saturating_sub(1) / 3) * 3)
            .take(3)
            .enumerate()
        {
            self.list_row(c, i, 365 + 41 * j as i32, 39, true)
        }
    }
    pub(crate) fn borrow_indices(&self) -> Vec<usize> {
        self.list
            .iter()
            .enumerate()
            .filter(|(_, w)| desktop::monitor(w, &self.screens).is_some_and(|n| n != self.target))
            .map(|(i, _)| i)
            .collect()
    }
    fn jump_page(&self, c: &mut Canvas) {
        use crate::input::hotkeys::Hotkey;
        self.monitor_map(c, [LEFT, 65, RIGHT, 279]);
        c.txt([LEFT, 289, 365, 326], "快捷跳转", 14, INK, true, false);
        c.link(
            [537, 288, RIGHT, 326],
            Settings,
            "\u{e765}",
            "快捷键管理",
            false,
        );
        frame(c, [LEFT, 333, RIGHT, 490], WHITE, BORDER, 10);
        for (i, (key, glyph, title)) in [
            (Hotkey::Next, "\u{e72a}", "跳到下一屏"),
            (Hotkey::Previous, "\u{e72b}", "跳到上一屏"),
            (Hotkey::Primary, "\u{e7f4}", "回到主屏"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 335 + i as i32 * 51;
            let id = EditShortcut(key);
            let used = self.borrow.keys.configured(key);
            let cap = self.shortcut_caption(key);
            let hot = c.hover() == Some(id);
            if i != 0 {
                c.round([191, y, 664, y + 1], BORDER, 0)
            }
            c.glyph([192, y, 219, y + 51], glyph, 16, BLUE);
            c.txt([227, y, 463, y + 51], title, 14, INK, true, false);
            let rr = [480, y + 9, 667, y + 42];
            c.round(rr, if hot { PALE } else { BG }, 8);
            c.txt(rr, &cap, 13, if used { BLUE } else { FAINT }, used, true);
            c.add([185, y, 674, y + 51], id);
        }
    }
    fn start_page(&self, c: &mut Canvas) {
        self.window_card(c);
        self.monitor_map(c, [LEFT, 131, RIGHT, 329]);
        strip(
            c,
            [LEFT, 342, RIGHT, 380],
            &Strategy::ALL.map(|st| (st.title(), StrategyPick(st), self.strategy == st)),
        );
        let can = self.entry().is_some() && self.screens.len() > 1 && self.target != self.local();
        if self.single_window_mode() {
            toggle(
                c,
                [LEFT, 386, 312, 424],
                "智能匹配分辨率",
                MatchPrimary,
                self.match_primary,
                self.match_available(),
            );
            let desc = if self.match_primary {
                self.smart_size
                    .map(|(w, h)| format!("预计 {w} × {h} · 结束时恢复"))
                    .unwrap_or("暂无可用尺寸".into())
            } else {
                "保持大屏原有分辨率".into()
            };
            c.txt([338, 386, 632, 424], &desc, 12, FAINT, false, true);
            c.button(
                [LEFT, 438, 421, 481],
                Preview,
                "仅本机预览",
                if can { 0 } else { 5 },
            );
            c.button(
                [431, 438, RIGHT, 481],
                Cast,
                "立即投屏",
                if can { 1 } else { 5 },
            );
        } else {
            c.txt(
                [LEFT, 386, RIGHT, 424],
                self.source_hint(),
                13,
                FAINT,
                false,
                false,
            );
            c.button(
                [LEFT, 438, RIGHT, 481],
                Preview,
                if self.strategy == Strategy::Crop {
                    "开始框选"
                } else {
                    "移窗并预览"
                },
                if can { 1 } else { 5 },
            );
        }
    }

    fn audience_line(&self, c: &mut Canvas, y: i32) {
        let state = self.presentation_status();
        c.status(LEFT, y + 4, state.0, state.1);
        let name = self
            .live
            .as_ref()
            .map(|v| self.label(&v.source))
            .unwrap_or_else(|| {
                if self.holding() {
                    "保留上一帧".to_owned()
                } else {
                    "会议屏已遮挡".to_owned()
                }
            });
        c.txt([259, y, 481, y + 34], &name, 14, INK, true, false);
        if let Some(m) = self.screens.get(self.target) {
            let [l, t, r, b] = m.area;
            let size = self
                .audience
                .as_ref()
                .and_then(|a| a.frame_size())
                .map(|(w, h)| format!("{w} × {h}"))
                .unwrap_or_else(|| format!("{} × {}", r - l, b - t));
            c.txt(
                [483, y, RIGHT, y + 34],
                &format!("{}   ·   {size}", screen_name(self.target, m)),
                12,
                FAINT,
                false,
                true,
            );
        }
    }
    fn on_air_actions(&self, c: &mut Canvas) {
        let live = matches!(self.gate.output, Output::Live(_));
        let black = self.gate.output == Output::Black;
        if live {
            c.button(
                [LEFT, 448, 332, 489],
                Freeze,
                if self.is_projecting() {
                    "冻结取回"
                } else {
                    "冻结"
                },
                0,
            )
        } else if !black
            && self.single_window_mode()
            && self.live.as_ref().is_some_and(|live| {
                self.picker_open
                    || self.prep.is_some()
                    || self
                        .entry()
                        .is_none_or(|w| !desktop::same_window(w, &live.source))
            })
        {
            c.button([LEFT, 448, 332, 489], Resume, "继续投屏", 2)
        }
        if !black {
            c.button([344, 448, 503, 489], Black, "遮屏", 0)
        } else {
            c.txt(
                [LEFT, 448, 500, 489],
                "结束后会议屏恢复扩展桌面",
                13,
                FAINT,
                false,
                false,
            )
        }
        c.button([515, 448, RIGHT, 489], End, "结束投屏", 3)
    }
    fn presenter(&self, c: &mut Canvas) {
        if let Some(p) = self.prep.as_ref() {
            let crop = p.strategy == Strategy::Crop;
            let pending = crop && !p.crop_ready;
            let can = p.ready && !pending && !self.binding();
            let review = if self.direct_pending() {
                "正在连接…"
            } else if pending {
                "在预览上拖出展示范围"
            } else if self.first_project_review() {
                "会议屏已遮挡 · 仅本机可见"
            } else {
                "仅本机预览"
            };
            c.txt(
                [LEFT, 62, 420, 95],
                &self.label(&p.source),
                15,
                INK,
                true,
                false,
            );
            c.txt([422, 62, RIGHT, 95], review, 13, FAINT, false, true);
            c.round(SLOT, 0x101d30, 8);
            c.txt(SLOT, review, 14, WHITE, false, true);
            let y = if self.active() { 399 } else { 424 };
            c.button(
                [LEFT, y, 316, y + 39],
                Cancel,
                if self.direct_pending() {
                    "取消连接"
                } else {
                    "取消预览"
                },
                0,
            );
            if !self.direct_pending() {
                if crop {
                    c.button(
                        [326, y, 453, y + 39],
                        Redraw,
                        "重新框选",
                        if p.crop_ready && p.ready { 2 } else { 5 },
                    )
                }
                c.button(
                    [if crop { 463 } else { 326 }, y, RIGHT, y + 39],
                    Publish,
                    if pending {
                        "等待框选"
                    } else if !can {
                        "等待新画面…"
                    } else if self.holding() {
                        "确认切换窗口"
                    } else {
                        "确认投屏"
                    },
                    if can { 1 } else { 5 },
                );
            }
            if self.active() {
                self.on_air_actions(c)
            }
            return;
        }
        self.audience_line(c, 63);
        c.round(LIVE_FRAME, 0x101d30, 9);
        let black = self.gate.output == Output::Black;
        c.txt(
            LIVE_FRAME,
            if black {
                "观众看到黑屏"
            } else {
                "正在显示所选窗口"
            },
            15,
            WHITE,
            true,
            true,
        );
        if self.is_projecting() {
            c.button([LEFT, 400, 417, 436], Switch, "换窗口", 2);
            c.button([430, 400, RIGHT, 436], ShowController, "显示操作视图", 0);
        } else {
            let current = self.same_live_source();
            let pending = self.entry().is_some_and(|w| {
                self.live
                    .as_ref()
                    .is_none_or(|l| !desktop::same_window(w, &l.source))
            });
            c.link(
                [LEFT, 401, 266, 435],
                WindowMenu,
                "\u{e8ab}",
                "换窗口",
                false,
            );
            if current && !self.auto_paused() {
                c.link([266, 401, 365, 435], Preview, "\u{e7b3}", "本机预览", false);
                c.button([381, 399, 518, 437], FocusSource, "回到原窗口", 0)
            } else {
                let desc = if pending {
                    self.entry()
                        .map(|w| format!("待投 · {}", self.label(w)))
                        .unwrap_or_default()
                } else {
                    self.source_hint().into()
                };
                c.txt([272, 400, 426, 435], &desc, 12, FAINT, false, false);
                if self.single_window_mode() {
                    let available = self.entry().is_some();
                    c.button(
                        [433, 399, 551, 437],
                        Cast,
                        if !pending {
                            "继续投屏"
                        } else {
                            "切换投屏"
                        },
                        if available { 1 } else { 5 },
                    );
                    if available && !(current && self.auto_paused()) {
                        c.link(
                            [553, 401, RIGHT, 435],
                            Preview,
                            "\u{e7b3}",
                            "本机预览",
                            false,
                        )
                    }
                } else {
                    c.button(
                        [434, 399, RIGHT, 437],
                        Preview,
                        if self.holding() {
                            "预览并切换"
                        } else if self.strategy == Strategy::Crop {
                            "开始框选"
                        } else {
                            "移窗并预览"
                        },
                        if self.entry().is_some() { 1 } else { 5 },
                    );
                }
            }
            self.presenter_tools(c);
        }
        self.on_air_actions(c)
    }
    fn presenter_tools(&self, c: &mut Canvas) {
        // Auxiliary actions live in the rail, leaving the audience preview unobstructed.
        if self.gate.output == Output::Black {
            for (i, mode) in Strategy::ALL.iter().copied().enumerate() {
                let y = 316 + i as i32 * 38;
                c.button(
                    [17, y, 133, y + 34],
                    StrategyPick(mode),
                    mode.title(),
                    if self.strategy == mode { 2 } else { 0 },
                );
            }
        }
        if self.live.is_some() {
            c.link(
                [17, 316, 133, 351],
                Laser,
                "\u{e7c9}",
                if self.pen {
                    "光点开启"
                } else {
                    "光点关闭"
                },
                self.pen,
            );
            c.link(
                [17, 355, 133, 389],
                Color,
                "\u{e790}",
                ["红色", "琥珀", "蓝色"][self.ink],
                false,
            );
            c.link(
                [17, 393, 133, 429],
                Size,
                "\u{e71e}",
                if self.large { "醒目" } else { "标准" },
                false,
            );
        }
    }
    fn presenter_bar(&self, c: &mut Canvas) {
        frame(c, [0, 0, 520, 74], WHITE, BORDER, 12);
        let (label, fg) = self.presentation_status();
        c.round([12, 11, 104, 63], 0x101d30, 6);
        c.txt([13, 11, 103, 63], label, 12, WHITE, true, true);
        c.txt([116, 8, 230, 34], label, 12, fg, true, false);
        let who = self
            .live
            .as_ref()
            .map(|v| self.label(&v.source))
            .unwrap_or_else(|| {
                if self.holding() {
                    "已取回窗口".into()
                } else {
                    "会议屏".into()
                }
            });
        c.txt([116, 33, 222, 62], &who, 13, INK, true, false);
        symbol(c, 220, 21, Expand, "\u{e740}", false);
        if matches!(self.gate.output, Output::Live(_)) {
            c.button(
                [258, 18, 316, 56],
                if self.is_projecting() {
                    Switch
                } else if self.single_window_mode() {
                    QuickMenu
                } else {
                    Expand
                },
                "换窗",
                0,
            );
            c.button([321, 18, 376, 56], Freeze, "冻结", 0);
        } else if self.single_window_mode() && self.live.is_some() {
            c.button([258, 18, 376, 56], Resume, "继续投屏", 2)
        } else {
            c.button([258, 18, 376, 56], Expand, "选择窗口", 2)
        }
        if self.gate.output != Output::Black {
            c.button([381, 18, 437, 56], Black, "遮屏", 0)
        }
        c.button(
            [
                if self.gate.output == Output::Black {
                    381
                } else {
                    442
                },
                18,
                510,
                56,
            ],
            End,
            "结束",
            3,
        )
    }
}
