//! The native move notification shows a passive portal immediately. Windows retains input capture throughout the move.
//! All rectangles in the state machine are physical virtual-desktop coordinates.
use crate::platform::{
    desktop::{self, Screen, Window},
    win::*,
};
use crate::ui::layered as surface;
mod ui;
mod watch;
pub use watch::set_enabled;
type P = [i32; 2];
pub(crate) const RETURN_MSG: u32 = 0x8098;
const RETURN_WIDTH: i32 = 88;
const RETURN_HEIGHT: i32 = 114;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReturnZone {
    rect: R,
    edge: Edge,
    target: usize,
    host: H,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Gate,
    Map(Option<usize>, bool),
    Return(ReturnZone, bool),
    End,
}
struct Map {
    gate: R,
    panel: R,
    cards: Vec<R>,
    captions: bool,
    slots: [(u8, R); 4],
}

use std::{cell::RefCell, sync::OnceLock, time::Instant};

const MAP_WIDTH: i32 = 392;
const GATE_WIDTH: i32 = 108;
const GATE_HEIGHT: i32 = 42;
const ARM_MS: u64 = 90;
const TIMER: usize = 0x4d48;
const CLASS: &str = "MoniHop.Rust.DragHint.1";

fn scaled(n: i32, dpi: u32) -> i32 {
    (n * dpi as i32 + 48) / 96
}
pub(crate) fn layout_name(layout: u8, screen: &Screen) -> &'static str {
    let [l, t, r, b] = screen.area;
    match layout {
        1 => "最大化",
        2 if b - t > r - l => "上半屏",
        3 if b - t > r - l => "下半屏",
        2 => "左半屏",
        3 => "右半屏",
        4 => "最小化",
        _ => "保持",
    }
}
fn hit(r: R, [x, y]: P) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}
fn far(a: P, b: P, limit: i32) -> bool {
    let x = i64::from(a[0]) - i64::from(b[0]);
    let y = i64::from(a[1]) - i64::from(b[1]);
    x * x + y * y > i64::from(limit).pow(2)
}

// MOVESIZESTART alone cannot distinguish a drag from resizing. Reject edge
// grips, then insist the whole frame translated rather than just one edge.
fn on_title([l, t, r, b]: R, p: P, dpi: u32) -> bool {
    let pad = scaled(7, dpi);
    hit(
        [
            l + pad,
            t + pad,
            r - pad,
            (t + scaled(64, dpi)).min(b - pad),
        ],
        p,
    )
}
fn movement(initial: R, now: R) -> Option<bool> {
    let [l, t, r, b] = initial;
    let [x, y, u, v] = now;
    if x >= u || y >= v || r - l != u - x || b - t != v - y {
        return None;
    }
    Some((l, t) != (x, y))
}

