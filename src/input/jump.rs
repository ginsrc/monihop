//! Hotkey cursor routing over physical desktop pixels. Do not rely on the
//! primary-first order used by the display picker.
use crate::app::*;
use crate::input::hotkeys::Hotkey;
use crate::platform::desktop;
use crate::platform::desktop::Screen;
use crate::platform::win::*;

type Point = [i32; 2];

#[link(name = "user32")]
unsafe extern "system" {
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetClipCursor(rect: *mut R) -> i32;
}

fn position() -> Result<Point, String> {
    let mut p = Pt::default();
    // SAFETY: p is initialized and exclusively borrowed for this call.
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return Err(format!(
            "无法获取指针位置（{}）。",
            std::io::Error::last_os_error()
        ));
    }
    Ok([p.x, p.y])
}

fn mouse_down() -> bool {
    // Only check current button state. A hotkey must not carry a drag into
    // another application. Windows reports physical buttons even if swapped.
    [1, 2, 4, 5, 6]
        .iter()
        .any(|&v| unsafe { GetAsyncKeyState(v) < 0 })
}

fn unchanged(screens: &[Screen], live: &[Screen]) -> bool {
    !different(screens, live)
}

fn valid([l, t, r, b]: R) -> bool {
    r.checked_sub(l).is_some_and(|w| w > 0) && b.checked_sub(t).is_some_and(|h| h > 0)
}

fn plan(
    screens: &[Screen],
    at: Point,
    key: Hotkey,
    relative: bool,
) -> Result<(usize, Point), &'static str> {
    if screens.len() < 2 {
        return Err("请先连接独立扩展屏。");
    }
    for (i, s) in screens.iter().enumerate() {
        if s.id.is_empty()
            || !valid(s.area)
            || screens[..i]
                .iter()
                .any(|a| a.id.eq_ignore_ascii_case(&s.id) || !physically_separate(a.area, s.area))
        {
            return Err("显示器标识或布局不明确，未移动鼠标。");
        }
    }
    let source = screens
        .iter()
        .position(|s| contains(s.area, at[0], at[1]))
        .ok_or("无法确认鼠标所在屏。")?;
    let target = match key {
        Hotkey::Next | Hotkey::Previous => {
            // Legacy order is left to right, top to bottom within a column.
            // Equal origins would overlap and are already rejected above.
            let mut order: Vec<_> = (0..screens.len()).collect();
            order.sort_unstable_by_key(|&i| (screens[i].area[0], screens[i].area[1]));
            let index = order
                .iter()
                .position(|&i| i == source)
                .ok_or("无法确认鼠标所在屏。")?;
            let n = order.len();
            order[(index + if key == Hotkey::Next { 1 } else { n - 1 }) % n]
        }
        Hotkey::Primary => {
            let mut candidates = screens.iter().enumerate().filter(|(_, s)| s.primary);
            let (i, _) = candidates.next().ok_or("无法确认主屏。")?;
            if candidates.next().is_some() {
                return Err("无法确认主屏。");
            }
            if source == i {
                return Err("鼠标已在主屏。");
            }
            i
        }
        Hotkey::Borrow => return Err("此快捷键不用于跳鼠标。"),
    };
    let from = screens[source].area;
    let to = screens[target].area;
    let destination = if relative {
        // Integer floor keeps each axis inside its half-open target bounds.
        // Widen before multiplying so large and negative virtual origins work.
        let axis = |i: usize| {
            let offset = i64::from(at[i] - from[i]);
            let width = i64::from(to[i + 2] - to[i]);
            to[i] + (offset * width / i64::from(from[i + 2] - from[i])) as i32
        };
        [axis(0), axis(1)]
    } else {
        let work = screens[target].work;
        if !valid(work) {
            return Err("目标屏工作区不可用。");
        }
        let [l, t, r, b] = work;
        [l + (r - l) / 2, t + (b - t) / 2]
    };
    if !contains(to, destination[0], destination[1]) {
        return Err("目标屏工作区已改变，请重试。");
    }
    Ok((target, destination))
}

fn verify(expected: Point, actual: Point) -> Result<(), &'static str> {
    if expected == actual {
        Ok(())
    } else {
        Err("指针落点已改变，未重复跳转。")
    }
}

