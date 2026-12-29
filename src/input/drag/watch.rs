//! Listen to out-of-process Windows move/size lifecycle notifications only.
//! No global input filter, capture, injection, foreign timer or idle polling.
use super::*;
use std::cell::Cell;

const BEGIN: u32 = 0x000a; // EVENT_SYSTEM_MOVESIZESTART
const END: u32 = 0x000b; // EVENT_SYSTEM_MOVESIZEEND
const SKIP_SELF: u32 = 2; // WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS

type Callback = unsafe extern "system" fn(H, u32, H, i32, i32, u32, u32);
#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        first: u32,
        last: u32,
        dll: H,
        cb: Callback,
        pid: u32,
        tid: u32,
        flags: u32,
    ) -> H;
    fn UnhookWinEvent(hook: H) -> i32;
    fn GetWindow(hwnd: H, what: u32) -> H;
    fn IsZoomed(hwnd: H) -> i32;
}

thread_local! {
    // The Windows event hook and all its notifications belong to this UI thread.
    static WATCH:Cell<(H,H)>=const{Cell::new((0,0))};
}

pub fn set_enabled(owner: H, enabled: bool) -> Result<(), &'static str> {
    let (hook, host) = WATCH.get();
    if enabled && owner == host && hook != 0 {
        return Ok(());
    }
    cancel();
    if hook != 0 {
        // SAFETY: only remove our own hook on the installing thread.
        if unsafe { UnhookWinEvent(hook) } == 0 {
            return Err("无法关闭拖窗提示。请退出后再试。");
        }
        WATCH.set((0, 0));
    }
    if !enabled {
        return Ok(());
    }
    // SAFETY: events run asynchronously in our process. Only the thread that
    // owns MoniHop's control window may install the observer.
    unsafe {
        let mut pid = 0;
        if owner == 0 || GetWindowThreadProcessId(owner, &mut pid) == 0 || pid != std::process::id()
        {
            return Err("无法确认本机控制窗口，未启用拖窗提示。");
        }
        let id = SetWinEventHook(BEGIN, END, 0, event, 0, 0, SKIP_SELF);
        if id == 0 {
            return Err("系统未允许拖窗提示，仍可使用屏幕图送窗。");
        }
        WATCH.set((id, owner));
    }
    Ok(())
}

fn allowed<T>(
    owner: H,
    hwnd: H,
    f: impl FnOnce(&[Screen], Option<&desktop::Undo>) -> T,
) -> Option<T> {
    crate::app::APP.with(|app| {
        let guard = app.try_borrow().ok()?;
        let a = guard.as_ref()?;
        (a.hwnd == owner
            && !a.quick.open()
            && !a.borrow_overlay_open()
            && !a.active()
            && a.prep.is_none()
            && a.loan
                .as_ref()
                .map_or(a.drag, |loan| loan.borrowed_window().hwnd == hwnd))
        .then(|| f(&a.screens, a.loan.as_ref()))
    })
}

pub(super) fn permitted(owner: H, source: &Window, motion: &Motion) -> bool {
    allowed(owner, source.hwnd, |list, loan| {
        list == motion.screens
            && match (loan, motion.view) {
                (Some(loan), View::Return(zone, _)) => {
                    desktop::same_window(loan.borrowed_window(), source)
                        && loan.origin_id() == Some(list[zone.target].id.as_str())
                }
                (None, View::Gate | View::Map(..)) => true,
                _ => false,
            }
    })
    .unwrap_or(false)
}

unsafe extern "system" fn event(
    hook: H,
    kind: u32,
    hwnd: H,
    obj: i32,
    child: i32,
    thread: u32,
    _time: u32,
) {
    let (id, owner) = WATCH.get();
    if id == 0 || hook != id || hwnd == 0 || obj != 0 || child != 0 {
        return;
    }
    match kind {
        BEGIN => start(owner, hwnd, thread),
        END => {
            if !RUN.with_borrow(|r| {
                r.as_ref()
                    .is_some_and(|v| v.hwnd == hwnd && v.timer_owner == owner)
            }) {
                return;
            }
            let Some(screens) = allowed(owner, hwnd, |list, _| list.to_vec()) else {
                cancel();
                return;
            };
            if let Some(index) = complete(hwnd, &screens) {
                // SAFETY: this posts only integers to our own UI. The command
                // consumer requires the one-use, locally verified drop ticket.
                if unsafe { PostMessageW(owner, crate::app::COMMAND, index, hwnd) } == 0 {
                    cancel();
                }
            }
        }
        _ => {}
    }
}

