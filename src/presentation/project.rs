//! The source stays a real, independent top-level window. Native input is
//! handed to Windows only after a deliberate click in our local controller.
//! No hooks, no keyboard replay, no cursor clipping or process injection.
use crate::app::*;
use crate::platform::desktop;
use crate::platform::desktop::{Undo, Window};
use crate::platform::win::*;
use crate::presentation::audience;
use crate::presentation::direct;
use crate::presentation::{
    handoff::{Decision, decide, fits},
    monitor_view::Mirror,
};
use crate::ui::draw::*;
use std::time::{Duration, Instant};

const CONTROL: &str = "MoniHop.Rust.Console.1";
const DOT: &str = "MoniHop.Rust.Console.Cursor";
pub const REQUEST: u32 = 0x8000 + 274;
const FREEZE: usize = 1;
const BLACK: usize = 2;
const ERROR: usize = 4;
const SWITCH: usize = 5;
const END: usize = 6;

#[repr(C)]
struct CursorInfo {
    size: u32,
    flags: u32,
    icon: H,
    point: Pt,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindow(h: H, cmd: u32) -> H;
    fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetCursorInfo(info: *mut CursorInfo) -> i32;
    fn SetLayeredWindowAttributes(h: H, key: u32, alpha: u8, flags: u32) -> i32;
    fn DrawIconEx(
        dc: H,
        x: i32,
        y: i32,
        icon: H,
        w: i32,
        b: i32,
        step: u32,
        brush: H,
        flags: u32,
    ) -> i32;
}

