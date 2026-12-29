//! Foreground snapshot and physical placement for the quick popup.
use crate::platform::desktop::{self, Screen, Window};
mod dock;
use crate::platform::win::{self, H, Pt, R};
pub use dock::{Dock, avoid};
use std::{
    cell::Cell,
    marker::PhantomData,
    rc::Rc,
    time::{Duration, Instant},
};

enum Focus<T> {
    App(T),
    Tray,
    Unknown,
}

#[derive(Clone, Copy)]
struct Last<T> {
    source: Option<T>,
    entered: Option<Instant>,
}

impl<T> Default for Last<T> {
    fn default() -> Self {
        Self {
            source: None,
            entered: None,
        }
    }
}
impl<T: Copy> Last<T> {
    fn observe(&mut self, next: Focus<T>, now: Instant) {
        match next {
            Focus::App(s) => {
                self.source = Some(s);
                self.entered = None;
            }
            Focus::Tray => {
                self.entered.get_or_insert(now);
            }
            Focus::Unknown => *self = Self::default(),
        }
    }
    fn in_tray(&self, now: Instant) -> Option<T> {
        if now.saturating_duration_since(self.entered?) > Duration::from_secs(15) {
            return None;
        }
        self.source
    }
}

type Snapshot = (H, desktop::Owner);
const FOREGROUND: u32 = 3;
thread_local! {
    static REGISTERED: Cell<H> = const { Cell::new(0) };
    static LAST: Cell<Last<Snapshot>> = Cell::new(Last::default());
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        first: u32,
        last: u32,
        module: H,
        callback: unsafe extern "system" fn(H, u32, H, i32, i32, u32, u32),
        process: u32,
        thread: u32,
        flags: u32,
    ) -> H;
    fn UnhookWinEvent(hook: H) -> i32;
    fn GetClassNameW(h: H, name: *mut u16, size: i32) -> i32;
    fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
    fn GetShellWindow() -> H;
}

fn pid(h: H) -> u32 {
    let mut out = 0;
    // SAFETY: a stale HWND fails with thread id zero. The PID lives across the call.
    if h == 0 || unsafe { GetWindowThreadProcessId(h, &mut out) } == 0 {
        0
    } else {
        out
    }
}

fn is_tray(class: &str, owner: u32, shell: u32) -> bool {
    owner != 0
        && owner == shell
        && matches!(
            class,
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
        )
}

// The event callback only records identity. No COM enumeration, titles, capture
// or App borrows here. Eligibility is checked once, at explicit invocation.
fn classify(h: H) -> Focus<Snapshot> {
    let owner = pid(h);
    if owner == 0 {
        return Focus::Unknown;
    }
    let mut buf = [0u16; 256];
    // SAFETY: this buffer is valid for the duration of GetClassNameW.
    let len = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return Focus::Unknown;
    }
    let class = String::from_utf16_lossy(&buf[..len as usize]);
    // SAFETY: GetShellWindow returns a borrowed handle or zero.
    if is_tray(&class, owner, pid(unsafe { GetShellWindow() })) {
        return Focus::Tray;
    }
    if owner == std::process::id()
        || matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "#32768" | "tooltips_class32" | "SysShadow"
        )
    {
        return Focus::Unknown;
    }
    desktop::owner_key(h).map_or(Focus::Unknown, |key| Focus::App((h, key)))
}

unsafe extern "system" fn changed(
    hook: H,
    event: u32,
    h: H,
    _obj: i32,
    _child: i32,
    _tid: u32,
    _time: u32,
) {
    if event != FOREGROUND || hook == 0 || REGISTERED.get() != hook {
        return;
    }
    let value = classify(h);
    let mut state = LAST.get();
    state.observe(value, Instant::now());
    LAST.set(state);
}

/// Out-of-context notification on the owning UI thread. No injection or mouse
/// hooks. The hook must also be released on this thread.
pub struct Tracker(H, PhantomData<Rc<()>>);
impl Tracker {
    pub fn start() -> Self {
        if REGISTERED.get() != 0 {
            return Self(0, PhantomData);
        }
        // SAFETY: the callback is static, WINEVENT_OUTOFCONTEXT (0) requires
        // no DLL and runs on this same message loop.
        let h = unsafe { SetWinEventHook(FOREGROUND, FOREGROUND, 0, changed, 0, 0, 0) };
        if h != 0 {
            REGISTERED.set(h);
            let mut saved = Last::default();
            // SAFETY: query only. A null result records no candidate.
            saved.observe(
                classify(unsafe { win::GetForegroundWindow() }),
                Instant::now(),
            );
            LAST.set(saved);
        }
        Self(h, PhantomData)
    }
    pub fn available(&self) -> bool {
        self.0 != 0
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        if !self.available() {
            return;
        }
        REGISTERED.set(0);
        LAST.set(Last::default());
        // SAFETY: exact registration and thread from start(). Stale callbacks
        // are ignored even if the OS cannot remove the hook during teardown.
        if unsafe { UnhookWinEvent(self.0) } == 0 {
            eprintln!("未能注销前台窗口通知。");
        }
    }
}