pub(super) fn zoomed(h: H) -> bool {
    unsafe { IsZoomed(h) != 0 }
}

fn start(owner: H, hwnd: H, thread: u32) {
    if !primary() || unsafe { GetForegroundWindow() } != hwnd {
        return;
    }
    cancel();
    // A move can start before the previous popup's deactivation message.
    // Dismiss it without restoring focus to the previously selected app.
    crate::app::APP.with(|app| {
        if let Ok(mut guard) = app.try_borrow_mut()
            && let Some(a) = guard.as_mut()
            && a.hwnd == owner
            && a.quick.open()
            && !a.active()
            && a.prep.is_none()
        {
            a.quick_close(false)
        }
    });
    let Some((screens, loan)) = allowed(owner, hwnd, |list, loan| (list.to_vec(), loan.cloned()))
    else {
        return;
    };
    let Some(start) = pointer() else { return };
    let Some(screen) = screens.iter().find(|s| hit(s.area, start)) else {
        return;
    };
    // SAFETY: read-only checks. Ignore owned, minimized or
    // nonforeground windows, including events delayed past their lifetime.
    unsafe {
        let mut pid = 0;
        if thread == 0
            || GetWindowThreadProcessId(hwnd, &mut pid) != thread
            || pid == std::process::id()
            || GetWindow(hwnd, 4) != 0
            || IsIconic(hwnd) != 0
        {
            return;
        }
    }
    let dpi = screen.dpi();
    // Capture the geometry before COM or process inspection can delay us.
    let restoring = zoomed(hwnd);
    let restore = restoring
        .then(|| desktop::drag_restore_rect(hwnd))
        .flatten();
    let initial = winrect(hwnd);
    if !on_title(initial, start, dpi) {
        return;
    }
    // This existing eligibility path checks integrity level, current virtual
    // desktop, tool windows, shell surfaces and the process's creation time.
    let Some(mut source) = desktop::inspect_presentable(hwnd) else {
        return;
    };
    let Some(mut motion) = for_window(start, dpi, &screens, &source, loan.as_ref(), owner) else {
        return;
    };
    motion.restoring = restoring;
    source.rect = initial;
    if restoring {
        let Some(rect) = restore else { return };
        source.drag_restore = Some(rect);
    }
    if desktop::monitor(&source, &screens) != Some(motion.source)
        || !primary()
        || !permitted(owner, &source, &motion)
        || WATCH.get().1 != owner
        || unsafe { GetForegroundWindow() } != hwnd
    {
        return;
    }
    begin(owner, source, motion);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observer_rejects_invalid_owner_without_installing() {
        assert!(set_enabled(0, true).is_err());
        assert_eq!(WATCH.get(), (0, 0));
        assert!(set_enabled(0, false).is_ok());
    }

    #[test]
    #[ignore = "Installs and removes only our asynchronous move/size subscription on Windows"]
    fn listener_is_optional_and_can_be_torn_down() {
        let class = "MoniHop.Rust.DragWatch.Test.1";
        assert!(register(class, overlay));
        let h = create(class, "", 0x80000000, 0x08000080, [0, 0, 80, 40], 0);
        assert_ne!(h, 0);
        assert_eq!(set_enabled(h, true), Ok(()));
        let before = WATCH.get();
        assert_ne!(before.0, 0);
        assert_eq!(before.1, h);
        assert_eq!(set_enabled(h, true), Ok(()));
        assert_eq!(WATCH.get(), before);
        assert_eq!(set_enabled(h, false), Ok(()));
        assert_eq!(WATCH.get(), (0, 0));
        assert_eq!(set_enabled(h, false), Ok(()));
        destroy(h);
    }
}
