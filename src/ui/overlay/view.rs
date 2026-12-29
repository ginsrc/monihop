//! Quick panel rendering and hit geometry. Coordinates are logical pixels.
//! IDs passed back through Cmd always refer to the presented snapshots.
use crate::{
    app::Action,
    platform::{desktop::Screen, win::R},
    ui::{draw::Canvas, overlay::anchor::Dock},
};

pub const WIDTH: i32 = 392;
pub const HEIGHT: i32 = 368;
pub fn popup_height(page: Page, presenting: bool, loan: bool, mode: u8, switching: bool) -> i32 {
    if page == Page::Main && ((presenting && !switching) || (loan && mode == 1)) {
        256
    } else {
        HEIGHT
    }
}
pub const ROWS: usize = 4;
pub const BORROW_ROWS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Close,
    More,
    Back,
    Windows,
    Mode(u8),
    Screen(usize),
    Layout(u8),
    BorrowLayout(u8),
    Follow,
    Smart,
    Cast,
    Freeze,
    Black,
    End,
    Page(i8),
    Pick(usize),
    Refresh,
    Pin,
    Dock(Dock),
    Drag,
    Settings,
    Panel,
    Quit,
    Return,
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Windows,
    More,
}

pub struct Item {
    pub index: usize,
    pub hwnd: crate::platform::win::H,
    pub app: String,
    pub hint: String,
    pub screen: Option<usize>,
}

pub struct View<'a> {
    pub page: Page,
    pub dark: bool,
    pub mode: u8,
    pub screens: &'a [Screen],
    pub here: usize,
    pub selected: Option<usize>,
    pub receiver: usize,
    pub target: Option<usize>,
    pub items: &'a [Item],
    pub offset: usize,
    pub layout: u8,
    pub dock: u8,
    pub strategy: crate::app::Strategy,
    pub resizable: bool,
    pub follow: bool,
    pub smart: bool,
    pub smart_hint: Option<String>,
    pub loan: bool,
    pub borrowed: Option<Item>,
    pub live: Option<String>,
    pub frozen: bool,
    pub black: bool,
    pub busy: bool,
    pub pin: Option<Dock>,
    pub drag: bool,
    pub jump_key: String,
    pub note: &'a str,
}

impl View<'_> {
    fn current(&self) -> Option<&Item> {
        self.items
            .iter()
            .find(|item| Some(item.index) == self.selected)
    }
    fn name(&self, index: usize) -> String {
        match self.screens.get(index) {
            Some(s) if s.primary => "主屏".into(),
            Some(_) => format!("扩展屏 {}", index + 1),
            None => "未连接".into(),
        }
    }
    fn known(&self, index: usize) -> bool {
        self.screens.get(index).is_some_and(|s| {
            !s.id.is_empty() && self.screens.iter().filter(|other| other.id == s.id).count() == 1
        })
    }
    fn choice(&self, i: usize) -> Result<&'static str, &'static str> {
        if !self.known(i) {
            return Err("未识别");
        }
        let current = self.current();
        let same = current.is_some_and(|item| item.screen == Some(i));
        match self.mode {
            0 if current.is_none() => Err("待选窗口"),
            0 if same => Err("窗口在此"),
            0 if self.loan => Err("借用中"),
            0 => Ok(match self.layout {
                1 => "最大化",
                2 => "左半屏",
                3 => "右半屏",
                4 => "最小化",
                _ => "送到这里",
            }),
            1 if self.loan => Err("借用中"),
            1 if self.receiver == i => Ok("接收屏"),
            1 => Ok("借到这里"),
            2 if i == self.here => Err("当前屏"),
            2 => Ok("跳到这里"),
            3 if i == self.here => Err("操作屏"),
            3 if same => Err("窗口在此"),
            3 if Some(i) == self.target => Ok("会议屏"),
            3 => Ok("选为目标"),
            _ => Err("不可用"),
        }
    }
    fn rows(&self) -> Vec<&Item> {
        let borrowing = self.page == Page::Main && self.mode == 1;
        let mut rows: Vec<_> = self
            .items
            .iter()
            .filter(|w| !borrowing || w.screen != Some(self.receiver))
            .collect();
        rows.sort_by_key(|w| w.screen);
        rows
    }
    fn can_cast(&self) -> bool {
        !self.busy
            && !self.loan
            && self.current().is_some()
            && (!self.smart
                || ((self.smart_hint.is_some() || self.live.is_some()) && self.on_primary()))
            && self.target.is_some_and(|i| self.choice(i).is_ok())
    }
    fn on_primary(&self) -> bool {
        self.current()
            .and_then(|item| item.screen)
            .and_then(|i| self.screens.get(i))
            .is_some_and(|s| s.primary)
    }
}
const MODES: [&str; 4] = ["送窗口", "借窗口", "跳鼠标", "演示"];
const SYMBOLS: [&str; 4] = ["\u{e8a7}", "\u{e8ab}", "\u{e7c9}", "\u{e7f4}"];
const LAYOUTS: [(u8, &str); 5] = [
    (0, "保持"),
    (2, "左半屏"),
    (1, "最大化"),
    (3, "右半屏"),
    (4, "最小化"),
];