pub fn register_classes() -> bool {
    register(CONTROL, control_proc) && register(DOT, dot_proc)
}
fn zorder(h: H, top: bool) -> bool {
    // Don't activate or resize the source when changing its z order.
    unsafe { SetWindowPos(h, if top { -1 } else { -2 }, 0, 0, 0, 0, 0x13) != 0 }
}
fn parented_to(h: H, src: H) -> bool {
    if h == src {
        return true;
    }
    if h == 0 || src == 0 {
        return false;
    }
    unsafe {
        let (mut a, mut b) = (0, 0);
        GetWindowThreadProcessId(h, &mut a);
        GetWindowThreadProcessId(src, &mut b);
        if a == 0 || a != b {
            return false;
        }
        let mut parent = h;
        for _ in 0..10 {
            parent = GetWindow(parent, 4);
            if parent == src {
                return true;
            }
            if parent == 0 {
                break;
            }
        }
    }
    false
}
fn buttons_down() -> bool {
    [1, 2, 4]
        .iter()
        .any(|&key| unsafe { GetAsyncKeyState(key) < 0 })
}
fn bar_height(h: H) -> i32 {
    unsafe { (GetDpiForWindow(h).max(96) as i32 * 50) / 96 }
}
fn viewport(h: H) -> R {
    let mut r = client(h);
    r[1] = bar_height(h);
    r
}
fn inside(pos: [i32; 2], rect: R) -> bool {
    contains(rect, pos[0], pos[1])
}
fn send(panel: H, action: usize) {
    unsafe {
        PostMessageW(panel, REQUEST, action, 0);
    }
}
pub struct Stage {
    source: Window,
    undo: Option<Undo>,
    panel: H,
    guard: H,
    control: H,
    dot: H,
    mirror: Option<Mirror>,
    audience: R,
    local: R,
    area: R,
    output: H,
    preview: Option<Mirror>,
    origin: R,
    pub(crate) first_preview: bool,
    engaged: bool,
    edge: Option<Instant>,
    pressed: Option<usize>,
    legacy_popup: H,
    last_sync: Instant,
    notice: &'static str,
}
impl Stage {
    fn prepare(app: &mut App, src: Window, area: R) -> Result<Self, String> {
        let output = app.audience.as_ref().ok_or("缺少会议屏输出。")?.hwnd;
        let to = &app.screens[app.target];
        let local = &app.screens[app.local()];
        app.check_local_source(&src)?;
        let (work, audience) = (local.work, to.area);
        let undo = Some(desktop::project(&src, to, area)?);
        let mut stage = Self {
            source: src,
            undo,
            panel: app.hwnd,
            guard: app.guard,
            control: 0,
            dot: 0,
            mirror: None,
            audience,
            local: work,
            area,
            output,
            preview: None,
            origin: [0; 4],
            first_preview: false,
            engaged: false,
            edge: None,
            pressed: None,
            legacy_popup: 0,
            last_sync: Instant::now(),
            notice: "点击画面进入操作 · 再点击即可使用原软件",
        };
        if !stage.positioned() || !app.guard_valid(area) {
            stage.restore(app)?;
            return Err("应用未能按大屏尺寸定位，已取消投屏。".into());
        }
        Ok(stage)
    }
    pub fn positioned(&self) -> bool {
        !audience::topmost(self.source.hwnd)
            && desktop::valid(&self.source)
            && fits(visible_bounds(self.source.hwnd), self.area)
    }
    fn open(&mut self) -> Result<(), String> {
        let rect = desktop::origin_rect(self.undo.as_ref().ok_or("缺少原始位置。")?)?;
        if !physically_separate(rect, self.audience) {
            return Err("原位置已跨越会议屏，请先调整窗口位置。".into());
        }
        self.origin = rect;
        let h = create(
            CONTROL,
            &format!(
                "{}   ·   MoniHop 投屏中",
                desktop::source_name(&self.source)
            ),
            0x00cf0000,
            0,
            rect,
            0,
        );
        if h == 0 {
            return Err("无法创建主屏操作窗。".into());
        }
        self.control = h;
        self.preview = self.mirror.take();
        let mut mirror = Mirror::new(h, self.source.hwnd)?;
        mirror.sync(viewport(h))?;
        self.mirror = Some(mirror);
        // A colour-keyed indicator is click-through. It never receives input.
        self.dot = create(DOT, "", 0x80000000, 0x080800a0, [0, 0, 42, 42], h);
        if self.dot == 0
            || unsafe { SetLayeredWindowAttributes(self.dot, rgb(0xff00ff), 255, 1) } == 0
        {
            return Err("无法启用本机指针指示。".into());
        }
        if !self.positioned() || !physically_separate(visible_bounds(h), self.audience) {
            return Err("窗口位置已变化，未发到大屏。".into());
        }
        Ok(())
    }
    fn show_ready(&mut self) -> Result<(), String> {
        let h = self.control;
        self.preview = None;
        unsafe {
            ShowWindow(h, 4);
            DwmFlush();
        }
        // Account for the invisible resize border at the operator display's DPI.
        let frame = visible_bounds(h);
        let outer = winrect(h);
        if frame != self.origin {
            let rect = std::array::from_fn(|i| self.origin[i] + outer[i] - frame[i]);
            if !place(h, rect, 0, false) {
                return Err("主屏视图无法回到原来位置。".into());
            }
        }
        if !viewable(h)
            || !physically_separate(visible_bounds(h), self.audience)
            || !self.positioned()
        {
            return Err("未能验证主屏视图。".into());
        }
        self.sync()?;
        invalidate(h);
        Ok(())
    }
    fn sync(&mut self) -> Result<(), String> {
        let h = self.control;
        if !viewable(h) {
            return Ok(());
        }
        let vp = viewport(h);
        if vp[3] <= vp[1] || vp[2] < 10 {
            return Err("主屏操作区域太小。".into());
        }
        let mirror = self.mirror.as_mut().ok_or("主屏镜像不可用。")?;
        mirror.sync(vp)?;
        if !fits(mirror.source_rect(), self.area)
            && !fits(visible_bounds(self.source.hwnd), self.area)
        {
            return Err("原窗口尺寸已变，已遮屏。".into());
        }
        self.last_sync = Instant::now();
        Ok(())
    }
    pub fn show(&mut self) {
        if self.control != 0 {
            focus(self.control);
            invalidate(self.control);
        }
    }
    fn enter(&mut self, point: Option<[i32; 2]>) -> Result<(), String> {
        if self.engaged {
            return Ok(());
        }
        if !self.positioned()
            || !viewable(self.control)
            || !physically_separate(visible_bounds(self.control), self.audience)
        {
            return Err("未进入操作，请先核对窗口和屏幕。".into());
        }
        self.sync()?;
        let mirror = self.mirror.as_ref().ok_or("缺少预览。")?;
        let [l, t, r, b] = mirror.rect();
        let target = mirror
            .map(point.unwrap_or([(l + r) / 2, (t + b) / 2]))
            .ok_or("请点击窗口画面内部。")?;
        let source = self.source.hwnd;
        if unsafe { GetForegroundWindow() } != self.control {
            return Err("请先激活主屏操作窗。".into());
        }
        if !audience::handoff(self.output, self.guard, true) {
            return Err("无法切换控制状态，已保留投屏。".into());
        }
        let hit = unsafe {
            GetAncestor(
                WindowFromPoint(Pt {
                    x: target[0],
                    y: target[1],
                }),
                2,
            )
        };
        if !inside(target, self.area) || !parented_to(hit, source) || buttons_down() {
            audience::handoff(self.output, self.guard, false);
            return Err("该位置被其他窗口遮挡，请先核对大屏。".into());
        }
        if !zorder(self.control, true) {
            audience::handoff(self.output, self.guard, false);
            return Err("无法将操作窗保持在前台。".into());
        }
        self.engaged = true;
        let activated = unsafe { SetForegroundWindow(source) != 0 };
        // Win32 can complete a cross-thread foreground change asynchronously.
        if activated {
            for _ in 0..8 {
                let fg = unsafe { GetForegroundWindow() };
                if fg != 0 && fg != self.control {
                    break;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        if !activated
            || unsafe { GetForegroundWindow() } != source
            || buttons_down()
            || unsafe { SetCursorPos(target[0], target[1]) } == 0
        {
            self.leave(None);
            return Err("系统未允许激活该窗口，已停止控制。".into());
        }
        self.notice = "原生操作中 · 按 Esc 或在画面边缘停留即可返回";
        invalidate(self.control);
        self.edge = None;
        self.follow();
        Ok(())
    }
    fn leave(&mut self, at: Option<[i32; 2]>) {
        if !self.engaged {
            return;
        }
        self.engaged = false;
        if !audience::handoff(self.output, self.guard, false) {
            send(self.panel, ERROR);
        }
        self.edge = None;
        hide(self.dot);
        zorder(self.control, false);
        self.notice = "点击画面进入操作 · 再点击即可使用原软件";
        if let Some([x, y]) = at
            && viewable(self.control)
            && parented_to(unsafe { GetForegroundWindow() }, self.source.hwnd)
            && !buttons_down()
        {
            let origin = pos(self.control);
            let (x, y) = (x + origin.x, y + origin.y);
            if contains(self.local, x, y) {
                unsafe {
                    SetCursorPos(x, y);
                    SetForegroundWindow(self.control);
                }
            }
        }
        invalidate(self.control);
    }
    fn follow(&mut self) {
        if !self.engaged {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        let focused = parented_to(fg, self.source.hwnd) && viewable(self.control);
        let mut cursor = Pt::default();
        if !focused || unsafe { GetCursorPos(&mut cursor) } == 0 {
            self.leave(None);
            return;
        }
        let [x, y] = [cursor.x, cursor.y];
        let [l, t, r, b] = self.area;
        let down = buttons_down();
        let near = x < l + 4 || x >= r - 4 || y < t + 4 || y >= b - 4;
        if !near || down {
            self.edge = None;
        }
        let elapsed = if near && !down {
            self.edge
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_millis()
        } else {
            0
        };
        let mapped = self.mirror.as_ref().and_then(|m| m.unmap([x, y]));
        let decision = decide(
            focused,
            contains(self.area, x, y) && mapped.is_some(),
            down,
            unsafe { GetAsyncKeyState(27) < 0 },
            elapsed,
        );
        match decision {
            Decision::Leave => self.leave(None),
            Decision::Return => self.leave(mapped),
            Decision::Stay => {
                if let Some([mx, my]) = mapped {
                    let o = pos(self.control);
                    let (x, y) = (o.x + mx, o.y + my);
                    let marker = [x - 15, y - 15, x + 27, y + 27];
                    if physically_separate(marker, self.audience) {
                        place(self.dot, marker, -1, true);
                        invalidate(self.dot);
                    } else {
                        hide(self.dot);
                    }
                }
            }
        }
    }
    pub fn tick(&mut self, check: bool) -> Result<(), String> {
        if check && !self.positioned() {
            return Err("来源已离开演示区域，投屏已停止。".into());
        }
        if !viewable(self.control) {
            self.leave(None);
            return Ok(());
        }
        if self.last_sync.elapsed() >= Duration::from_millis(300) {
            self.sync()?;
        }
        let fg = unsafe { GetForegroundWindow() };
        let popup = if fg != self.source.hwnd && parented_to(fg, self.source.hwnd) {
            fg
        } else {
            0
        };
        if (popup != self.legacy_popup || (popup != 0 && check))
            && let Some(m) = &mut self.mirror
        {
            let visible = m.sync_popup((popup != 0).then_some(popup));
            self.legacy_popup = popup;
            if popup != 0 && !visible && self.engaged {
                self.leave(None);
                self.notice = "原软件有其他弹窗，请核对大屏，或先遮屏取回。";
                invalidate(self.control);
            }
        }
        self.follow();
        Ok(())
    }
    fn restore(&mut self, app: &mut App) -> Result<(), String> {
        if let Err(e) = self.retire() {
            app.project_return = self.undo.take();
            return Err(e);
        }
        Ok(())
    }
    fn retire(&mut self) -> Result<(), String> {
        if self.engaged {
            let point = self.mirror.as_ref().map(|m| {
                let [l, t, r, b] = m.rect();
                [(l + r) / 2, (t + b) / 2]
            });
            self.leave(point);
        }
        self.preview = None;
        self.mirror = None;
        destroy(std::mem::take(&mut self.dot));
        destroy(std::mem::take(&mut self.control));
        if let Some(undo) = &self.undo
            && desktop::is_original_owner(undo)
        {
            desktop::unproject(undo)?
        }
        self.undo = None;
        Ok(())
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if self.retire().is_err() {
            self.mirror = None;
            destroy(std::mem::take(&mut self.dot));
            destroy(std::mem::take(&mut self.control));
        }
    }
}

fn fill(dc: H, r: R, color: u32) {
    unsafe {
        let b = CreateSolidBrush(rgb(color));
        FillRect(dc, &r, b);
        DeleteObject(b);
    }
}
fn text(dc: H, mut r: R, s: &str, color: u32, center: bool) {
    unsafe {
        SetTextColor(dc, rgb(color));
        DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, 0x8824 | u32::from(center));
    }
}
pub(crate) fn targets(h: H) -> [R; 5] {
    let w = client(h)[2];
    let k = bar_height(h);
    let x = w - k / 4;
    let side = (k * 2).min((w - 12).max(5) / 5);
    [0, 1, 2, 3, 4].map(|i| {
        [
            x - (5 - i) * side + k / 10,
            k / 6,
            x - (4 - i) * side,
            k - k / 6,
        ]
    })
}
fn hit(stage: &Stage, point: [i32; 2]) -> Option<usize> {
    if let Some(n) = targets(stage.control)
        .iter()
        .position(|&rect| inside(point, rect))
    {
        return Some(n + 1);
    }
    if stage
        .mirror
        .as_ref()
        .is_some_and(|m| inside(point, m.rect()))
    {
        Some(0)
    } else {
        None
    }
}
fn paint(stage: &Stage, h: H) {
    unsafe {
        let mut ps = Paint::default();
        let dc = BeginPaint(h, &mut ps);
        if dc != 0 {
            let [_, _, w, b] = client(h);
            let k = bar_height(h);
            let buttons = targets(h);
            fill(dc, [0, 0, w, k], 0xf7f9fc);
            fill(dc, [0, k, w, b], 0x101d30);
            let font = CreateFontW(
                -((k * 26 / 100).max(11)),
                0,
                0,
                0,
                530,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Microsoft YaHei UI").as_ptr(),
            );
            let old = SelectObject(dc, font);
            SetBkMode(dc, 1);
            let color = if stage.engaged { 0x067961 } else { INK };
            text(
                dc,
                [k / 4, 0, buttons[0][0] - 6, k],
                stage.notice,
                color,
                false,
            );
            for (i, r) in buttons.iter().enumerate() {
                let label = match i {
                    0 if stage.engaged => "操作中",
                    0 => "进入操作",
                    1 => "换窗口",
                    2 => "冻结",
                    3 => "遮屏",
                    _ => "结束投屏",
                };
                let bg = match i {
                    0 if stage.engaged => 0x067961,
                    0 => BLUE,
                    1 => PALE,
                    2 | 3 => 0xe9edf5,
                    _ => 0xc53142,
                };
                fill(dc, *r, bg);
                text(
                    dc,
                    *r,
                    label,
                    if i == 1 {
                        BLUE
                    } else if i == 2 || i == 3 {
                        INK
                    } else {
                        WHITE
                    },
                    true,
                );
            }
            SelectObject(dc, old);
            DeleteObject(font);
        }
        EndPaint(h, &ps);
    }
}

fn handle(stage: &mut Stage, h: H, msg: u32, lp: isize) -> Option<isize> {
    match msg {
        0xf => paint(stage, h),
        0x14 => return Some(1),
        0x10 => send(stage.panel, END),
        0x201 | 0x202 => {
            let pt = [lp as i16 as i32, (lp >> 16) as i16 as i32];
            let current = hit(stage, pt);
            if msg == 0x201 {
                stage.pressed = current
            } else if stage.pressed.take() == current {
                match current {
                    Some(n @ (0 | 1)) => {
                        if stage.enter((n == 0).then_some(pt)).is_err() {
                            stage.notice = "未接管 · 请核对大屏遮挡，或重试";
                            invalidate(h)
                        }
                    }
                    Some(2) => send(stage.panel, SWITCH),
                    Some(3) => send(stage.panel, FREEZE),
                    Some(4) => send(stage.panel, BLACK),
                    Some(5) => send(stage.panel, END),
                    _ => {}
                }
            }
        }
        5 | 0x232 => {
            if !viewable(h) {
                stage.leave(None);
            } else if stage.sync().is_err() {
                send(stage.panel, ERROR)
            }
            invalidate(h);
        }
        0x46 if lp != 0 => {
            use windows::Win32::UI::WindowsAndMessaging::WINDOWPOS;
            let next = unsafe { &mut *(lp as *mut WINDOWPOS) };
            let [l, t, r, b] = winrect(h);
            let (x, y) = if next.flags.0 & 2 != 0 {
                (l, t)
            } else {
                (next.x, next.y)
            };
            let (w, ht) = if next.flags.0 & 1 != 0 {
                (r - l, b - t)
            } else {
                (next.cx, next.cy)
            };
            if !physically_separate(
                [x, y, x.saturating_add(w), y.saturating_add(ht)],
                stage.audience,
            ) {
                next.flags.0 |= 3;
                return Some(0);
            }
            return None;
        }
        0x216 | 0x214 if lp != 0 => {
            let next = unsafe { &mut *(lp as *mut R) };
            if !physically_separate(*next, stage.audience) {
                *next = winrect(h);
                return Some(1);
            }
            return None;
        }
        0x2e0 if lp != 0 => {
            let r = unsafe { *(lp as *const R) };
            if physically_separate(r, stage.audience) {
                place(h, r, 0, false);
            }
            if stage.sync().is_err() {
                send(stage.panel, ERROR)
            }
            invalidate(h);
        }
        _ => return None,
    }
    Some(0)
}
unsafe extern "system" fn control_proc(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    let handled = APP.with(|state| {
        let mut state = state.try_borrow_mut().ok()?;
        let stage = state.as_mut()?.live.as_mut()?.project.as_mut()?;
        if stage.control != h {
            return None;
        }
        handle(stage, h, msg, lp)
    });
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(h, msg, wp, lp) })
}
unsafe extern "system" fn dot_proc(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            0x84 => -1,
            0x21 => 3,
            0x14 => 1,
            0xf => {
                let mut ps = Paint::default();
                let dc = BeginPaint(h, &mut ps);
                if dc != 0 {
                    fill(dc, [0, 0, 42, 42], 0xff00ff);
                    for (lo, hi, color) in [(2, 29, 0xffffff), (4, 27, 0x146bf3), (7, 24, 0xff00ff)]
                    {
                        let brush = CreateSolidBrush(rgb(color));
                        let old = SelectObject(dc, brush);
                        let pen = SelectObject(dc, GetStockObject(8));
                        RoundRect(dc, lo, lo, hi, hi, hi - lo, hi - lo);
                        SelectObject(dc, old);
                        SelectObject(dc, pen);
                        DeleteObject(brush);
                    }
                    let mut ci = CursorInfo {
                        size: std::mem::size_of::<CursorInfo>() as u32,
                        flags: 0,
                        icon: 0,
                        point: Pt::default(),
                    };
                    if GetCursorInfo(&mut ci) != 0 && ci.icon != 0 && ci.flags & 1 != 0 {
                        DrawIconEx(dc, 15, 15, ci.icon, 24, 24, 0, 0, 3);
                    }
                }
                EndPaint(h, &ps);
                0
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}
impl App {
    pub(crate) fn is_projecting(&self) -> bool {
        self.live.as_ref().is_some_and(|p| p.project.is_some())
    }
    fn check_local_source(&self, src: &Window) -> Result<(), String> {
        let current = desktop::check_projectable(src)?;
        if desktop::monitor(&current, &self.screens) != Some(self.local()) {
            return Err("请先把所选窗口移到操作面板所在的屏幕。".into());
        }
        if !physically_separate(visible_bounds(src.hwnd), self.screens[self.target].area) {
            return Err("窗口跨到了会议屏，请先把它完整移回操作屏。".into());
        }
        Ok(())
    }
    pub(crate) fn start_preview(&mut self, src: Window) -> Result<(), String> {
        if self.live.is_some() {
            return Err("当前在使用其他演示方式，请先遮屏，再选择「移至大屏」。".into());
        }
        self.target_area()?;
        if !desktop::minimized(&src) {
            self.check_local_source(&src)?;
        }
        if !confirm(
            self.hwnd,
            "将临时移动此窗口，按会议屏尺寸预览。确认后只投这个窗口，同窗的标签和工作表也会显示。\n换窗、取消或遮屏时自动取回。继续吗？",
        ) {
            return Ok(());
        }
        self.recheck()?;
        let (src, restore) = self.resolve_source(&src)?;
        self.check_local_source(&src)?;
        self.cancel();
        let first_preview = !self.active();
        let area = self.target_area()?;
        if self.holding() {
            if !self.guard_valid(area)
                || !self.audience.as_ref().is_some_and(|a| a.visible_at(area))
            {
                self.protect();
                return Err("保护层位置变化，请重新预览。".into());
            }
        } else {
            self.guard_at(area)?;
            self.gate.black();
            self.timer();
            audience::make_opaque(self.guard)?;
            if self
                .audience
                .as_ref()
                .is_none_or(|a| winrect(a.hwnd) != area)
            {
                self.audience = Some(audience::Audience::new(area)?);
            }
        }
        unsafe {
            DwmFlush();
        }
        let dest = surface(self.slot(), self.hwnd)?;
        self.remove_small();
        let ticket = self.gate.choose(src.hwnd);
        let mut p = Beam {
            session: direct::Session {
                restore,
                ..Default::default()
            },
            source: src,
            project: None,
            renderer: None,
            strategy: Strategy::Project,
            outline: None,
            crop_ready: false,
            hwnd: dest,
            ticket,
            started: Instant::now(),
            ready: false,
        };
        let mut stage = Stage::prepare(self, p.source.clone(), area)?;
        stage.first_preview = first_preview;
        match Mirror::new(dest, p.source.hwnd) {
            Ok(view) => stage.mirror = Some(view),
            Err(e) => {
                stage.restore(self)?;
                return Err(e);
            }
        }
        p.project = Some(stage);
        self.prep = Some(p);
        self.panel_position();
        if self.prep.is_none() {
            return Err("未能安全放置本地预览。".into());
        }
        self.timer();
        self.tell("正在核对原窗布局，确认前大屏保持原画面。");
        Ok(())
    }
    pub(crate) fn prepare_frame(&mut self) -> Result<(), String> {
        let binding = self.binding();
        let area = self.target_area()?;
        let p = self.prep.as_mut().ok_or("请重新预览。")?;
        let stage = p.project.as_mut().ok_or("缺少投屏记录。")?;
        if !stage.positioned() {
            return Err("原窗已变化，已取消本次预览。".into());
        }
        if !binding {
            stage
                .mirror
                .as_mut()
                .ok_or("镜像不可用。")?
                .sync(client(p.hwnd))?;
            if !p.ready {
                unsafe {
                    DwmFlush();
                }
                p.ready = true;
                self.gate.ready(p.ticket);
                self.timer();
                self.tell("核对原软件在会议屏的布局，确认后才更新大屏。");
            }
            return Ok(());
        }

        let ticket = p.ticket;
        if !self.gate.can_publish(ticket) || !self.guard_valid(area) {
            return Err("投屏确认已失效，请重新预览。".into());
        }
        let output = self.audience.as_mut().ok_or("缺少投屏输出。")?;
        if !output.tick()? {
            return Ok(());
        }
        // The freshly submitted frame is the commit point. After this, any
        // failure must black out instead of claiming we still show the old frame.
        if !self.gate.publish(ticket) || !output.reveal(area) {
            self.protect();
            return Err("无法确认输出位置，已遮屏。".into());
        }
        let mut p = self.prep.take().unwrap();
        hide(p.hwnd);
        let result = p.project.as_mut().unwrap().show_ready();
        self.live = Some(p);
        if let Err(e) = result {
            self.protect();
            return Err(e);
        }
        self.mirror();
        self.timer();
        self.tell("点击原位置的视图进入控制，换窗口时大屏保留上一帧。");
        Ok(())
    }
    pub(crate) fn start_project(&mut self, area: R) -> Result<(), String> {
        if !self.guard_valid(area) {
            self.protect();
            return Err("请核对黑屏保护，未启动。".into());
        }
        let p = self.prep.as_mut().ok_or("请先预览。")?;
        if !p.ready || !self.gate.can_publish(p.ticket) {
            return Err("请等待预览完成。".into());
        }
        let stage = p.project.as_mut().ok_or("无法连接真实窗口。")?;
        if !stage.positioned() {
            return Err("原窗口布局发生变化，请重新预览。".into());
        }
        stage.open()?;
        self.audience
            .as_mut()
            .ok_or("无法连接会议屏。")?
            .bind(p.source.hwnd)?;
        self.timer();
        self.tell("正在等待新画面，按 Esc 可取消。");
        Ok(())
    }
    pub(crate) fn control_request(&mut self, cmd: usize) {
        if !self.is_projecting() {
            return;
        }
        match cmd {
            SWITCH => action(self, Action::Switch),
            FREEZE => action(self, Action::Freeze),
            BLACK => action(self, Action::Black),
            END => action(self, Action::End),
            ERROR => {
                self.protect();
                self.tell("操作窗已不可用，投屏已停止。");
            }
            _ => {}
        }
    }
    pub(crate) fn unstage(&mut self) -> Result<(), String> {
        let mut err = None;
        for v in self.prep.iter_mut().chain(self.live.iter_mut()) {
            if let Some(mut stage) = v.project.take()
                && let Err(reason) = stage.retire()
            {
                self.project_return = stage.undo.take();
                err = Some(reason);
            }
        }
        err.map_or(Ok(()), Err)
    }
    pub(crate) fn freeze_project(&mut self) -> Result<(), String> {
        let area = self.target_area()?;
        if !self.guard_valid(area) || !self.audience.as_ref().is_some_and(|a| a.visible_at(area)) {
            self.protect();
            return Err("无法保留当前画面，已转为遮屏。".into());
        }
        let old = self.live.as_ref().ok_or("投屏已结束。")?.source.hwnd;
        // Release the capture before restoring the application: its private
        // layout and any following changes must never reach the retained image.
        self.audience.as_mut().unwrap().suspend();
        self.gate.freeze();
        let result = self.unstage();
        self.live = None;
        self.refresh_list(old);
        self.mirror();
        self.timer();
        result?;
        self.tell("大屏保持上一帧。可取回操作，或选下一个窗口预览。");
        Ok(())
    }
}
