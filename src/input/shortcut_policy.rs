//! Routing precedes every registered action. While recording a combination
//! even a registered key belongs to the editor, never to the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Edit,
    Ignore,
    Run,
}
pub fn route(recording: bool, protected: bool, held: bool) -> Route {
    if recording {
        Route::Edit
    } else if protected || held {
        Route::Ignore
    } else {
        Route::Run
    }
}

pub const WIDTH: i32 = 706;
pub const HEIGHT: i32 = 510;
type Rect = [i32; 4];
pub fn panel([l, t, r, b]: Rect, [x, y]: [i32; 2], dpi: u32) -> Rect {
    let inset = 12.min((r - l).min(b - t).max(0) / 8);
    let scale = (f64::from(dpi) / 96.)
        .min(f64::from(r - l - inset * 2) / f64::from(WIDTH))
        .min(f64::from(b - t - inset * 2) / f64::from(HEIGHT));
    let width = (f64::from(WIDTH) * scale).round() as i32;
    let height = (f64::from(HEIGHT) * scale).round() as i32;
    let left = (x - width / 2).min(r - inset - width).max(l + inset);
    let top = (y - height / 2).min(b - inset - height).max(t + inset);
    [left, top, left + width, top + height]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_wins_over_global_commands() {
        assert_eq!(route(true, false, false), Route::Edit);
        assert_eq!(route(true, false, true), Route::Edit);
    }
    #[test]
    fn no_jump_during_drag_or_presentation() {
        assert_eq!(route(false, false, true), Route::Ignore);
        assert_eq!(route(false, true, false), Route::Ignore);
        assert_eq!(route(false, false, false), Route::Run);
    }
    #[test]
    fn keyboard_manager_stays_inside_any_work_area() {
        for (work, at, dpi) in [
            ([-2560, 0, 0, 1400], [-2, 1390], 144),
            ([0, -720, 980, 0], [0, -720], 192),
            ([0, 0, 600, 380], [590, 379], 168),
        ] {
            let [x, y, r, b] = panel(work, at, dpi);
            assert!(x > work[0] && y > work[1] && r < work[2] && b < work[3]);
            assert!(r > x && b > y && ((r - x) * HEIGHT - (b - y) * WIDTH).abs() <= WIDTH);
        }
    }
}