struct Colors {
    paper: u32,
    ink: u32,
    dim: u32,
    edge: u32,
    soft: u32,
    tint: u32,
    link: u32,
    muted: u32,
    danger: u32,
    wash: u32,
    positive: u32,
}

const LIGHT: Colors = Colors {
    paper: 0xffffff,
    ink: 0x16243c,
    dim: 0x536783,
    edge: 0xdce3ee,
    soft: 0xf1f4f9,
    tint: 0xe4edff,
    link: 0x194fcf,
    muted: 0x707e94,
    danger: 0xb62736,
    wash: 0xffedf0,
    positive: 0x067858,
};
const DARK: Colors = Colors {
    paper: 0x1c2432,
    ink: 0xf1f5ff,
    dim: 0xb4c2d7,
    edge: 0x384457,
    soft: 0x283343,
    tint: 0x213964,
    link: 0xaac6ff,
    muted: 0x99a8bc,
    danger: 0xffadb6,
    wash: 0x4c2733,
    positive: 0x65debd,
};
const BLUE: u32 = 0x2058de;
const WHITE: u32 = 0xffffff;

#[derive(Clone, Copy)]
enum Style {
    Bare,
    Soft,
    Tinted,
    Primary,
    Danger,
    Disabled,
}

struct Ui<'a> {
    c: &'a mut Canvas,
    p: &'static Colors,
}

fn inset([l, t, r, b]: R, n: i32) -> R {
    [l + n, t + n, r - n, b - n]
}