pub(crate) fn execute(screens: &[Screen], key: Hotkey, relative: bool) -> Result<usize, String> {
    if mouse_down() {
        return Err("请先松开鼠标再切屏。".into());
    }
    let start = position()?;
    let live = desktop::screens();
    if !unchanged(screens, &live) {
        return Err("屏幕已变化，请重新切屏。".into());
    }
    let at = position()?;
    let (target, destination) = plan(&live, at, key, relative)?;
    if !live
        .iter()
        .any(|s| contains(s.area, start[0], start[1]) && contains(s.area, at[0], at[1]))
    {
        return Err("鼠标已跨屏，取消本次跳转。".into());
    }
    let mut clip = [0; 4];
    // SAFETY: clip has the RECT ABI. Never remove an application's clip or
    // invoke SetCursorPos if Windows would clamp the cursor to the wrong place.
    if unsafe { GetClipCursor(&mut clip) } == 0 {
        return Err(format!(
            "无法检查指针范围（{}）。",
            std::io::Error::last_os_error()
        ));
    }
    if !contains(clip, destination[0], destination[1]) {
        return Err("当前应用限制了指针范围，未移动鼠标。".into());
    }
    if mouse_down() {
        return Err("请先松开鼠标再切屏。".into());
    }
    // SAFETY: both coordinates were checked against the live output and clip.
    // Read back once. Never activate a window, click or chase new user input.
    if unsafe { SetCursorPos(destination[0], destination[1]) } == 0 {
        return Err(format!(
            "移动鼠标失败（{}）。",
            std::io::Error::last_os_error()
        ));
    }
    verify(destination, position()?)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Hotkey::{Borrow, Next, Previous, Primary};

    fn screen(id: &str, area: R, primary: bool) -> Screen {
        Screen {
            id: id.into(),
            area,
            work: area,
            primary,
        }
    }

    fn displays() -> Vec<Screen> {
        vec![
            screen("main", [0, 0, 1920, 1080], true),
            screen("top", [-1200, -1440, 0, 0], false),
            screen("left", [-2560, 0, 0, 1440], false),
            screen("low", [-1200, 1440, 0, 2040], false),
        ]
    }

    #[test]
    fn follows_legacy_left_then_top_order_and_wraps_both_ways() {
        let list = displays();
        let order = [2, 1, 3, 0];
        for (n, &from) in order.iter().enumerate() {
            let [x, y, _, _] = list[from].area;
            assert_eq!(
                plan(&list, [x, y], Next, false).unwrap().0,
                order[(n + 1) % 4]
            );
            assert_eq!(
                plan(&list, [x, y], Previous, false).unwrap().0,
                order[(n + 3) % 4]
            );
        }
    }

    #[test]
    fn landing_uses_work_center_or_full_screen_relative_coordinates() {
        let mut list = displays();
        list[0].work = [0, 0, 1920, 1040];
        assert_eq!(
            plan(&list, [-1920, 360], Primary, false),
            Ok((0, [960, 520]))
        );
        assert_eq!(
            plan(&list, [-1920, 360], Primary, true),
            Ok((0, [480, 270]))
        );
        assert_eq!(plan(&list, [1919, 1079], Next, true), Ok((2, [-2, 1438])));
        assert_eq!(
            plan(&list, [-1, 1439], Primary, true),
            Ok((0, [1919, 1079]))
        );
        assert!(plan(&list, [5, 4], Primary, false).is_err());
    }

    #[test]
    fn rejects_gaps_ambiguous_devices_invalid_geometry_and_wrong_action() {
        let mut list = displays();
        assert!(plan(&list[..1], [0, 0], Next, false).is_err());
        assert!(plan(&list, [30, -5], Next, false).is_err());
        assert!(plan(&list, [0, 0], Borrow, false).is_err());
        list[2].id.clear();
        assert!(plan(&list, [0, 0], Next, false).is_err());
        list[2].id = "MAIN".into();
        assert!(plan(&list, [0, 0], Next, false).is_err());
        list[2].id = "external".into();
        list[2].area[2] = 42;
        assert!(plan(&list, [0, 0], Next, false).is_err());
        list[2].area[2] = -2560;
        assert!(plan(&list, [0, 0], Next, false).is_err());
    }

    #[test]
    fn rejects_layout_or_identity_changes_and_clipped_landings() {
        let list = displays();
        assert!(unchanged(&list, &list));
        let mut changed = list.clone();
        changed[1].area[1] -= 1;
        assert!(!unchanged(&list, &changed));
        assert!(!unchanged(&list, &list[..3]));
        changed = list.clone();
        changed[1].id = "replacement".into();
        assert!(!unchanged(&list, &changed));
        assert!(verify([-10, 50], [-10, 50]).is_ok());
        assert!(verify([-10, 50], [0, 50]).is_err());
    }
    #[test]
    #[ignore = "Windows, explicit MONIHOP_JUMP_TEST=1, two idle displays"]
    fn native_jump_restores_pointer() {
        if std::env::var("MONIHOP_JUMP_TEST").as_deref() != Ok("1") {
            return;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetThreadDpiAwarenessContext(ctx: isize) -> isize;
        }
        struct RestoreDpi(isize);
        impl Drop for RestoreDpi {
            fn drop(&mut self) {
                // SAFETY: Restore the mode of this test thread only.
                unsafe {
                    SetThreadDpiAwarenessContext(self.0);
                }
            }
        }
        // SAFETY: opt in to PMv2 for this test thread, as in production.
        let previous = unsafe { SetThreadDpiAwarenessContext(-4) };
        assert_ne!(previous, 0);
        let _dpi = RestoreDpi(previous);
        let screens = desktop::screens();
        let before = position().unwrap();
        let (target, destination) = plan(&screens, before, Next, false).unwrap();
        let foreground = unsafe { GetForegroundWindow() };
        assert!(
            !mouse_down() && position().unwrap() == before,
            "Pointer busy before test"
        );
        let result = execute(&screens, Next, false);
        let landed = position().unwrap();
        if landed == destination && !mouse_down() && position().unwrap() == destination {
            // SAFETY: restore only our own stationary test move. Do not fight
            // a new drag, changed clip or a user who has moved the pointer.
            let mut clip = [0; 4];
            if unsafe { GetClipCursor(&mut clip) } != 0 && contains(clip, before[0], before[1]) {
                assert_ne!(unsafe { SetCursorPos(before[0], before[1]) }, 0);
            }
        }
        assert_eq!(result, Ok(target));
        assert_eq!(landed, destination);
        assert_eq!(position().unwrap(), before);
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
    }
}