/// Call before activating any MoniHop UI. The caller keeps this exact identity
/// across tab changes and refreshes. Never fall back to the first listed app.
pub fn lock_source() -> Option<Window> {
    // SAFETY: read only. A changing foreground is ambiguous, so fail closed.
    let fg = unsafe { win::GetForegroundWindow() };
    let (h, owner) = match classify(fg) {
        Focus::App(s) => s,
        Focus::Tray => LAST.get().in_tray(Instant::now())?,
        Focus::Unknown => return None,
    };
    let w = desktop::inspect_presentable(h)?;
    if desktop::owner_key(h)? != owner || unsafe { win::GetForegroundWindow() } != fg {
        return None;
    }
    Some(w)
}

pub fn at(screens: &[Screen], point: Pt) -> Option<usize> {
    let mut hits = screens
        .iter()
        .enumerate()
        .filter(|(_, m)| win::contains(m.area, point.x, point.y));
    let (index, screen) = hits.next()?;
    (hits.next().is_none()
        && !screen.id.is_empty()
        && screens.iter().filter(|m| m.id == screen.id).count() == 1)
        .then_some(index)
}

pub fn dpi(screen: &Screen) -> u32 {
    screen.dpi()
}
pub fn popup(screen: &Screen, point: Pt, width: i32, height: i32) -> R {
    popup_at(screen.work, point, width, height, dpi(screen))
}
pub fn entry_rect(screen: &Screen, position: Dock) -> R {
    position.rect(screen.work, dpi(screen))
}

fn pixels(dip: i32, dpi: u32) -> i32 {
    (f64::from(dip) * f64::from(dpi) / 96.).round() as i32
}

