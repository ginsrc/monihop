//! Geometry in physical pixels, with logical sizes scaled once for the receiving display.
type Rect = [i32; 4];

#[derive(Debug, PartialEq)]
pub enum Release {
    Click,
    Cancel,
    Borrow(usize),
}

#[derive(Default)]
pub struct Pull {
    pub moved: bool,
    pub open: bool,
    pub sliding: bool,
}

impl Pull {
    pub fn track(&mut self, dx: i32, dy: i32, right: bool, dpi: u32) {
        let slop = scale(6, dpi);
        self.moved |= dx.abs().max(dy.abs()) >= slop;
        if !self.moved || self.open || self.sliding {
            return;
        }
        // Keep a small diagonal dead zone. Once picked, the axis stays fixed
        // until release, even while crossing the menu or another display.
        self.sliding = dy.abs() * 4 > dx.abs() * 5;
        let inward = if right { -dx } else { dx };
        self.open = inward * 4 > dy.abs() * 5;
    }
    pub fn release(&self, highlight: Option<usize>, over: Option<usize>) -> Release {
        if !self.moved {
            return Release::Click;
        }
        match over {
            Some(row) if self.open && highlight == Some(row) => Release::Borrow(row),
            _ => Release::Cancel,
        }
    }
}
pub fn scale(n: i32, dpi: u32) -> i32 {
    (n * dpi as i32 + 48) / 96
}
fn travel([_, t, _, b]: Rect, dpi: u32) -> (i32, i32) {
    let free = (b - t - scale(62, dpi)).max(0);
    let margin = scale(7, dpi).min(free / 2);
    (t + margin, free - 2 * margin)
}
pub fn slide_fraction(work: Rect, dpi: u32, y: i32, grab: i32) -> u16 {
    let (top, span) = travel(work, dpi);
    if span == 0 {
        return 5000;
    }
    let offset = (y - grab - top).clamp(0, span) as i64;
    ((offset * 10000 + i64::from(span) / 2) / i64::from(span)) as u16
}
pub fn grip(work: Rect, right: bool, dpi: u32, at: u16) -> Rect {
    let [l, _, r, _] = work;
    let inset = scale(7, dpi);
    let w = scale(20, dpi);
    let h = scale(62, dpi);
    let x = if right { r - inset - w } else { l + inset };
    let (top, span) = travel(work, dpi);
    let y = top + ((i64::from(span) * i64::from(at.min(10000)) + 5000) / 10000) as i32;
    [x, y, x + w, y + h]
}
pub const WIDTH: i32 = 256;
pub fn menu([l, t, r, b]: Rect, handle: Rect, right: bool, dpi: u32, height: i32) -> Rect {
    let gap = scale(8, dpi);
    let w = scale(WIDTH, dpi);
    let h = scale(height, dpi);
    let x = if right {
        handle[0] - gap - w
    } else {
        handle[2] + gap
    };
    let x = x.min(r - gap - w).max(l + gap);
    let y = ((handle[1] + handle[3]) / 2 - scale(69, dpi))
        .min(b - gap - h)
        .max(t + gap);
    [x, y, x + w, y + h]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_or_vertical_motion_never_selects() {
        for (dx, dy) in [(-40, 0), (0, 18), (6, 1)] {
            let mut g = Pull::default();
            g.track(dx, dy, false, 144);
            assert!(!g.open);
            if dy > 2 || dx < 0 {
                assert_eq!(g.release(Some(1), Some(1)), Release::Cancel);
            }
        }
    }
    #[test]
    fn grip_slide_and_inward_pull_lock_the_first_clear_direction() {
        for right in [true, false] {
            let inward = if right { -1 } else { 1 };
            let mut g = Pull::default();
            g.track(5 * inward, 8, right, 144);
            assert_eq!(g.release(None, None), Release::Click);
            g.track(10 * inward, 35, right, 144);
            g.track(140 * inward, 0, right, 144);
            assert!(g.sliding && !g.open);
            assert_eq!(g.release(Some(0), Some(0)), Release::Cancel);
            let mut g = Pull::default();
            g.track(22 * inward, -5, right, 144);
            g.track(10 * inward, 135, right, 144);
            assert!(!g.sliding && g.open);
            assert_eq!(g.release(Some(0), Some(0)), Release::Borrow(0));
        }
    }
    #[test]
    fn grip_slide_preserves_grab_and_clamps_each_end_across_dpis() {
        let work = [-1920, -300, 0, 781];
        for dpi in [96, 120, 144, 192] {
            for right in [true, false] {
                let grip_at = |at| grip(work, right, dpi, at);
                let handle = grip_at(5000);
                for grab in [1, handle[3] - handle[1] - 1] {
                    for delta in [-136, 0, 110] {
                        let next = slide_fraction(work, dpi, handle[1] + grab + delta, grab);
                        assert_eq!(grip_at(next)[1], handle[1] + delta);
                        assert_eq!(grip_at(next)[0], handle[0]);
                    }
                    assert_eq!(slide_fraction(work, dpi, -5000, grab), 0);
                    assert_eq!(slide_fraction(work, dpi, 5000, grab), 10000);
                }
                assert!(grip_at(0)[1] > work[1] && grip_at(10000)[3] < work[3]);
            }
        }
    }
    #[test]
    fn pull_must_end_on_the_highlighted_row() {
        let mut g = Pull::default();
        assert_eq!(g.release(None, None), Release::Click);
        g.track(-20, 0, true, 192);
        assert!(g.open);
        assert_eq!(g.release(Some(0), None), Release::Cancel);
        assert_eq!(g.release(Some(0), Some(1)), Release::Cancel);
        assert_eq!(g.release(Some(0), Some(0)), Release::Borrow(0));
    }
    #[test]
    fn handle_is_inside_work_area_and_pull_reaches_first_row() {
        for dpi in [96, 120, 144, 192] {
            for right in [true, false] {
                let work = [-1920, -300, 0, 780];
                let handle = grip(work, right, dpi, 5000);
                let area = menu(work, handle, right, dpi, 338);
                assert!(handle[0] > work[0] && handle[2] < work[2] && handle[2] - handle[0] >= 18);
                assert!(if right {
                    area[2] < handle[0]
                } else {
                    area[0] > handle[2]
                });
                assert!(
                    area[0] >= work[0]
                        && area[1] >= work[1]
                        && area[2] <= work[2]
                        && area[3] <= work[3]
                );
                let at = (handle[1] + handle[3]) / 2 - area[1];
                assert!((44..94).contains(&(at * 96 / dpi as i32)));
            }
        }
    }
}