impl Ui<'_> {
    fn hot(&self, id: Cmd) -> bool {
        self.c.hover() == Some(Action::Quick(id))
    }
    fn hit(&mut self, r: R, id: Cmd) {
        self.c.add(r, Action::Quick(id))
    }
    fn button(&mut self, r: R, id: Cmd, title: &str, style: Style) {
        let p = self.p;
        let hot = self.hot(id);
        let (bg, fg) = match style {
            Style::Bare if !hot => (p.paper, p.dim),
            Style::Soft if !hot => (p.soft, p.ink),
            Style::Primary => (if hot { 0x0e46b8 } else { BLUE }, WHITE),
            Style::Danger if hot => (0xbc283e, WHITE),
            Style::Danger => (p.wash, p.danger),
            Style::Disabled => (p.soft, p.muted),
            _ => (p.tint, p.link),
        };
        self.c.round(r, bg, 7);
        self.c.txt(
            inset(r, 2),
            title,
            13,
            fg,
            matches!(style, Style::Primary | Style::Tinted | Style::Danger),
            true,
        );
        if !matches!(style, Style::Disabled) {
            self.hit(r, id)
        }
    }
    fn icon(&mut self, r: R, id: Cmd, icon: &str, enabled: bool) {
        let p = self.p;
        let color = if !enabled {
            p.muted
        } else if self.hot(id) {
            self.c.round(r, p.tint, 7);
            p.link
        } else {
            p.dim
        };
        self.c.glyph(r, icon, 14, color);
        if enabled {
            self.hit(r, id)
        }
    }
    fn toggle(&mut self, rect: R, cmd: Cmd, label: &str, checked: bool, enabled: bool) {
        let p = self.p;
        let [l, t, r, b] = rect;
        let y = (t + b) / 2;
        if enabled && self.hot(cmd) {
            self.c.round(rect, p.tint, 7)
        }
        let fg = if enabled { p.ink } else { p.muted };
        self.c
            .txt([l + 8, t, r - 48, b], label, 13, fg, false, false);
        let bg = if !enabled {
            p.edge
        } else if checked {
            BLUE
        } else {
            p.muted
        };
        self.c.round([r - 42, y - 9, r - 8, y + 9], bg, 9);
        let x = if checked { r - 24 } else { r - 40 };
        self.c.round([x, y - 7, x + 14, y + 7], WHITE, 7);
        if enabled {
            self.hit(rect, cmd)
        }
    }
    fn app(&mut self, item: &Item, x: i32, y: i32, size: i32) {
        let r = [x, y, x + size, y + size];
        if item.hwnd == 0 || !self.c.app_icon(item.hwnd, r) {
            self.c.round(r, self.p.tint, 6);
            self.c.glyph(r, "\u{e737}", size * 2 / 3, self.p.link);
        }
    }
    fn divider(&mut self, y: i32) {
        self.c.round([14, y, 378, y + 2], self.p.edge, 0)
    }
    fn header(&mut self, v: &View<'_>) {
        let p = self.p;
        let live = v.live.is_some() || v.busy;
        let windows = v.page == Page::Windows;
        if v.page != Page::Main {
            self.icon([10, 10, 44, 44], Cmd::Back, "\u{e72b}", true);
            let title = if windows && live {
                "选择待切换窗口"
            } else if windows {
                "选择窗口"
            } else {
                "快捷入口"
            };
            self.c.txt([52, 9, 205, 45], title, 15, p.ink, true, false);
            if windows {
                self.icon([307, 10, 341, 44], Cmd::Refresh, "\u{e72c}", true)
            }
        } else {
            if !live && !v.loan && matches!(v.mode, 0 | 3) {
                let action = [10, 9, 188, 46];
                if self.hot(Cmd::Windows) {
                    self.c.round(action, p.soft, 8)
                }
                if let Some(i) = v.current() {
                    self.app(i, 15, 16, 22);
                    self.c.txt([45, 9, 161, 46], &i.app, 14, p.ink, true, false);
                } else {
                    self.c.glyph([13, 9, 40, 46], "\u{e8ab}", 17, p.link);
                    self.c
                        .txt([45, 9, 161, 46], "选择窗口", 14, p.ink, true, false);
                }
                self.c.glyph([162, 9, 186, 46], "\u{e70d}", 11, p.dim);
                self.hit(action, Cmd::Windows)
            } else {
                crate::ui::art::logo(self.c, [14, 14, 40, 40]);
                self.c.txt(
                    [49, 9, 190, 45],
                    if live {
                        "演示控制"
                    } else if v.loan {
                        "正在借用"
                    } else {
                        "MoniHop"
                    },
                    15,
                    p.ink,
                    true,
                    false,
                );
            }
            self.icon([276, 10, 308, 44], Cmd::More, "\u{e712}", true);
            self.icon(
                [311, 10, 343, 44],
                Cmd::Settings,
                "\u{e713}",
                !v.busy && !live,
            );
        }
        if v.page != Page::More {
            let rect = [191, 10, 275, 44];
            if self.hot(Cmd::Panel) {
                self.c.round(rect, p.soft, 8)
            }
            self.c.glyph([193, 10, 217, 44], "\u{e740}", 13, p.dim);
            self.c
                .txt([219, 10, 273, 44], "完整面板", 12, p.dim, false, true);
            self.hit(rect, Cmd::Panel)
        }
        self.icon([347, 10, 381, 44], Cmd::Close, "\u{e711}", true);
    }
    fn tabs(&mut self, v: &View<'_>) {
        let p = self.p;
        self.c.round([14, 56, 378, 96], p.soft, 10);
        for (i, &label) in MODES.iter().enumerate() {
            let x = 16 + i as i32 * 90;
            let rect = [x, 59, x + 90, 93];
            let id = Cmd::Mode(i as u8);
            let selected = i == v.mode as usize;
            let enabled = !v.loan || i == 2 || i == 1;
            let fg = if !enabled {
                p.muted
            } else if selected || self.hot(id) {
                p.link
            } else {
                p.dim
            };
            if selected {
                self.c.round([x + 1, 60, x + 89, 94], p.edge, 8);
                self.c.round([x + 1, 59, x + 89, 92], p.paper, 8);
                self.c.round([x + 32, 91, x + 58, 93], BLUE, 1);
            } else if enabled && self.hot(id) {
                self.c.round(inset(rect, 1), p.tint, 8)
            }
            let offset = if i == 3 { 20 } else { 13 };
            self.c
                .glyph([x + offset, 59, x + offset + 17, 93], SYMBOLS[i], 14, fg);
            self.c.txt(
                [x + offset + 22, 59, x + 89, 93],
                label,
                13,
                fg,
                selected,
                false,
            );
            if enabled {
                self.hit(rect, id)
            }
        }
    }
    fn paging(&mut self, v: &View<'_>, count: usize, step: usize, y: i32) {
        if count <= step {
            return;
        }
        let prev = v.offset >= step;
        let next = v.offset.saturating_add(step) < count;
        self.icon([250, y, 282, y + 32], Cmd::Page(-1), "\u{e76b}", prev);
        self.c.txt(
            [283, y, 345, y + 32],
            &format!("{} / {}", v.offset / step + 1, count.div_ceil(step)),
            12,
            self.p.dim,
            false,
            true,
        );
        self.icon([346, y, 378, y + 32], Cmd::Page(1), "\u{e76c}", next);
    }
    fn screen(&mut self, v: &View<'_>, i: usize, r: R, caption: bool) {
        use crate::ui::art::{self, Face};
        let p = self.p;
        let cmd = Cmd::Screen(i);
        let choice = v.choice(i);
        let selected = matches!(v.mode, 3) && v.target == Some(i) || v.mode == 1 && v.receiver == i;
        let current = v.current().filter(|item| item.screen == Some(i));
        let enabled = choice.is_ok();
        let highlight = enabled && (self.hot(cmd) || selected);
        let label = choice.unwrap_or_else(|s| s);
        let face = match (v.mode, current) {
            (0, Some(item)) if v.known(i) => Face::Window(item.hwnd, 0),
            (2, _) if i == v.here => Face::Pointer,
            (0, _) if enabled => {
                Face::Target(label, (self.hot(cmd) || v.layout != 0).then_some(v.layout))
            }
            _ if enabled => Face::Target(label, None),
            _ => Face::Passive(label),
        };
        art::monitor(self.c, r, v.screens[i].primary, highlight, face);
        let [l, t, u, b] = r;
        let bottom = if caption {
            let mut title = v.name(i);
            if current.is_some() && v.mode == 0 && u - l >= 116 {
                title.push_str(" · 当前")
            }
            self.c.txt(
                [l, b + 10, u, b + 31],
                &title,
                12,
                if highlight { p.link } else { p.dim },
                true,
                true,
            );
            b + 31
        } else {
            self.c.round([l + 4, t + 4, l + 24, t + 20], p.paper, 4);
            self.c.txt(
                [l + 4, t + 4, l + 24, t + 20],
                &(i + 1).to_string(),
                11,
                p.ink,
                true,
                true,
            );
            b
        };
        if enabled {
            self.hit([l, t, u, bottom], cmd)
        }
    }

    fn map(&mut self, v: &View<'_>) {
        let p = self.p;
        if v.screens.len() < 2 {
            self.c.glyph([14, 134, 378, 168], SYMBOLS[3], 26, p.muted);
            self.c.txt(
                [14, 171, 378, 206],
                "请先连接独立扩展屏",
                14,
                p.dim,
                false,
                true,
            );
        } else if let Some(cards) = arrange(v.screens) {
            // Reserve a caption band only on horizontal desktops.
            let caption = cards
                .iter()
                .all(|a| cards.iter().all(|b| a == b || a[2] <= b[0] || b[2] <= a[0]));
            for (i, [l, t, r, b]) in cards.into_iter().enumerate() {
                let (t, b) = if caption {
                    (100 + (t - 107) * 93 / 100, 100 + (b - 107) * 93 / 100)
                } else {
                    (t, b)
                };
                self.screen(v, i, [l, t, r, b], caption)
            }
        } else {
            self.c
                .txt([15, 100, 232, 132], "选择目标屏", 13, p.ink, true, false);
            self.paging(v, v.screens.len(), LIST_SCREENS, 100);
            for (pos, (i, s)) in v
                .screens
                .iter()
                .enumerate()
                .skip(v.offset)
                .take(LIST_SCREENS)
                .enumerate()
            {
                let t = 134 + pos as i32 * 43;
                let result = v.choice(i);
                let dir = direction(v.screens.get(v.here), s);
                let label = format!(
                    "{} · {}    {} × {}      {}",
                    v.name(i),
                    dir,
                    s.area[2] - s.area[0],
                    s.area[3] - s.area[1],
                    result.unwrap_or_else(|e| e)
                );
                let style = if result.is_err() {
                    Style::Disabled
                } else if v.mode == 3 && v.target == Some(i) {
                    Style::Primary
                } else {
                    Style::Tinted
                };
                self.button([14, t, 378, t + 38], Cmd::Screen(i), &label, style)
            }
        }
    }
    fn footer(&mut self, v: &View<'_>, fallback: &str) {
        let (text, fg) = if v.note.is_empty() {
            (fallback, self.p.dim)
        } else {
            (v.note, self.p.ink)
        };
        self.c.txt([14, 332, 378, 365], text, 12, fg, false, true);
    }
    fn task(&mut self, v: &View<'_>) {
        let p = self.p;
        self.map(v);
        let tip = if let Some(Action::Quick(Cmd::Screen(i))) = self.c.hover() {
            v.screens.get(i).map(|s| {
                format!(
                    "{}   {} × {}",
                    v.name(i),
                    s.area[2] - s.area[0],
                    s.area[3] - s.area[1]
                )
            })
        } else {
            None
        };
        match v.mode {
            0 => {
                for (i, &(n, label)) in LAYOUTS.iter().enumerate() {
                    let x = 14 + i as i32 * 74;
                    let rect = [x, 272, x + 68, 325];
                    let id = Cmd::Layout(n);
                    let enabled = v.resizable || n == 0;
                    let selected = enabled && v.layout == n;
                    let active = enabled && (selected || self.hot(id));
                    let fg = if !enabled {
                        p.muted
                    } else if active {
                        p.link
                    } else {
                        p.dim
                    };
                    self.c.round(rect, if active { p.link } else { p.edge }, 8);
                    self.c.round(
                        inset(rect, 1),
                        if selected {
                            p.tint
                        } else if enabled {
                            p.paper
                        } else {
                            p.soft
                        },
                        7,
                    );
                    crate::ui::art::layout_icon(self.c, [x + 23, 278, x + 45, 299], n, fg);
                    self.c
                        .txt([x + 1, 300, x + 67, 322], label, 12, fg, selected, true);
                    if enabled {
                        self.hit(rect, id)
                    }
                }
                if v.note.is_empty() {
                    let msg = if v.current().is_none() {
                        "点左上角选择窗口"
                    } else if !v.resizable {
                        "固定窗口仅保持布局"
                    } else {
                        "点屏幕即送出，6 秒内可撤销"
                    };
                    self.c.txt(
                        [15, 331, 255, 364],
                        tip.as_deref().unwrap_or(msg),
                        12,
                        p.dim,
                        false,
                        false,
                    );
                    self.toggle(
                        [258, 331, 378, 364],
                        Cmd::Follow,
                        "鼠标同行",
                        v.follow,
                        true,
                    );
                } else {
                    self.footer(v, "")
                }
            }
            2 => {
                self.c.txt(
                    [19, 273, 241, 303],
                    &format!("下一屏   {}", v.jump_key),
                    14,
                    p.ink,
                    true,
                    false,
                );
                self.c.txt(
                    [19, 301, 241, 326],
                    "只移动鼠标，保留应用焦点",
                    12,
                    p.dim,
                    false,
                    false,
                );
                self.button(
                    [250, 280, 378, 321],
                    Cmd::Settings,
                    "快捷键管理",
                    Style::Tinted,
                );
                self.footer(v, tip.as_deref().unwrap_or(""));
            }
            _ => {
                if v.strategy == crate::app::Strategy::Mirror {
                    self.toggle(
                        [14, 274, 219, 315],
                        Cmd::Smart,
                        "智能匹配分辨率",
                        v.smart,
                        v.smart_hint.is_some() && (v.smart || v.on_primary()),
                    );
                    self.button(
                        [230, 275, 378, 320],
                        Cmd::Cast,
                        "立即投屏",
                        if v.can_cast() {
                            Style::Primary
                        } else {
                            Style::Disabled
                        },
                    );
                } else {
                    self.c.txt(
                        [18, 275, 197, 320],
                        v.strategy.title(),
                        14,
                        p.ink,
                        true,
                        false,
                    );
                    self.button(
                        [202, 275, 378, 320],
                        Cmd::Panel,
                        "展开并继续",
                        Style::Tinted,
                    );
                }
                let msg = if v.current().is_none() {
                    "点左上角选择要展示的窗口"
                } else if v.target.is_none() {
                    "先选会议屏，暂不投屏"
                } else if v.current().is_some_and(|i| i.screen == v.target) {
                    "应用在会议屏上，请换窗口或另选会议屏"
                } else if v.strategy != crate::app::Strategy::Mirror {
                    "在完整面板确认范围，收起不会切换模式"
                } else if v.smart {
                    v.smart_hint.as_deref().unwrap_or("匹配尺寸不可用")
                } else if !v.on_primary() {
                    "智能匹配需要主屏上的窗口"
                } else {
                    "同步整窗 · 仅展示所选窗口"
                };
                self.footer(v, msg)
            }
        }
    }
    fn receiver(&mut self, v: &View<'_>) {
        let p = self.p;
        let n = v.screens.len();
        if n == 0 {
            return;
        }
        if n <= 3
            && let Some(cards) = arrange(v.screens)
            && cards
                .iter()
                .all(|a| cards.iter().all(|b| a == b || a[2] <= b[0] || b[2] <= a[0]))
        {
            for (i, [l, t, r, b]) in cards.into_iter().enumerate() {
                let mid = (l + r) / 2;
                let h = (b - t).min(62);
                let half = ((r - l) / 2).min(58);
                self.screen(v, i, [mid - half, 168 - h, mid + half, 168], true)
            }
        } else {
            let i = v.receiver.min(n - 1);
            self.icon(
                [40, 124, 78, 163],
                Cmd::Screen((i + n - 1) % n),
                "\u{e76b}",
                n > 1,
            );
            self.c.txt(
                [80, 124, 310, 163],
                &format!("接收屏   {}", v.name(i)),
                14,
                p.link,
                true,
                true,
            );
            self.icon(
                [313, 124, 351, 163],
                Cmd::Screen((i + 1) % n),
                "\u{e76c}",
                n > 1,
            );
        }
        self.c
            .txt([16, 200, 102, 232], "借入布局", 13, p.ink, true, false);
        self.c.round([128, 198, 378, 234], p.soft, 8);
        for (i, name) in ["靠侧", "居中", "最大化"].iter().enumerate() {
            let x = 131 + i as i32 * 81;
            let cmd = Cmd::BorrowLayout(i as u8);
            let r = [x, 200, x + 81, 232];
            let selected = i == v.dock as usize;
            if selected || self.hot(cmd) {
                self.c.round(r, p.paper, 7)
            }
            self.c.txt(
                r,
                name,
                12,
                if selected || self.hot(cmd) {
                    p.link
                } else {
                    p.dim
                },
                selected,
                true,
            );
            self.hit(r, cmd);
        }
    }
    fn list(&mut self, v: &View<'_>, borrow: bool) {
        let p = self.p;
        let rows = v.rows();
        let (y, h, count) = if borrow {
            self.receiver(v);
            self.icon([14, 236, 48, 268], Cmd::Refresh, "\u{e72c}", true);
            let title = if v.note.is_empty() {
                format!("借到{} · {} 个窗口", v.name(v.receiver), rows.len())
            } else {
                v.note.to_owned()
            };
            self.c
                .txt([51, 236, 246, 268], &title, 12, p.dim, false, false);
            (271, 44, BORROW_ROWS)
        } else {
            self.divider(56);
            let text = v.live.as_ref().map_or_else(
                || format!("已打开的窗口 · {}", rows.len()),
                |name| format!("正在展示 · {name}"),
            );
            self.c
                .txt([16, 67, 247, 99], &text, 13, p.dim, false, false);
            (107, 54, ROWS)
        };
        self.paging(v, rows.len(), count, y - 35);
        if rows.is_empty() || v.offset >= rows.len() {
            self.c.txt(
                [15, y, 377, y + 58],
                if borrow {
                    "其他屏幕没有可借窗口"
                } else {
                    "没有可用窗口，请刷新重试"
                },
                13,
                p.dim,
                false,
                true,
            );
        }
        for (k, &item) in rows.iter().skip(v.offset).take(count).enumerate() {
            let t = y + k as i32 * h;
            let r = [14, t, 378, t + h - 3];
            let id = Cmd::Pick(item.index);
            let selected = !borrow && v.selected == Some(item.index);
            let accent = selected || self.hot(id);
            let label = item
                .screen
                .map(|i| v.name(i))
                .unwrap_or_else(|| "未定位".into());
            if accent {
                self.c.round(r, p.tint, 7)
            }
            self.app(item, 22, (r[1] + r[3]) / 2 - 11, 22);
            self.c.txt(
                [52, t, 186, t + h - 3],
                &item.app,
                13,
                if accent { p.link } else { p.ink },
                accent,
                false,
            );
            self.c.txt(
                [188, t, 337, t + h - 3],
                &format!("{} · {}", label, item.hint),
                12,
                p.dim,
                false,
                true,
            );
            if borrow || selected {
                self.c.glyph(
                    [338, t, 375, t + h - 3],
                    if borrow { SYMBOLS[1] } else { "\u{e73e}" },
                    15,
                    p.link,
                )
            }
            self.hit(r, id)
        }
        if !borrow {
            if v.live.is_some() {
                self.c.txt(
                    [15, 326, 250, 360],
                    "换窗口后需确认才会切换",
                    12,
                    p.dim,
                    false,
                    false,
                );
                self.button([254, 326, 378, 360], Cmd::End, "结束投屏", Style::Danger)
            } else {
                self.footer(v, "选择窗口后，再点目标屏")
            }
        }
    }
    fn loan(&mut self, top: i32) {
        let p = self.p;
        self.c.round([14, top, 378, top + 54], p.soft, 9);
        self.c.txt(
            [25, top, 153, top + 54],
            "已借入一个窗口",
            13,
            p.ink,
            true,
            false,
        );
        self.button(
            [155, top + 9, 236, top + 45],
            Cmd::Return,
            "送回",
            Style::Primary,
        );
        self.button(
            [246, top + 9, 368, top + 45],
            Cmd::Keep,
            "留在这里",
            Style::Tinted,
        );
    }
    fn borrowed(&mut self, v: &View<'_>) {
        let p = self.p;
        self.c.round([14, 110, 378, 174], p.tint, 10);
        if let Some(item) = v.borrowed.as_ref() {
            self.app(item, 27, 126, 32);
            self.c
                .txt([72, 117, 358, 144], &item.app, 15, p.ink, true, false);
            let origin = item
                .screen
                .map(|i| format!("借自{}", v.name(i)))
                .unwrap_or_else(|| "原屏未连接".into());
            self.c
                .txt([72, 143, 358, 165], &origin, 12, p.dim, false, false);
        }
        self.button([14, 185, 191, 223], Cmd::Keep, "留在这里", Style::Soft);
        self.button(
            [200, 185, 378, 223],
            Cmd::Return,
            "送回原屏",
            Style::Primary,
        );
        self.c.txt(
            [14, 227, 378, 252],
            if v.note.is_empty() {
                "送回后恢复原位置，编辑内容保留"
            } else {
                v.note
            },
            12,
            p.dim,
            false,
            true,
        )
    }
    fn more(&mut self, v: &View<'_>) {
        let p = self.p;
        self.divider(54);
        let busy = v.live.is_some() || v.busy;
        self.button(
            [14, 65, 192, 102],
            Cmd::Back,
            if busy { "演示控制" } else { "简约面板" },
            Style::Tinted,
        );
        self.button([199, 65, 378, 102], Cmd::Panel, "完整面板", Style::Soft);
        let label = format!("悬浮入口 · {}", v.name(v.here));
        let pin_enabled = v.known(v.here) && !busy;
        self.toggle(
            [14, 108, 378, 146],
            Cmd::Pin,
            &label,
            v.pin.is_some(),
            pin_enabled,
        );
        let position = v.pin.map_or_else(
            || "位置   未启用".to_owned(),
            |dock| format!("位置   {}", dock.label()),
        );
        self.c.txt(
            [22, 151, 265, 185],
            &position,
            13,
            if pin_enabled && v.pin.is_some() {
                p.ink
            } else {
                p.muted
            },
            false,
            false,
        );
        let default = Dock::default();
        self.button(
            [274, 151, 371, 185],
            Cmd::Dock(default),
            "恢复默认",
            if pin_enabled && v.pin.is_some_and(|dock| dock != default) {
                Style::Tinted
            } else {
                Style::Disabled
            },
        );
        self.toggle([14, 191, 378, 229], Cmd::Drag, "拖拽投放", v.drag, !busy);
        self.divider(236);
        if v.loan {
            self.loan(246)
        } else if busy {
            self.button([14, 249, 378, 289], Cmd::End, "结束投屏", Style::Danger);
        } else {
            self.button([14, 247, 192, 287], Cmd::Settings, "设置中心", Style::Soft);
            self.button([199, 247, 378, 287], Cmd::Quit, "退出 MoniHop", Style::Bare)
        }
        let fallback = if busy {
            "演示期间，悬浮入口和拖拽投放自动隐藏"
        } else if v.loan {
            "请先送回窗口，或选择留在这里"
        } else if v.pin.is_some() {
            "拖到屏幕任意一边松开，沿边滑动可调整位置"
        } else {
            "开启悬浮入口后，单击图标即可打开简约面板"
        };
        let text = if v.note.is_empty() { fallback } else { v.note };
        self.c
            .txt([14, 309, 378, 352], text, 12, p.dim, false, true)
    }
    fn meeting(&mut self, v: &View<'_>) {
        let p = self.p;
        let (state, fg) = if v.busy {
            ("正在连接", p.link)
        } else if v.black {
            ("已遮屏", p.danger)
        } else if v.frozen {
            ("已冻结", p.dim)
        } else {
            ("正在投屏", p.positive)
        };
        self.c.round([14, 60, 378, 153], p.soft, 11);
        self.c.round([27, 77, 35, 85], fg, 4);
        self.c.txt([43, 67, 186, 95], state, 13, fg, true, false);
        let screen = v.target.map(|i| v.name(i)).unwrap_or_default();
        self.c.txt(
            [201, 67, 365, 95],
            &format!("{} · 同步整窗", screen),
            12,
            p.dim,
            false,
            true,
        );
        self.c.txt(
            [28, 96, 257, 115],
            if v.black {
                "观众看到黑屏"
            } else {
                "观众正在看"
            },
            11,
            p.dim,
            false,
            false,
        );
        self.c.txt(
            [28, 114, 262, 145],
            v.live.as_deref().unwrap_or("正在获取窗口画面"),
            15,
            p.ink,
            true,
            false,
        );
        if !v.busy {
            self.button([268, 100, 366, 139], Cmd::Windows, "换窗口", Style::Tinted);
            self.button(
                [14, 168, 128, 211],
                Cmd::Freeze,
                if v.frozen { "继续" } else { "冻结" },
                if v.black {
                    Style::Disabled
                } else {
                    Style::Soft
                },
            );
            self.button(
                [139, 168, 253, 211],
                Cmd::Black,
                "遮屏",
                if v.black {
                    Style::Disabled
                } else {
                    Style::Soft
                },
            );
            self.button([264, 168, 378, 211], Cmd::End, "结束投屏", Style::Danger);
            if v.current().is_some() {
                self.divider(225);
                let title = v.current().map_or_else(
                    || "选择要切换的窗口".to_string(),
                    |i| format!("待切换 · {}", i.app),
                );
                self.c
                    .txt([17, 235, 374, 269], &title, 13, p.ink, true, false);
                self.button(
                    [14, 276, 378, 317],
                    Cmd::Cast,
                    "切换投屏",
                    if v.can_cast() {
                        Style::Primary
                    } else {
                        Style::Disabled
                    },
                );
            }
        } else {
            self.button([14, 168, 378, 211], Cmd::End, "结束投屏", Style::Danger);
        }
        let msg = if v.black {
            "重新选择窗口并确认后恢复展示"
        } else {
            "收起控制面板不会结束投屏"
        };
        if v.busy || v.current().is_none() {
            self.c.txt(
                [14, 217, 378, 250],
                if v.note.is_empty() { msg } else { v.note },
                12,
                p.dim,
                false,
                true,
            )
        } else {
            self.footer(v, msg)
        }
    }
}