struct Motion {
    screens: Vec<Screen>,
    source: usize,
    start: P,
    rest: P,
    dpi: u32,
    in_work: bool,
    restoring: bool,
    map: Option<Map>,
    view: View,
    armed_at: u64,
    // A screen stays selected while the pointer crosses the gap to the strip.
    // Only an exact hit on an armed screen or layout can authorize release.
    selected: Option<usize>,
    layout: Option<u8>,
    support: [bool; 3],
    entered: bool,
    restored_frame: Option<R>,
}
impl Motion {
    // The return portal is fixed inside the work area facing the original
    // display. Neither normal edge snapping nor moving through a seam selects it.
    fn returning(mut self, id: &str, host: H) -> Option<Self> {
        let target = self.screens.iter().position(|s| s.id == id)?;
        if host == 0 || target == self.source {
            return None;
        }
        let [a, b, c, d] = self.screens[self.source].area;
        let [x, y, u, v] = self.screens[target].area;
        let dx = x + u - a - c;
        let dy = y + v - b - d;
        let edge = if (v <= b || y >= d) && (x < c && u > a || dy.abs() > dx.abs()) {
            if dy < 0 { Edge::Top } else { Edge::Bottom }
        } else if dx < 0 {
            Edge::Left
        } else {
            Edge::Right
        };
        let px = |n| scaled(n, self.dpi);
        let [l, t, r, b] = self.safe_zone();
        let (w, h) = (px(RETURN_WIDTH), px(RETURN_HEIGHT));
        let (pad, gap) = (px(8), px(24));
        if r - l < w + 2 * pad || b - t < h + 2 * pad {
            return None;
        }
        // Avoid placing the target under, or just beside, the pressed title.
        let rect = [2, 1, 3].into_iter().find_map(|n| {
            let x = match edge {
                Edge::Left => l + pad,
                Edge::Right => r - pad - w,
                _ => l + pad + (r - l - w - 2 * pad) * n / 4,
            };
            let y = match edge {
                Edge::Top => t + pad,
                Edge::Bottom => b - pad - h,
                _ => t + pad + (b - t - h - 2 * pad) * n / 4,
            };
            (!hit([x - gap, y - gap, x + w + gap, y + h + gap], self.start)).then_some([
                x,
                y,
                x + w,
                y + h,
            ])
        })?;
        self.view = View::Return(
            ReturnZone {
                rect,
                edge,
                target,
                host,
            },
            false,
        );
        Some(self)
    }
    fn new(start: P, dpi: u32, screens: &[Screen]) -> Option<Self> {
        if screens.len() > 6 {
            return None;
        }
        let mut motion = Self::base(start, dpi, screens)?;
        motion.map = Some(motion.arrange()?);
        Some(motion)
    }
    fn base(start: P, dpi: u32, screens: &[Screen]) -> Option<Self> {
        if screens.len() < 2
            || screens.iter().enumerate().any(|(i, s)| {
                let [l, t, r, b] = s.area;
                l >= r
                    || t >= b
                    || screens[..i].iter().any(|o| {
                        let [x, y, u, v] = o.area;
                        l < u && x < r && t < v && y < b
                    })
            })
            || !(72..=768).contains(&dpi)
            || screens
                .iter()
                .enumerate()
                .any(|(i, s)| s.id.is_empty() || screens[..i].iter().any(|p| s.id == p.id))
        {
            return None;
        }
        let source = screens.iter().position(|s| hit(s.area, start))?;
        let mut motion = Self {
            screens: screens.to_vec(),
            source,
            start,
            rest: start,
            dpi,
            in_work: false,
            restoring: false,
            map: None,
            view: View::Gate,
            armed_at: 0,
            selected: None,
            layout: None,
            support: [true; 3],
            entered: false,
            restored_frame: None,
        };
        motion.in_work = hit(motion.safe_zone(), start);
        Some(motion)
    }
    fn safe_zone(&self) -> R {
        let [l, t, r, b] = self.screens[self.source].work;
        let guard = scaled(17, self.dpi);
        [l + guard, t + scaled(44, self.dpi), r - guard, b - guard]
    }
    fn arrange(&self) -> Option<Map> {
        let px = |n| scaled(n, self.dpi);
        let [l, t, r, b] = self.safe_zone();
        let [x, y] = self.rest;

        // Use the same spatial map as the quick popup. Dense or widely
        // separated displays get a compact list of full-size drop targets.
        let mut cards = crate::ui::overlay::view::arrange(&self.screens)
            .map(|v| {
                v.into_iter()
                    .map(|[l, t, r, b]| [l, t - 43, r, b - 43])
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| {
                let mut order: Vec<_> = (0..self.screens.len()).collect();
                order.sort_by_key(|&i| (self.screens[i].area[0], self.screens[i].area[1]));
                let mut cells = vec![[0; 4]; order.len()];
                for (n, &i) in order.iter().enumerate() {
                    let col = n as i32 % 2;
                    let row = n as i32 / 2;
                    let left = 18 + col * 183;
                    let top = 62 + row * 61;
                    cells[i] = [left, top, left + 167, top + 51];
                }
                cells
            });
        let w = px(MAP_WIDTH);
        // Reserve the strip from first paint. Selecting a monitor must never
        // move a hit region, even when the map opens above the entry.
        let offset = 70 - cards.iter().map(|r| r[1]).min()?;
        for cell in &mut cards {
            cell[1] += offset;
            cell[3] += offset;
        }
        let bottom = cards.iter().map(|r| r[3]).max()?;
        let captions = cards.iter().enumerate().all(|(i, &[l, _, r, _])| {
            r - l >= 88 && cards[..i].iter().all(|q| q[2] <= l || r <= q[0])
        }) && px(bottom + 141 + GATE_HEIGHT + 10) <= b - t;
        // Align desktops in the same horizontal row on a common baseline.
        // Stacked and offset screens keep their physical arrangement.
        if captions && cards.iter().all(|r| (r[1] - 70).abs() <= 6) {
            for cell in &mut cards {
                cell[1] += bottom - cell[3];
                cell[3] = bottom;
            }
        }
        let strip = bottom + if captions { 67 } else { 21 };
        let h = px(strip + 58 + 16);
        if l + w > r || t + h > b {
            return None;
        }
        // Keep the entry out of a straight horizontal or vertical move.
        // The target map opens beyond it, never under the entering pointer.
        let gw = px(GATE_WIDTH);
        let gh = px(GATE_HEIGHT);
        let gate_x = if x + px(19) + gw <= r {
            x + px(19)
        } else {
            x - px(19) - gw
        };
        let gate_x = gate_x.clamp(l, r - gw);
        let gap = px(10);
        let below = y + px(29);
        let above = y - px(29) - gh;
        let down = below + gh + gap + h <= b || (above - gap - h < t && b - y >= y - t);
        // Prefer vertical placement. A tall map must not push the gate
        // onto an ordinary horizontal drag, or beyond its tracking radius.
        let side = if gate_x - w - gap >= l {
            Some(gate_x - w - gap)
        } else if gate_x + gw + gap + w <= r {
            Some(gate_x + gw + gap)
        } else {
            None
        };
        let vertical = if down {
            below.min(b - h - gap - gh)
        } else {
            above.max(t + h + gap)
        };
        let inline = vertical <= y + px(7) && vertical + gh >= y - px(7);
        let out_of_reach = far([x, y], [x, vertical + gh / 2], px(124));
        let (gy, left, top) = if (inline || out_of_reach || b - t < h + gap + gh)
            && let Some(left) = side
        {
            let gy = if down { below } else { above }.clamp(t, b - gh);
            (gy, left, (gy + gh / 2 - h / 2).clamp(t, b - h))
        } else if b - t >= h + gap + gh {
            let gy = if inline || out_of_reach {
                // Side-by-side does not fit. The gate disappears when the
                // panel opens, so its old footprint may overlap the header.
                if down { below } else { above }.clamp(t, b - gh)
            } else {
                vertical
            };
            let top = if down { gy + gh + gap } else { gy - gap - h }.clamp(t, b - h);
            (gy, (gate_x + gw / 2 - w / 2).clamp(l, r - w), top)
        } else {
            return None;
        };
        let gate = [gate_x, gy, gate_x + gw, gy + gh];
        let panel = [left, top, left + w, top + h];

        let cards = cards
            .into_iter()
            .map(|[l, t, r, b]| [left + px(l), top + px(t), left + px(r), top + px(b)])
            .collect();
        let slots = [(2, 16, 99), (1, 105, 188), (3, 194, 277), (4, 294, 376)].map(|(id, l, r)| {
            (
                id,
                [
                    left + px(l),
                    top + px(strip),
                    left + px(r),
                    top + px(strip + 58),
                ],
            )
        });
        Some(Map {
            gate,
            panel,
            cards,
            captions,
            slots,
        })
    }
    fn target(&self, p: P) -> Option<usize> {
        self.map
            .as_ref()?
            .cards
            .iter()
            .position(|&r| hit(r, p))
            .filter(|&i| i != self.source)
    }
    fn slot(&self, p: P) -> Option<u8> {
        self.map
            .as_ref()?
            .slots
            .iter()
            .find(|(_, rect)| hit(*rect, p))
            .map(|(id, _)| *id)
    }
    fn supported(&self, layout: u8) -> bool {
        match layout {
            0 => true,
            1 => self.support[0],
            2 | 3 => self.support[1],
            4 => self.support[2],
            _ => false,
        }
    }
    fn tick(&mut self, p: P, now: u64) {
        let safe = hit(self.safe_zone(), p);
        if !safe && (self.in_work || !hit(self.screens[self.source].area, p)) {
            self.view = View::End;
            return;
        }
        self.in_work |= safe;
        match self.view {
            View::Return(zone, _) => self.view = View::Return(zone, hit(zone.rect, p)),
            View::Gate => {
                if self.map.as_ref().is_some_and(|m| hit(m.gate, p)) {
                    self.view = View::Map(None, false);
                } else if far(p, self.rest, scaled(154, self.dpi)) {
                    self.rest = p;
                    self.map = self.arrange();
                    if self.map.is_none() {
                        self.view = View::End
                    }
                }
            }
            View::Map(old, _) => {
                // On short work areas a card can overlap the entrance.
                // Require an intentional slide out of its old footprint.
                if !self.entered && self.map.as_ref().is_some_and(|m| hit(m.gate, p)) {
                    return;
                }
                let inside = self.map.as_ref().is_some_and(|map| hit(map.panel, p));
                if !inside && self.entered {
                    self.view = View::End;
                    return;
                }
                self.entered |= inside;
                let screen = self.target(p);
                let (target, layout) = if let Some(i) = screen {
                    // Only one possible destination on a dual-monitor desktop.
                    // Multi-screen travel may cross a second monitor on the way down.
                    if self.screens.len() == 2 {
                        self.selected = Some(i);
                    }
                    (Some(i), Some(0))
                } else {
                    (self.selected, self.slot(p))
                };
                if old != target || self.layout != layout {
                    self.armed_at = now;
                }
                self.layout = layout;
                let ready = target.is_some()
                    && layout.is_some_and(|l| self.supported(l))
                    && now.saturating_sub(self.armed_at) >= ARM_MS;
                if ready && screen.is_some() {
                    self.selected = screen;
                }
                self.view = View::Map(target, ready);
            }
            View::End => {}
        }
    }
    fn release(&self, p: P) -> Option<usize> {
        if let View::Return(zone, true) = self.view {
            return hit(zone.rect, p).then_some(zone.target);
        }
        if let View::Map(Some(armed), true) = self.view
            && let Some(layout) = self.layout
            && self.supported(layout)
            && self.selected == Some(armed)
            && if layout == 0 {
                self.target(p) == Some(armed)
            } else {
                self.slot(p) == Some(layout)
            }
        {
            Some(armed)
        } else {
            None
        }
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowThreadProcessId(hwnd: H, pid: *mut u32) -> u32;
}

fn pointer() -> Option<P> {
    let mut p = Pt::default();
    // SAFETY: initialized writable POINT, success checked before using the value.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some([p.x, p.y])
}
fn primary() -> bool {
    // SAFETY: the high bit reflects the current physical primary button, including swapped mice.
    unsafe { GetAsyncKeyState(if GetSystemMetrics(23) != 0 { 2 } else { 1 }) < 0 }
}

struct DropTicket {
    source: Window,
    screens: Vec<Screen>,
    destination: usize,
    route: Route,
    issued: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Send(u8),
    Return,
}

fn for_window(
    start: P,
    dpi: u32,
    screens: &[Screen],
    source: &Window,
    loan: Option<&desktop::Undo>,
    host: H,
) -> Option<Motion> {
    if let Some(loan) = loan {
        if !desktop::same_window(source, loan.borrowed_window()) {
            return None;
        }
        Motion::base(start, dpi, screens)?.returning(loan.origin_id()?, host)
    } else {
        Motion::new(start, dpi, screens)
    }
}

struct Run {
    hwnd: H,
    timer_owner: H,
    source: Option<Window>,
    label: String,
    popup: H,
    motion: Motion,
    since: Instant,
    release_deadline: Option<Instant>,
    last_held: P,
    first_up: Option<P>,
}
impl Drop for Run {
    fn drop(&mut self) {
        // SAFETY: private timer and private popup only, on MoniHop's UI thread.
        unsafe {
            if self.timer_owner != 0 {
                KillTimer(self.timer_owner, TIMER);
            }
            if self.popup != 0 {
                DestroyWindow(self.popup);
            }
        }
    }
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
    static TICKET: RefCell<Option<DropTicket>> = const { RefCell::new(None) };
}

pub fn cancel() {
    TICKET.with(|t| t.replace(None));
    let active = RUN.with(|r| r.take());
    drop(active);
}

fn begin(timer_owner: H, source: Window, mut motion: Motion) {
    let gate = if let View::Return(zone, _) = motion.view {
        zone.rect
    } else if let Some(map) = &motion.map {
        motion.support = desktop::drag_support(&source);
        map.gate
    } else {
        return;
    };
    // SAFETY: timer_owner is our controller, never a foreign source HWND.
    let timer = unsafe { SetTimer(timer_owner, TIMER, 16, on_timer as *const () as usize) };
    if timer == 0 {
        return;
    }
    let run = Run {
        hwnd: source.hwnd,
        timer_owner,
        label: desktop::source_name(&source).into(),
        source: Some(source),
        popup: 0,
        last_held: motion.start,
        first_up: None,
        motion,
        since: Instant::now(),
        release_deadline: None,
    };
    let old = RUN.with(|r| r.replace(Some(run)));
    drop(old);
    // No polling interval or dwell before first paint.
    show(0, gate);
}

unsafe extern "system" fn on_timer(owner: H, _message: u32, _id: usize, _time: u32) {
    let trigger = RUN.with_borrow(|r| {
        r.as_ref()
            .filter(|v| v.timer_owner == owner)
            .map(|v| v.hwnd)
    });
    if let Some(hwnd) = trigger {
        pump(hwnd)
    }
}

fn pump(hwnd: H) {
    if !RUN.with_borrow(|r| r.as_ref().is_some_and(|v| v.hwnd == hwnd)) {
        return;
    }
    // The native end notification is the only event allowed to commit.
    if unsafe { GetAsyncKeyState(0x1b) } < 0 {
        cancel();
        return;
    }
    if !primary() {
        // A cancelled move may omit the end event. Bound the grace period for
        // the asynchronous notification and remember the first observed release.
        let Some(up) = pointer() else {
            cancel();
            return;
        };
        let expired = RUN.with_borrow_mut(|r| {
            r.as_mut().is_some_and(|v| {
                v.first_up.get_or_insert(up);
                v.release_deadline
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    .as_millis()
                    >= 120
            })
        });
        if expired {
            cancel();
        }
        return;
    }
    if RUN.with_borrow(|r| r.as_ref().is_some_and(|v| v.release_deadline.is_some())) {
        cancel();
        return;
    }
    let Some(position) = pointer() else {
        cancel();
        return;
    };
    // SAFETY: no retained pointers. Never activate the overlay.
    if unsafe { GetForegroundWindow() } != hwnd || !viewable(hwnd) {
        cancel();
        return;
    }
    let frame = winrect(hwnd);
    let valid = RUN.with_borrow_mut(|r| {
        let v = r.as_mut()?;
        if !watch::permitted(v.timer_owner, v.source.as_ref()?, &v.motion) {
            return None;
        }
        let source = v.source.as_ref()?;
        if v.motion.restoring {
            if !watch::zoomed(hwnd) && on_title(frame, position, v.motion.dpi) {
                v.motion.restored_frame = Some(frame);
                v.motion.restoring = false;
            }
            return Some(());
        }
        movement(v.motion.restored_frame.unwrap_or(source.rect), frame).map(|_| ())
    });
    if valid.is_none() {
        cancel();
        return;
    }
    let change = RUN.with_borrow_mut(|r| {
        let v = r.as_mut()?;
        v.last_held = position;
        let old = (v.motion.view, v.motion.layout);
        let previous = v.motion.rest;
        v.motion
            .tick(position, v.since.elapsed().as_millis() as u64);
        if (v.motion.view, v.motion.layout) == old && previous == v.motion.rest {
            return None;
        }
        let bounds = match (v.motion.view, v.motion.map.as_ref()) {
            (View::Return(zone, _), _) => Some(zone.rect),
            (View::Gate, Some(m)) => Some(m.gate),
            (View::Map(..), Some(m)) => Some(m.panel),
            _ => None,
        };
        Some((v.popup, bounds))
    });
    let Some((popup, bounds)) = change else {
        return;
    };
    let Some(rect) = bounds else {
        cancel();
        return;
    };
    show(popup, rect);
}

fn show(mut popup: H, rect: R) {
    // No RefCell borrow survives creation, showing, painting or destruction.
    if popup == 0 {
        static READY: OnceLock<bool> = OnceLock::new();
        if !*READY.get_or_init(|| register(CLASS, overlay)) {
            cancel();
            return;
        }
        // Layered + transparent passes mouse input through the entire popup.
        let ex = 0x08000000 | 0x00080000 | 0x00000080 | 0x00000020;
        popup = create(CLASS, "", 0x80000000, ex, rect, 0);
        if popup == 0 {
            cancel();
            return;
        }
        let retained = RUN.with_borrow_mut(|r| {
            r.as_mut().is_some_and(|v| {
                v.popup = popup;
                true
            })
        });
        // SAFETY: the new HWND is owned by this thread.
        if !retained {
            unsafe {
                DestroyWindow(popup);
            }
            return;
        }
    }
    let dark = crate::app::APP.with(|app| {
        app.try_borrow()
            .ok()
            .and_then(|a| a.as_ref().map(|v| v.quick.dark))
            .unwrap_or_else(crate::ui::overlay::shell::dark_theme)
    });
    let radius = RUN.with_borrow(|r| {
        r.as_ref().map(|v| {
            if v.motion.view == View::Gate {
                (rect[3] - rect[1]) / 2
            } else {
                scaled(18, v.motion.dpi)
            }
        })
    });
    let Some(radius) = radius else { return };
    let rendered = surface::present(popup, rect, radius, |dc| {
        RUN.with_borrow(|r| {
            if let Some(v) = r.as_ref().filter(|v| v.popup == popup) {
                ui::draw(dc, rect, v, dark)
            }
        })
    });
    // The per-pixel surface already owns the physical position and size.
    if !rendered || unsafe { SetWindowPos(popup, -1, 0, 0, 0, 0, 0x0053) } == 0 {
        cancel()
    }
}

pub fn complete(hwnd: H, screens: &[Screen]) -> Option<usize> {
    let active = RUN.with(|r| r.take())?;
    if active.hwnd != hwnd
        || active.motion.screens != screens
        || primary()
        || unsafe { GetForegroundWindow() != hwnd || GetAsyncKeyState(0x1b) < 0 }
        || active
            .release_deadline
            .is_some_and(|v| v.elapsed().as_millis() > 120)
    {
        return None;
    }
    queue_release(active, pointer()?)
}

fn queue_release(mut active: Run, position: P) -> Option<usize> {
    let hwnd = active.hwnd;
    if active.motion.restoring {
        return None;
    }
    let i = active.motion.release(position)?;
    if active.motion.release(active.last_held) != Some(i) {
        return None;
    }
    if let Some(up) = active.first_up
        && active.motion.release(up) != Some(i)
    {
        return None;
    }
    if active.timer_owner == hwnd
        || !movement(
            active
                .motion
                .restored_frame
                .unwrap_or(active.source.as_ref()?.rect),
            winrect(hwnd),
        )?
    {
        return None;
    }
    let ticket = DropTicket {
        source: active.source.take()?,
        screens: active.motion.screens.clone(),
        destination: i,
        route: match active.motion.view {
            View::Return(_, true) => Route::Return,
            View::Map(_, true) => Route::Send(active.motion.layout?),
            _ => return None,
        },
        issued: Instant::now(),
    };
    TICKET.with(|t| t.replace(Some(ticket)));
    if let View::Return(zone, true) = active.motion.view {
        // Queue the action outside the native move loop, including for our
        // samples. The posted integers have no authority without the ticket.
        if unsafe { PostMessageW(zone.host, RETURN_MSG, hwnd as usize, 0) } == 0 {
            TICKET.with(|t| t.take());
        }
        return None;
    }
    Some(i)
}

/// Consume only a just-completed move. HWNDs and screen indices received
/// via PostMessage are never sufficient authority to move any window.
pub fn take_drop(hwnd: H, index: usize, screens: &[Screen]) -> Option<(Window, usize, u8, Window)> {
    let released_to = (!primary()).then(|| unsafe { GetForegroundWindow() });
    claim_drop(hwnd, index, screens, released_to)
}

fn claim_drop(
    hwnd: H,
    index: usize,
    screens: &[Screen],
    released_to: Option<H>,
) -> Option<(Window, usize, u8, Window)> {
    let (current, ticket) = claim(hwnd, index, screens, released_to)?;
    let Route::Send(layout) = ticket.route else {
        return None;
    };
    Some((current, index, layout, ticket.source))
}

pub(crate) fn take_return(hwnd: H, loan: &desktop::Undo, screens: &[Screen]) -> bool {
    let Some(home) = screens
        .iter()
        .position(|s| Some(s.id.as_str()) == loan.origin_id())
    else {
        TICKET.with(|t| t.take());
        return false;
    };
    let released_to = (!primary()).then(|| unsafe { GetForegroundWindow() });
    claim_return(hwnd, loan.borrowed_window(), home, screens, released_to)
        && desktop::screens() == screens
}

fn claim_return(
    hwnd: H,
    borrowed: &Window,
    home: usize,
    screens: &[Screen],
    released_to: Option<H>,
) -> bool {
    claim(hwnd, home, screens, released_to).is_some_and(|(current, ticket)| {
        ticket.route == Route::Return && desktop::same_window(&current, borrowed)
    })
}

fn claim(
    hwnd: H,
    index: usize,
    screens: &[Screen],
    released_to: Option<H>,
) -> Option<(Window, DropTicket)> {
    let ticket = TICKET.with(|t| t.take())?;
    if ticket.source.hwnd != hwnd
        || ticket.destination != index
        || ticket.screens != screens
        || ticket.issued.elapsed().as_millis() > 500
        || released_to != Some(hwnd)
    {
        return None;
    }
    let current = desktop::inspect(hwnd)?;
    let from = &screens[desktop::monitor(&ticket.source, screens)?];
    if !desktop::same_window(&ticket.source, &current)
        || !desktop::drag_position(&current, from, screens.get(index)?, screens)
    {
        return None;
    }
    Some((current, ticket))
}

unsafe extern "system" fn overlay(hwnd: H, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: pass through mouse input. UpdateLayeredWindow supplies the pixels.
    unsafe {
        match msg {
            0x84 => -1, // HTTRANSPARENT
            0x21 => 3,  // MA_NOACTIVATE
            0x14 => 1,
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
#[cfg(test)]
mod tests;