// Anchor at the tray click / fixed entry center, in physical desktop pixels.
// Use the full design size if any side fits. On a compact work area choose
// the largest safe side and scale both dimensions by the same factor.
fn popup_at(work: R, point: Pt, width: i32, height: i32, dpi: u32) -> R {
    let [l, t, r, b] = work;
    let margin = pixels(12, dpi);
    let gap = (pixels(36, dpi) + 1) / 2 + pixels(8, dpi);
    let (l, t, r, b) = (l + margin, t + margin, r - margin, b - margin);
    if width <= 0 || height <= 0 || r <= l || b <= t {
        return work;
    }
    let x = point.x.clamp(l, r);
    let y = point.y.clamp(t, b);
    let slots = [
        [l, t, r, (point.y - gap).min(b)],
        [l, (point.y + gap).max(t), r, b],
        [l, t, (point.x - gap).min(r), b],
        [(point.x + gap).max(l), t, r, b],
    ];
    let desired = f64::from(dpi) / 96.;
    let mut best = 0.;
    let mut result = [l, t, r, b];
    for (side, [a, c, d, e]) in slots.into_iter().enumerate() {
        let scale = desired
            .min(f64::from(d - a) / f64::from(width))
            .min(f64::from(e - c) / f64::from(height));
        if scale <= best {
            continue;
        }
        best = scale;
        let w = (f64::from(width) * scale).round().max(1.) as i32;
        let h = (f64::from(height) * scale).round().max(1.) as i32;
        let left = match side {
            2 => d - w,
            3 => a,
            _ => (x - w / 2).clamp(a, d - w),
        };
        let top = match side {
            0 => e - h,
            1 => c,
            _ => (y - h / 2).clamp(c, e - h),
        };
        result = [left, top, left + w, top + h];
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: &str, area: R) -> Screen {
        Screen {
            id: id.into(),
            area,
            work: area,
            primary: false,
        }
    }

    #[test]
    fn seam_is_half_open_and_no_screen_is_guessed() {
        let left = screen("L", [-2560, 0, 0, 1440]);
        let right = screen("R", [0, 0, 1920, 1200]);
        let pair = [left.clone(), right.clone()];
        assert_eq!(at(&pair, Pt { x: -1, y: 0 }), Some(0));
        assert_eq!(at(&pair, Pt { x: 0, y: 0 }), Some(1));
        assert_eq!(at(&pair, Pt { x: 0, y: 1200 }), None);
        assert_eq!(at(&[left.clone(), left], Pt { x: -10, y: 200 }), None);
        assert_eq!(at(&[screen("", right.area)], Pt { x: 20, y: 20 }), None);
        assert_eq!(
            at(
                &[screen("R", [-100, 0, 0, 100]), right],
                Pt { x: 20, y: 20 }
            ),
            None
        );
    }

    #[test]
    fn arbitrary_edge_positions_open_inwards_without_overlap() {
        for dpi in [96, 120, 144, 192] {
            let work = [-1920, -100, 0, 1040];
            for edge in 0..4 {
                for at in [0, 2000, 5000, 7258, 10000] {
                    let [x, y, x2, y2] = Dock { edge, at }.rect(work, dpi);
                    let p = Pt {
                        x: (x + x2) / 2,
                        y: (y + y2) / 2,
                    };
                    let [l, t, r, b] = popup_at(work, p, 392, 368, dpi);
                    assert!(r <= x || l >= x2 || b <= y || t >= y2);
                    assert!(l >= work[0] && t >= work[1] && r <= work[2] && b <= work[3]);
                }
            }
        }
    }
    #[test]
    fn popup_opens_up_then_down_or_side_and_never_covers_fixed_entry() {
        let work = [-1920, -100, 0, 1040];
        for i in 0..4 {
            let [x, y, x2, y2] = Dock::legacy(i).rect(work, 120);
            let p = Pt {
                x: (x + x2) / 2,
                y: (y + y2) / 2,
            };
            let [l, t, r, b] = popup_at(work, p, 392, 410, 120);
            assert_eq!((r - l, b - t), (490, 513));
            assert!(l >= -1905 && r <= -15);
            assert!(t >= -85 && b <= 1025);
            assert!(if i < 2 { b <= y - 10 } else { t >= y2 + 10 });
        }
        let p = Pt { x: 860, y: 350 };
        let [l, _, r, _] = popup_at([0, 0, 1500, 700], p, 392, 416, 96);
        assert!(r <= p.x - 26 || l >= p.x + 26);
        assert_eq!(r - l, 392);
    }

    #[test]
    fn popup_fits_small_high_dpi_work_area_without_straddling_pointer() {
        for p in [
            Pt { x: 310, y: 204 },
            Pt { x: 0, y: 0 },
            Pt { x: 639, y: 419 },
        ] {
            let [l, t, r, b] = popup_at([0, 0, 640, 420], p, 392, 444, 192);
            assert!(l >= 24 && t >= 24 && r <= 616 && b <= 396);
            assert!(r > l && b > t && ((r - l) * 444 - (b - t) * 392).abs() <= 444);
            assert!(r <= p.x - 52 || l >= p.x + 52 || b <= p.y - 52 || t >= p.y + 52);
        }
    }

    #[test]
    fn only_known_tray_hosts_from_shell_keep_a_source() {
        for name in [
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "NotifyIconOverflowWindow",
            "TopLevelWindowForOverflowXamlIsland",
        ] {
            assert!(is_tray(name, 42, 42));
            assert!(!is_tray(name, 41, 42));
            assert!(!is_tray(name, 0, 0));
        }
        for name in [
            "Progman",
            "CabinetWClass",
            "WorkerW",
            "#32768",
            "MoniHop.Rust.Panel",
        ] {
            assert!(!is_tray(name, 42, 42));
        }
    }

    #[test]
    fn a_tray_chain_preserves_one_source_but_never_reuses_stale_focus() {
        let mut saved = Last::<i32>::default();
        let now = std::time::Instant::now();
        saved.observe(Focus::Tray, now);
        assert_eq!(saved.in_tray(now), None);
        saved.observe(Focus::App(1), now);
        // A shell click can race pending foreground notifications. Never use
        // the last app unless the transition into the tray was also observed.
        assert_eq!(saved.in_tray(now), None);
        saved.observe(Focus::Tray, now);
        saved.observe(Focus::Tray, now + std::time::Duration::from_secs(2));
        assert_eq!(
            saved.in_tray(now + std::time::Duration::from_secs(3)),
            Some(1)
        );
        assert_eq!(
            saved.in_tray(now + std::time::Duration::from_secs(60)),
            None
        );
        saved.observe(Focus::App(2), now);
        saved.observe(Focus::Unknown, now);
        saved.observe(Focus::Tray, now);
        assert_eq!(saved.in_tray(now), None);
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop and Explorer tray"]
    fn native_hook_rejects_self_and_all_anchors_fit_their_actual_monitors() {
        let tracker = Tracker::start();
        assert!(tracker.available());
        assert!(!Tracker::start().available());
        // SAFETY: these read-only calls receive a null-terminated class name.
        let taskbar =
            unsafe { win::FindWindowW(win::wide("Shell_TrayWnd").as_ptr(), std::ptr::null()) };
        assert!(matches!(classify(taskbar), Focus::Tray));
        assert!(matches!(classify(0), Focus::Unknown));
        let own = win::create("STATIC", "", 0x00cf0000, 0, [24, 24, 200, 150], 0);
        assert_ne!(own, 0);
        let rejected = matches!(classify(own), Focus::Unknown);
        win::destroy(own);
        assert!(rejected);
        assert!(matches!(classify(own), Focus::Unknown));
        drop(tracker);
        assert_eq!(REGISTERED.get(), 0);
        assert!(LAST.get().source.is_none());
        assert!(Tracker::start().available());
        let screens = desktop::screens();
        assert!(!screens.is_empty());
        for (i, m) in screens.iter().enumerate() {
            for c in 0..4 {
                let [x, y, x2, y2] = entry_rect(m, Dock { edge: c, at: 3732 });
                let center = Pt {
                    x: (x + x2) / 2,
                    y: (y + y2) / 2,
                };
                assert_eq!(at(&screens, center), Some(i));
                let [l, t, r, b] = popup(m, center, 392, 448);
                assert!(l >= m.work[0] && t >= m.work[1] && r <= m.work[2] && b <= m.work[3]);
                assert!(r <= x || l >= x2 || b <= y || t >= y2);
            }
        }
    }
}