fn direction(here: Option<&Screen>, s: &Screen) -> &'static str {
    let Some(h) = here else { return "其他屏" };
    if h == s {
        return "这里";
    }
    let diff = |axis: usize| {
        s.area[axis] as i64 + s.area[axis + 2] as i64
            - h.area[axis] as i64
            - h.area[axis + 2] as i64
    };
    let (x, y) = (diff(0), diff(1));
    if x.abs() > y.abs() {
        if x > 0 { "右侧" } else { "左侧" }
    } else if y > 0 {
        "下方"
    } else {
        "上方"
    }
}

pub fn paint(c: &mut Canvas, v: &View<'_>) {
    let mut ui = Ui {
        c,
        p: if v.dark { &DARK } else { &LIGHT },
    };
    ui.c.round([0, 0, WIDTH + 1, HEIGHT + 1], ui.p.paper, 0);
    ui.header(v);
    match v.page {
        Page::More => ui.more(v),
        Page::Windows => ui.list(v, false),
        Page::Main if v.live.is_some() || v.busy => ui.meeting(v),
        Page::Main => {
            ui.tabs(v);
            if v.loan && v.mode != 2 {
                ui.borrowed(v)
            } else if v.mode == 1 {
                ui.list(v, true);
            } else {
                ui.task(v);
            }
        }
    }
}

