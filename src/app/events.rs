//! Win32 message handling for the control panel and presentation output.
use super::*;
fn main_proc(h: H, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    if msg == 2 {
        unsafe {
            PostQuitMessage(0);
        }
        return Some(0);
    }
    APP.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            // COM and DWM can pump WM_PAINT inside another handler. The
            // default procedure validates the region without updating hits.
            // Coalesce a redraw after the outer handler releases the state.
            if msg == 0xf && !PAINT_AGAIN.replace(true) {
                unsafe {
                    PostMessageW(h, REDRAW_PANEL, 0, 0);
                }
            }
            if msg == 0x7e || msg == 0x2b1 {
                unsafe {
                    PostMessageW(h, CHANGE, if msg == 0x7e { 2 } else { 1 }, 0);
                }
                return Some(0);
            }
            return None;
        };
        let result = if msg == REDRAW_PANEL {
            Some(0)
        } else {
            dispatch(state.as_mut()?, h, msg, wp, lp)
        };
        drop(state);
        if PAINT_AGAIN.replace(false) && unsafe { IsWindow(h) } != 0 {
            invalidate(h);
        }
        result
    })
}
fn dispatch(a: &mut App, h: H, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    if msg != 0 && msg == a.taskbar {
        a.tray = tray(h, true);
        return Some(0);
    }
    unsafe {
        match msg {
            0xf => {
                let mut ps = Paint::default();
                let dc = BeginPaint(h, &mut ps);
                if dc != 0 {
                    a.paint(dc);
                }
                EndPaint(h, &ps);
            }
            0x318 => {
                a.paint(wp as H);
            }
            0x14 => return Some(1),
            direct::RETURN_FAILED => a.tell("原窗口无法重新最小化，请检查它的状态。"),
            crate::update::CHANGED => a.poll_update(),
            0x113 if wp == 2 => {
                a.poll_update();
                a.update_picker();
                a.reconcile_pins();
                a.borrow_refresh();
            }
            0x113 if quick_shell::TIMERS.contains(&wp) => a.quick_timer(wp),
            0x312 => {
                if let Some(key) = a.borrow.keys.matches(wp, lp) {
                    a.run_hotkey(key)
                }
            }
            drag::RETURN_MSG => {
                if !a.active()
                    && a.prep.is_none()
                    && !a.quick.open()
                    && !a.borrow_overlay_open()
                    && a.loan
                        .as_ref()
                        .is_some_and(|loan| drag::take_return(wp as H, loan, &a.screens))
                {
                    a.borrow_finish_action(false);
                }
            }
            quick_shell::TOGGLE => {
                if let Err(e) = a.quick_toggle(cursor(), 0, false) {
                    a.show_full();
                    a.tell(e)
                }
            }

            0x84 => {
                let origin = pos(h);
                let x = lp as i16 as i32 - origin.x;
                let y = (lp >> 16) as i16 as i32 - origin.y;
                let drag_height = if a.compact {
                    client(h)[3]
                } else {
                    client(h)[2] * 56 / WIDTH
                };
                if (0..drag_height).contains(&y) && !a.hits.iter().any(|(r, _)| contains(*r, x, y))
                {
                    return Some(2);
                }
                return None;
            }
            0x20a
                if (a.picker_open || a.mode == 1)
                    && !a.compact
                    && a.prep.is_none()
                    && !a.is_projecting()
                    && a.list.len() > 3 =>
            {
                let amount = (wp >> 16) as i16;
                if amount != 0 {
                    action(
                        a,
                        if amount > 0 {
                            Action::Back
                        } else {
                            Action::Next
                        },
                    );
                }
            }
            0x113 if wp == 1 => {
                a.tick();
                a.quick_after_tick();
            }
            0x200..=0x202 => {
                let x = lp as i16 as i32;
                let y = (lp >> 16) as i16 as i32;
                let hit = a
                    .hits
                    .iter()
                    .find(|(r, _)| contains(*r, x, y))
                    .map(|(_, id)| *id);
                if hit != a.over {
                    a.over = hit;
                    invalidate(h)
                }
                if msg == 0x201 {
                    a.pressed = hit
                }
                if msg == 0x202
                    && a.pressed.take() == hit
                    && let Some(id) = hit
                {
                    action(a, id)
                }
            }
            0x100 if wp == 27 => {
                if a.picker_open {
                    action(a, Action::WindowMenu)
                } else if a.prep.is_some() {
                    action(a, Action::Cancel)
                } else if a.active() {
                    action(a, Action::Black)
                } else {
                    action(a, Action::Hide)
                }
            }
            0x112 if wp & 0xfff0 == 0xf060 && a.tray => action(a, Action::Hide),
            0x100 if wp == 0x74 => action(a, Action::Refresh),
            0x8042 if lp == 0x202 || lp == 0x205 => {
                if let Err(e) = a.quick_toggle(cursor(), 0, lp == 0x205) {
                    a.show_full();
                    a.tell(e)
                } else if lp == 0x202 && a.borrow.prefs.tray_full && a.quick.open() {
                    a.quick_exec(quick_view::Cmd::Panel);
                }
            }
            // WM_MOVING and WM_WINDOWPOSCHANGING also cover shell-initiated moves.
            0x216 if lp != 0 => {
                let next = &mut *(lp as *mut R);
                if !a.permits_panel(*next) {
                    *next = winrect(h);
                    return Some(1);
                }
                return None;
            }
            0x46 if lp != 0 && (a.prep.is_some() || a.active()) => {
                use windows::Win32::UI::WindowsAndMessaging::WINDOWPOS;
                let next = &mut *(lp as *mut WINDOWPOS);
                let [l, t, r, b] = winrect(h);
                let (x, y) = if next.flags.0 & 2 != 0 {
                    (l, t)
                } else {
                    (next.x, next.y)
                };
                let (w, bh) = if next.flags.0 & 1 != 0 {
                    (r - l, b - t)
                } else {
                    (next.cx, next.cy)
                };
                if !a.permits_panel([x, y, x.saturating_add(w), y.saturating_add(bh)]) {
                    next.flags.0 |= 3;
                    return Some(0);
                }
                return None;
            }
            0x003 if viewable(h) => {
                a.panel_position();
            }
            0x232 => {
                a.panel_position();
                invalidate(h);
            }
            0x02e0 => {
                if lp != 0 {
                    let suggested = *(lp as *const R);
                    if a.permits_panel(suggested) {
                        place(h, suggested, 0, false);
                    }
                }
                a.panel_position();
                a.mirror();
                invalidate(h)
            }
            5 => {
                if wp == 1 && a.prep.is_some() {
                    a.cancel();
                } else {
                    a.panel_position();
                    a.mirror();
                }
            }
            0x007e | 0x02b1 | 0x0218 | CHANGE => {
                let display_notice = msg == 0x7e || (msg == CHANGE && wp == 2);
                if display_notice && a.expected_mode_notice() {
                    return Some(0);
                }
                if display_notice
                    || msg == 0x2b1
                    || (msg == 0x218 && wp == 4)
                    || (msg == CHANGE && wp == 1)
                {
                    a.borrow_close();
                    a.quick_close(false);
                    a.toast_hide();
                    drag::cancel();
                    let was_active = a.active();
                    if a.active() {
                        a.protect();
                    } else {
                        a.cancel();
                    }
                    a.refresh();
                    if was_active && a.active() && viewable(a.guard) {
                        a.tell("系统或屏幕状态已变。已中断展示，重新核对会议屏。");
                    }
                } else if msg == CHANGE {
                    a.tick();
                    a.refresh();
                }
                if msg == 0x218 {
                    return Some(1);
                }
            }
            project::REQUEST => a.control_request(wp),
            COMMAND => a.quick_drop(lp, wp),
            0x10 | crate::update::RESTART => {
                if msg == crate::update::RESTART && !a.begin_restart() {
                    return Some(0);
                }
                a.borrow_close();
                a.quick_close(false);
                if a.active()
                    && let Err(e) = a.end_display()
                {
                    a.tell(e);
                    return Some(0);
                }
                if a.loan.is_some()
                    && !confirm(
                        h,
                        "还有借入窗口。要直接保留当前位置并退出吗？\n选择「否」可回到借窗口页送回。",
                    )
                {
                    return Some(0);
                }
                if a.active() || a.prep.is_some() {
                    a.abort_display();
                }
                if a.smart_returns.pending()
                    && !confirm(
                        h,
                        "原窗口尚未恢复。退出后将由保护进程尝试恢复。仍要退出吗？",
                    )
                {
                    return Some(0);
                }
                a.borrow_shutdown();
                a.quick_shutdown();
                if a.tray {
                    tray(h, false);
                }
                WTSUnRegisterSessionNotification(h);
                destroy(h);
            }
            _ => return None,
        }
    }
    Some(0)
}
pub(super) unsafe extern "system" fn wnd(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    main_proc(h, msg, wp, lp).unwrap_or_else(|| unsafe { DefWindowProcW(h, msg, wp, lp) })
}
pub(super) unsafe extern "system" fn video(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(result) = review::video_message(h, msg, wp, lp) {
        return result;
    }
    match msg {
        0x10 => 0,
        0x21 => 3, // MA_NOACTIVATE
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}
