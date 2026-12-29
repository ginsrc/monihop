//! The settings center keeps keyboard order, hover and action targets in the
//! same DIP geometry. No passive listeners are installed to record keys.
use crate::app::*;
use crate::config::{Section, Setting};
use crate::input::hotkeys::Hotkey;
use crate::input::shortcut_policy::{HEIGHT, WIDTH};
use crate::platform::win::*;
use crate::ui::art;
use crate::ui::draw::*;
use crate::ui::overlay::anchor::Dock;
use crate::windowing::borrow::{Borrow, Hit};
const ORDER: [Hotkey; 4] = [
    Hotkey::Next,
    Hotkey::Previous,
    Hotkey::Primary,
    Hotkey::Borrow,
];
const SECTIONS: [(Section, &str, &str); 7] = [
    (Section::General, "通用与外观", "\u{e713}"),
    (Section::Entry, "浮窗与入口", "\u{e8a7}"),
    (Section::Mouse, "窗口与鼠标", "\u{e962}"),
    (Section::Displays, "屏幕与规则", "\u{e7f4}"),
    (Section::Present, "演示与隐私", "\u{e8b2}"),
    (Section::Keys, "快捷键管理", "\u{e765}"),
    (Section::Info, "关于与诊断", "\u{e946}"),
];
pub(crate) fn name(key: Hotkey) -> &'static str {
    match key {
        Hotkey::Next => "跳到下一屏",
        Hotkey::Previous => "跳到上一屏",
        Hotkey::Primary => "回到主屏",
        Hotkey::Borrow => "借窗口",
    }
}
fn row(i: usize) -> i32 {
    106 + i as i32 * 68
}
pub(crate) fn controls(b: &Borrow) -> Vec<(Hit, R)> {
    use Setting as T;
    let p = &b.prefs;
    let mut v = Vec::with_capacity(23);
    let togg = |y| [581, y, 666, y + 40];
    let pref = Hit::Pref;
    match p.section {
        Section::General => {
            v.push((pref(T::Startup), togg(112)));
            v.push((pref(T::Tray(false)), [448, 180, 555, 214]));
            v.push((pref(T::Tray(true)), [557, 180, 666, 214]));
            for i in 0..3 {
                let x = 395 + 91 * i;
                v.push((pref(T::Theme(i as u8)), [x, 337, x + 89, 371]));
            }
            v.push((pref(T::Brief), togg(398)));
        }
        Section::Entry => {
            v.push((pref(T::Screen), [550, 97, 669, 139]));
            v.push((pref(T::Pin), togg(188)));
            if p.pinned.is_some() {
                v.push((pref(T::ResetDock), [566, 251, 666, 287]));
            }
            v.push((pref(T::Drag), togg(310)));
            v.push((Hit::Grip(true), [448, 375, 555, 409]));
            v.push((Hit::Grip(false), [557, 375, 666, 409]));
        }
        Section::Mouse => {
            for (i, n) in [0, 2, 1, 3, 4].into_iter().enumerate() {
                let x = 174 + 103 * i as i32;
                v.push((pref(T::Layout(n)), [x, 108, x + 95, 170]));
            }
            v.push((pref(T::Follow), togg(183)));
            for i in 0..3 {
                let x = 395 + 91 * i;
                v.push((pref(T::Borrow(i as u8)), [x, 252, x + 89, 286]));
            }
            v.push((Hit::Relative(false), [448, 350, 555, 384]));
            v.push((Hit::Relative(true), [557, 350, 666, 384]));
        }
        Section::Displays => v.push((pref(T::Screen), [554, 90, 670, 127])),
        Section::Keys => {
            for (i, k) in ORDER.into_iter().enumerate() {
                let y = row(i);
                v.push((Hit::Bind(k), [384, y + 13, 558, y + 53]));
                if b.keys.configured(k) {
                    v.push((Hit::Clear(k), [560, y + 13, 613, y + 53]));
                }
                if matches!(k, Hotkey::Borrow | Hotkey::Next) {
                    v.push((Hit::Reset(k), [615, y + 13, 671, y + 53]));
                }
            }
        }
        Section::Present => {
            for (i, m) in Strategy::ALL.into_iter().enumerate() {
                let x = 177 + 168 * i as i32;
                v.push((pref(T::DefaultMode(m)), [x, 113, x + 164, 148]));
            }
            v.push((pref(T::Controls), togg(174)));
        }
        Section::Info => {
            v.push((pref(T::Update), [526, 183, 666, 223]));
            v.push((pref(T::Diagnostics), [174, 405, 681, 443]));
        }
    }
    for (i, (s, _, _)) in SECTIONS.iter().enumerate() {
        let y = 71 + i as i32 * 45;
        v.push((pref(T::Section(*s)), [11, y, 139, y + 41]));
    }
    v.push((Hit::Close, [651, 13, 687, 49]));
    v.push((Hit::Panel, [11, 452, 139, 492]));
    v
}
fn card(c: &mut Canvas, t: i32, b: i32, ys: &[i32]) {
    c.round([173, t, 683, b], BORDER, 11);
    c.round([174, t + 1, 682, b - 1], WHITE, 10);
    for y in ys {
        c.round([188, *y, 668, *y + 1], BORDER, 0)
    }
}
fn title(c: &Canvas, y: i32, text: &str) {
    c.txt([174, y, 677, y + 27], text, 14, INK, true, false)
}
fn field(c: &Canvas, y: i32, text: &str, extra: &str) {
    if extra.is_empty() {
        c.txt([189, y - 20, 408, y + 20], text, 14, INK, true, false)
    } else {
        c.txt([189, y - 24, 541, y], text, 14, INK, true, false);
        c.txt([189, y, 562, y + 24], extra, 12, FAINT, false, false)
    }
}
fn detail(c: &Canvas, y: i32, text: &str) {
    c.txt([379, y - 19, 663, y + 19], text, 13, FAINT, false, true)
}
fn status(c: &Canvas, y: i32, text: &str) {
    c.txt([175, y, 680, y + 28], text, 13, FAINT, false, false)
}
fn track(c: &mut Canvas, t: i32) {
    c.round([444, t - 3, 670, t + 37], BG, 10)
}
fn dock_preview(dock: Dock) -> [i32; 2] {
    let fraction = |span: i32| (span * i32::from(dock.at) + 5000) / 10000;
    let (l, t, r, b) = (194, 85, 293, 123);
    match dock.edge {
        0 => [l + fraction(r - l), t],
        1 => [r, t + fraction(b - t)],
        2 => [l + fraction(r - l), b],
        _ => [l, t + fraction(b - t)],
    }
}
fn content(a: &App, c: &mut Canvas) {
    let b = &a.borrow;
    let p = &b.prefs;
    match p.section {
        Section::General => {
            title(c, 66, "启动与关闭");
            card(c, 99, 288, &[164, 229]);
            field(
                c,
                132,
                "登录 Windows 时启动",
                if p.startup.is_some() {
                    "启动后驻留托盘，不自动打开面板。"
                } else {
                    "当前无法确认登录项，请检查其他安装版本。"
                },
            );
            field(c, 197, "单击托盘图标", "");
            track(c, 180);
            field(c, 258, "关闭面板", "");
            detail(c, 258, "收起到托盘，继续当前操作");
            title(c, 294, "外观与反馈");
            card(c, 323, 449, &[385]);
            field(c, 354, "主题", "");
            c.round([391, 334, 671, 374], BG, 10);
            field(c, 417, "显示操作成功提示", "仍保留撤销提示和所有错误提示。")
        }
        Section::Entry | Section::Displays => {
            c.round([173, 66, 683, 166], BG, 12);
            if let Some(screen) = a.screens.get(p.screen) {
                art::monitor(
                    c,
                    [189, 80, 314, 144],
                    screen.primary,
                    false,
                    art::Face::Empty,
                );
                if let Some(dock) = p.pinned {
                    let [x, y] = dock_preview(dock);
                    c.round([x - 2, y - 2, x + 18, y + 18], 0xfefefe, 5);
                    art::logo(c, [x, y, x + 16, y + 16])
                }
                let [l, t, r, d] = screen.area;
                c.txt(
                    [332, 84, 549, 113],
                    &screen_name(p.screen, screen),
                    15,
                    INK,
                    true,
                    false,
                );
                c.txt(
                    [332, 114, 549, 142],
                    &format!("{} × {}   ·   {}%", r - l, d - t, screen.dpi() * 100 / 96),
                    13,
                    FAINT,
                    false,
                    false,
                )
            } else {
                c.txt(
                    [193, 85, 540, 131],
                    "屏幕已断开，请重新打开设置。",
                    14,
                    RED,
                    true,
                    false,
                )
            }
            if p.section == Section::Entry {
                card(c, 177, 424, &[238, 300, 363]);
                field(c, 207, "悬浮入口", "单击打开简约面板，右键管理入口。");
                if let Some(dock) = p.pinned {
                    field(
                        c,
                        269,
                        "停靠位置",
                        "拖动桌面上的悬浮入口，松手后吸附到最近的屏幕边缘。",
                    );
                    c.txt([267, 245, 549, 269], &dock.label(), 13, BLUE, true, false)
                } else {
                    field(c, 269, "停靠位置", "开启悬浮入口后，可沿屏幕四边自由拖动。");
                }
                field(c, 331, "拖拽投放", "拖动标题栏时显示，滑入入口才展开。");
                field(c, 392, "借窗唤出", "上下拖调位置，向内拉借窗。");
                track(c, 375)
            } else {
                title(c, 180, "当前屏幕");
                card(c, 214, 342, &[277]);
                field(c, 245, "设备识别", "");
                detail(
                    c,
                    245,
                    if a.screens.get(p.screen).is_some_and(|s| {
                        !s.id.is_empty() && a.screens.iter().filter(|x| x.id == s.id).count() == 1
                    }) {
                        "设备标识唯一"
                    } else {
                        "无法确认，暂停自动操作"
                    },
                );
                field(c, 309, "桌面排列", "");
                detail(
                    c,
                    309,
                    &format!("{} 块屏幕 · 跟随 Windows", a.screens.len()),
                );
                title(c, 359, "新窗口自动投放");
                status(
                    c,
                    395,
                    "1.x 规则暂未迁移。应用打开时仍由 Windows 安排位置。",
                );
            }
        }
        Section::Mouse => {
            title(c, 66, "送窗口 · 投放布局");
            card(c, 176, 304, &[236]);
            field(c, 203, "鼠标同行", "送窗后将指针移到目标屏。");
            field(c, 269, "借入布局", "");
            c.round([391, 249, 671, 289], BG, 10);
            title(c, 310, "跳鼠标");
            card(c, 340, 445, &[395]);
            field(c, 367, "快捷键落点", "");
            track(c, 350);
            field(c, 420, "切换顺序", "");
            detail(c, 420, "从左到右 · 同列先上后下");
        }
        Section::Present => {
            title(c, 66, "默认投屏方式");
            c.round([173, 109, 683, 152], BG, 10);
            card(c, 163, 280, &[224]);
            field(c, 194, "操作屏显示控制条", "收起面板后保留演示控制。");
            field(c, 252, "智能匹配分辨率", "");
            detail(c, 252, "同步整窗时按次选择");
            title(c, 292, "共享边界");
            card(c, 324, 449, &[366, 407]);
            for (i, (name, t)) in [
                ("可见内容", "仅展示所选窗口或选区"),
                ("窗口最小化", "保留最后一帧"),
                ("来源关闭或失败", "遮屏，等待重新选择"),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 345 + i as i32 * 41;
                field(c, y, name, "");
                detail(c, y, t)
            }
        }
        Section::Keys => {
            title(c, 66, "全局快捷键");
            c.txt(
                [482, 65, 682, 93],
                "点击按键修改 · Esc 取消",
                12,
                FAINT,
                false,
                true,
            );
            card(c, 103, 379, &[173, 241, 309]);
            for (i, k) in ORDER.into_iter().enumerate() {
                let y = row(i);
                let icon = ["\u{e72a}", "\u{e72b}", "\u{e7f4}", "\u{e8ab}"][i];
                c.glyph([186, y, 213, y + 67], icon, 17, FAINT);
                c.txt([223, y, 378, y + 67], name(k), 14, INK, true, false)
            }
            status(c, 396, "录制时暂停快捷操作。已占用的组合键会提示冲突。");
        }
        Section::Info => {
            c.round([173, 66, 683, 158], BG, 12);
            art::logo(c, [191, 88, 237, 134]);
            c.txt([251, 77, 660, 110], "MoniHop · 跃屏", 18, INK, true, false);
            c.txt(
                [251, 110, 660, 140],
                &format!(
                    "版本 {}  ·  Windows x64  ·  {}",
                    env!("CARGO_PKG_VERSION"),
                    a.updater.edition()
                ),
                13,
                FAINT,
                false,
                false,
            );
            let update = a.updater.view();
            card(c, 168, 241, &[]);
            c.txt([190, 174, 515, 201], &update.title, 14, INK, true, false);
            c.txt(
                [190, 201, 520, 229],
                &update.detail,
                12,
                if update.warning { RED } else { FAINT },
                false,
                false,
            );
            if let Some(p) = update.progress {
                c.round([190, 230, 510, 233], PALE, 1);
                if p > 0 {
                    c.round([190, 230, 190 + 320 * i32::from(p) / 100, 233], BLUE, 1);
                }
            }
            card(c, 253, 395, &[300, 347]);
            field(c, 276, "显示设备", "");
            detail(c, 276, &format!("{} 块屏幕", a.screens.len()));
            field(c, 323, "快捷键", "");
            detail(
                c,
                323,
                &format!(
                    "已设置 {} 个 · 已注册 {} 个",
                    ORDER.iter().filter(|k| b.keys.configured(**k)).count(),
                    ORDER.iter().filter(|k| b.keys.registered(**k)).count()
                ),
            );
            field(c, 371, "窗口跟踪", "");
            detail(
                c,
                371,
                if a.quick.track_ok {
                    "可用"
                } else {
                    "不可用，请手动选窗"
                },
            );
        }
    }
}
fn paint_control(c: &mut Canvas, a: &App, id: Hit, r: R) {
    use Setting as T;
    let b = &a.borrow;
    let p = &b.prefs;
    let hot = b.hot == Some(id);
    let [l, t, right, bottom] = r;
    match id {
        Hit::Panel | Hit::Pref(T::Section(_)) => {
            let (icon, caption, selected) = if let Hit::Pref(T::Section(s)) = id {
                let (_, label, icon) = SECTIONS.iter().find(|row| row.0 == s).unwrap();
                (*icon, *label, s == p.section)
            } else {
                ("\u{e72b}", "返回面板", false)
            };
            if selected || hot {
                c.round(r, if selected { PALE } else { BORDER }, 8)
            }
            if selected {
                c.round([l, t + 12, l + 3, t + 29], BLUE, 1)
            }
            let fg = if selected { BLUE } else { FAINT };
            c.glyph([l + 4, t, l + 30, bottom], icon, 15, fg);
            c.txt([l + 37, t, right, bottom], caption, 13, fg, selected, false)
        }
        Hit::Close => {
            if hot {
                c.round(r, PALE, 7)
            }
            c.glyph(r, "\u{e8bb}", 14, FAINT);
        }
        Hit::Bind(k) => {
            let on = b.binding == Some(k);
            let assigned = b.keys.configured(k);
            let failed = assigned && !b.keys.registered(k);
            let title = if on {
                "按下组合键…".into()
            } else if assigned {
                b.keys.label(k)
            } else {
                "＋  设置".into()
            };
            c.round(
                r,
                if on {
                    BLUE
                } else if hot || assigned {
                    PALE
                } else {
                    BG
                },
                8,
            );
            c.txt(
                r,
                &title,
                13,
                if on {
                    WHITE
                } else if failed {
                    RED
                } else {
                    BLUE
                },
                assigned || on,
                true,
            )
        }
        Hit::Reset(_) | Hit::Clear(_) => {
            let clear = matches!(id, Hit::Clear(_));
            if hot {
                c.round(r, PALE, 8)
            }
            c.txt(
                r,
                if clear { "清除" } else { "默认" },
                12,
                if clear && hot {
                    RED
                } else if hot {
                    BLUE
                } else {
                    FAINT
                },
                false,
                true,
            )
        }
        Hit::Pref(T::Startup | T::Brief | T::Pin | T::Follow | T::Controls | T::Drag) => {
            let on = match id {
                Hit::Pref(T::Startup) => p.startup,
                Hit::Pref(T::Brief) => Some(p.brief),
                Hit::Pref(T::Pin) => Some(p.pinned.is_some()),
                Hit::Pref(T::Follow) => Some(a.follow),
                Hit::Pref(T::Controls) => Some(p.controls),
                _ => Some(a.drag),
            };
            let Some(on) = on else {
                c.txt(r, "不可用", 12, FAINT, false, true);
                return;
            };
            let y = t + 10;
            c.round(
                [right - 37, y, right, y + 20],
                if on {
                    BLUE
                } else if hot {
                    FAINT
                } else {
                    0xb2bfd2
                },
                10,
            );
            let x = right - if on { 17 } else { 34 };
            let dark = c.dark();
            c.set_dark(false);
            c.round([x, y + 3, x + 14, y + 17], WHITE, 7);
            c.set_dark(dark)
        }
        Hit::Pref(T::Layout(i)) => {
            let active = a.layout == i;
            c.round(r, if active || hot { BLUE } else { BORDER }, 9);
            c.round(
                [l + 1, t + 1, right - 1, bottom - 1],
                if active { PALE } else { WHITE },
                8,
            );
            let fg = if active || hot { BLUE } else { FAINT };
            art::layout_icon(c, [l + 37, t + 9, l + 58, t + 28], i, fg);
            c.txt(
                [l, t + 30, right, bottom],
                ["保持", "最大化", "左半屏", "右半屏", "最小化"][i as usize],
                13,
                fg,
                active,
                true,
            );
        }
        Hit::Pref(T::ResetDock) => {
            c.round(r, if hot { PALE } else { BG }, 8);
            c.txt(r, "恢复默认", 13, BLUE, false, true)
        }
        Hit::Pref(T::Update) => {
            let update = a.updater.view();
            let label = match update.progress {
                Some(100) => "正在校验…".into(),
                Some(n) => format!("下载中  {n}%"),
                None => update.action.to_owned(),
            };
            c.round(
                r,
                if update.busy {
                    BG
                } else if hot {
                    0x174bc6
                } else {
                    BLUE
                },
                8,
            );
            c.txt(
                r,
                &label,
                14,
                if update.busy { FAINT } else { WHITE },
                true,
                true,
            );
        }
        Hit::Pref(T::Screen | T::Diagnostics) => {
            c.round(r, if hot { PALE } else { WHITE }, 8);
            c.txt(
                r,
                if id == Hit::Pref(T::Diagnostics) {
                    "查看状态摘要"
                } else if a.screens.len() < 2 {
                    "当前屏幕"
                } else {
                    "切换屏幕  ›"
                },
                13,
                BLUE,
                false,
                true,
            )
        }
        _ => {
            let (on, label) = match id {
                Hit::Relative(v) => (
                    b.keys.relative() == v,
                    if v { "相对位置" } else { "屏幕中央" },
                ),
                Hit::Grip(v) => (b.keys.grip() == v, if v { "常驻把手" } else { "仅快捷键" }),
                Hit::Pref(T::Tray(v)) => {
                    (p.tray_full == v, if v { "完整面板" } else { "简约面板" })
                }
                Hit::Pref(T::Theme(v)) => (p.theme == v, ["跟随系统", "浅色", "深色"][v as usize]),
                Hit::Pref(T::Borrow(v)) => {
                    (b.keys.layout() == v, ["靠侧", "居中", "最大化"][v as usize])
                }
                Hit::Pref(T::DefaultMode(mode)) => (mode == p.strategy, mode.title()),
                _ => return,
            };
            if on || hot {
                c.round(r, if on { WHITE } else { PALE }, 7)
            }
            c.txt(r, label, 13, if on || hot { BLUE } else { FAINT }, on, true)
        }
    }
}
pub(crate) fn paint(a: &App, dc: H) {
    let b = &a.borrow;
    let mut c = Canvas::start_width(b.menu, dc, None, WIDTH);
    c.set_dark(a.quick.dark);
    c.round([0, 0, WIDTH + 1, HEIGHT + 2], WHITE, 0);
    c.round([0, 0, 150, HEIGHT + 2], BG, 0);
    c.round([149, 0, 150, HEIGHT + 2], BORDER, 0);
    art::logo(&mut c, [16, 20, 46, 50]);
    c.txt([54, 12, 148, 57], "MoniHop", 18, INK, true, false);
    let section = SECTIONS
        .iter()
        .find(|(k, _, _)| *k == b.prefs.section)
        .unwrap()
        .1;
    c.txt(
        [173, 10, 639, 55],
        &format!("设置 · {section}"),
        18,
        INK,
        true,
        false,
    );
    content(a, &mut c);
    for (id, r) in controls(b) {
        paint_control(&mut c, a, id, r);
        if b.keyboard == Some(id) {
            c.focus_ring(px(c.scale, r), BLUE)
        }
    }
    let bad = ORDER
        .iter()
        .any(|key| b.keys.configured(*key) && !b.keys.registered(*key));
    let (message, warn) = if !b.message.is_empty() {
        (b.message.as_str(), b.warning)
    } else if b.binding.is_some() {
        ("请按下新组合键，按 Esc 取消。", false)
    } else if bad {
        ("部分快捷键未生效，请到快捷键管理检查。", true)
    } else {
        (
            match b.prefs.section {
                Section::Info => "仅手动检查 GitHub 正式版，下载后由你决定何时安装。",
                Section::Entry => "演示时自动隐藏悬浮入口和借窗把手。",
                Section::Present => "结束后会恢复扩展桌面，请留意桌面是否适合公开。",
                Section::Mouse => "拖动标题栏时仍从保持布局开始。",
                _ => "更改自动保存在本机。",
            },
            false,
        )
    };
    c.round([173, 458, 683, 459], BORDER, 0);
    let fg = if warn { RED } else { FAINT };
    c.glyph(
        [171, 459, 197, 505],
        if warn { "\u{e7ba}" } else { "\u{e946}" },
        14,
        fg,
    );
    c.txt([203, 459, 686, 505], message, 12, fg, false, false);
    c.finish(dc);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dock_preview_tracks_all_edges_and_endpoints() {
        for (e, first, last) in [
            (0, [194, 85], [293, 85]),
            (1, [293, 85], [293, 123]),
            (2, [194, 123], [293, 123]),
            (3, [194, 85], [194, 123]),
        ] {
            assert_eq!(dock_preview(Dock { edge: e, at: 0 }), first);
            assert_eq!(dock_preview(Dock { edge: e, at: 10000 }), last);
            let middle = dock_preview(Dock { edge: e, at: 5000 });
            assert_ne!(middle, first);
            assert_ne!(middle, last);
        }
    }
    #[test]
    fn settings_pages_have_distinct_reachable_sections() {
        for section in [
            Section::General,
            Section::Entry,
            Section::Mouse,
            Section::Displays,
            Section::Present,
            Section::Keys,
            Section::Info,
        ] {
            let mut b = Borrow::default();
            b.prefs.section = section;
            b.prefs.pinned = Some(Dock::default());
            let zones = controls(&b);
            assert_eq!(
                zones
                    .iter()
                    .filter(|(id, _)| matches!(id, Hit::Pref(Setting::Section(_))))
                    .count(),
                7
            );
            for (i, (_, r)) in zones.iter().enumerate() {
                assert!(r[0] >= 0 && r[1] >= 0 && r[2] <= WIDTH && r[3] <= HEIGHT);
                assert!(
                    zones
                        .iter()
                        .skip(i + 1)
                        .all(|(_, a)| physically_separate(*a, *r)),
                    "{section:?} {r:?}"
                );
            }
        }
    }
    #[test]
    fn manager_uses_one_hit_target_per_action() {
        let mut b = Borrow::default();
        b.prefs.section = Section::Keys;
        let controls = controls(&b);
        for key in Hotkey::ALL {
            assert_eq!(
                controls
                    .iter()
                    .filter(|(id, _)| *id == Hit::Bind(key))
                    .count(),
                1
            );
        }
        for (i, (_, r)) in controls.iter().enumerate() {
            assert!(r[0] >= 0 && r[1] >= 0 && r[2] <= WIDTH && r[3] <= HEIGHT);
            assert!(
                controls
                    .iter()
                    .skip(i + 1)
                    .all(|(_, r2)| physically_separate(*r, *r2))
            )
        }
    }
}