const LIST_SCREENS: usize = 3;

pub fn page_len(screens: &[Screen]) -> usize {
    if arrange(screens).is_none() {
        LIST_SCREENS
    } else {
        screens.len().max(1)
    }
}

// Each separated pair remains separated on that axis. Keep partial overlaps
// proportional, but cap physical gaps, which can span thousands of pixels.
fn pack(screens: &[Screen], axis: usize, scale: f64, span: i32) -> Option<Vec<[i32; 2]>> {
    let mut order: Vec<_> = (0..screens.len()).collect();
    order.sort_by_key(|&i| screens[i].area[axis]);
    let mut bounds = vec![[0; 2]; screens.len()];
    let mut used = 0;
    for (rank, &i) in order.iter().enumerate() {
        let edge = screens[i].area;
        let wide = edge[2] as i64 - edge[0] as i64 >= edge[3] as i64 - edge[1] as i64;
        let length = edge[axis + 2] as f64 - edge[axis] as f64;
        let (min, max) = match (wide, axis) {
            (true, 0) => (90, 208),
            (true, _) => (60, 122),
            (false, 0) => (70, 108),
            (false, _) => (78, 148),
        };
        let size = ((length * scale).round() as i32).clamp(min, max);
        let mut pos = 0;
        for &j in &order[..rank] {
            let prev = screens[j].area;
            let [lo, hi] = bounds[j];
            let gap = edge[axis] as f64 - prev[axis + 2] as f64;
            let next = if gap >= 0. {
                hi + 10 + ((gap * scale).round() as i32).min(6)
            } else {
                let fraction = (edge[axis] as f64 - prev[axis] as f64)
                    / (prev[axis + 2] as f64 - prev[axis] as f64);
                lo + (fraction * (hi - lo) as f64).round() as i32
            };
            pos = pos.max(next);
        }
        bounds[i] = [pos, pos + size];
        used = used.max(pos + size);
        if used > span {
            return None;
        }
    }
    let margin = (span - used) / 2;
    for pair in &mut bounds {
        pair[0] += margin;
        pair[1] += margin
    }
    Some(bounds)
}

pub(crate) fn arrange(screens: &[Screen]) -> Option<Vec<R>> {
    if screens.is_empty() || screens.len() > 4 {
        return None;
    }
    for (i, s) in screens.iter().enumerate() {
        let [l, t, r, b] = s.area;
        if l >= r
            || t >= b
            || screens[..i].iter().any(|o| {
                let [x, y, u, v] = o.area;
                l < u && x < r && t < v && y < b
            })
        {
            return None;
        }
    }
    // Fit at one scale, preserving monitor proportions except at the legibility floor.
    let mut lower = 0.;
    let mut upper = 1.;
    let mut fit = None;
    for _ in 0..18 {
        let scale = (lower + upper) * 0.5;
        if let (Some(xs), Some(ys)) = (pack(screens, 0, scale, 344), pack(screens, 1, scale, 148)) {
            lower = scale;
            fit = Some(
                xs.into_iter()
                    .zip(ys)
                    .map(|([l, r], [t, b])| [l + 24, t + 107, r + 24, b + 107])
                    .collect(),
            );
        } else {
            upper = scale
        }
    }
    fit
}

#[cfg(test)]
mod tests;
