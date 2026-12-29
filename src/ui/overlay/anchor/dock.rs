//! Per-display edge position in physical work-area coordinates.
//! Only the side and fraction of the usable travel survive a DPI change.
type Area = [i32; 4];
const SCALE: i64 = 10_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dock {
    /// Clockwise from the top. The fraction increases rightwards or downwards.
    pub edge: u8,
    pub at: u16,
}
impl Default for Dock {
    fn default() -> Self {
        Self { edge: 1, at: 7000 }
    }
}

fn scaled(dip: i32, dpi: u32) -> i32 {
    ((i64::from(dip) * i64::from(dpi) + 48) / 96) as i32
}

impl Dock {
    pub fn legacy(corner: u8) -> Self {
        Self {
            edge: if matches!(corner, 1 | 2) { 3 } else { 1 },
            at: if corner < 2 { 10_000 } else { 0 },
        }
    }

    pub fn label(self) -> String {
        let name = ["顶部", "右侧", "底部", "左侧"][self.edge.min(3) as usize];
        format!("{name} · {}%", (self.at.min(10000) + 50) / 100)
    }

    /// Safe range of physical top-left coordinates, after accounting for
    /// the full hit target and taskbar. Very small areas lose the inset first.
    fn travel([l, t, r, b]: Area, dpi: u32) -> (Area, i32) {
        let short = (r - l).min(b - t).max(0);
        let wh = scaled(36, dpi).min(short);
        let gap = scaled(6, dpi).min((short - wh) / 2);
        (
            [
                l + gap,
                t + gap,
                (r - gap - wh).max(l + gap),
                (b - gap - wh).max(t + gap),
            ],
            wh,
        )
    }
    pub fn rect(self, work: Area, dpi: u32) -> Area {
        let ([l, t, r, b], s) = Self::travel(work, dpi);
        let place = |start: i32, end: i32| {
            start
                + ((i64::from(end - start) * i64::from(self.at.min(10000)) + SCALE / 2) / SCALE)
                    as i32
        };
        let (x, y) = match self.edge {
            0 => (place(l, r), t),
            1 => (r, place(t, b)),
            2 => (place(l, r), b),
            _ => (l, place(t, b)),
        };
        [x, y, x + s, y + s]
    }

    pub fn snap(work: Area, dpi: u32, [x, y]: [i32; 2], previous: u8) -> Self {
        let ([l, t, r, b], _) = Self::travel(work, dpi);
        let (x, y) = (x.clamp(l, r), y.clamp(t, b));
        let distance = [y - t, r - x, b - y, x - l];
        let mut edge = previous.min(3) as usize;
        for i in 0..4 {
            if distance[i] < distance[edge] {
                edge = i
            }
        }
        let (offset, length) = if matches!(edge, 0 | 2) {
            (x - l, r - l)
        } else {
            (y - t, b - t)
        };
        let len = i64::from(length.max(1));
        let at = ((i64::from(offset) * SCALE + len / 2) / len) as u16;
        Self {
            edge: edge as u8,
            at,
        }
    }
}

/// Give a pinned entry priority over secondary overlays. Try the nearest
/// available slot above or below the pin, then either horizontal side.
pub fn avoid(rect: Area, pin: Option<Area>, work: Area, gap: i32) -> Area {
    let Some([l, t, r, b]) = pin else {
        return rect;
    };
    let [x, y, x2, y2] = rect;
    if r + gap <= x || x2 + gap <= l || b + gap <= y || y2 + gap <= t {
        return rect;
    }
    let (w, h) = (x2 - x, y2 - y);
    let fits = |c: &Area| c[0] >= work[0] && c[1] >= work[1] && c[2] <= work[2] && c[3] <= work[3];
    [[x, t - gap - h, x2, t - gap], [x, b + gap, x2, b + gap + h]]
        .into_iter()
        .filter(fits)
        .min_by_key(|rc| rc[1].abs_diff(y))
        .or_else(|| {
            [[l - gap - w, y, l - gap, y2], [r + gap, y, r + gap + w, y2]]
                .into_iter()
                .filter(fits)
                .min_by_key(|rc| rc[0].abs_diff(x))
        })
        .unwrap_or(rect)
}
#[cfg(test)]
mod tests {
    use super::*;
    const WORK: Area = [-2560, -700, 0, 680];

    #[test]
    fn all_four_edges_keep_arbitrary_offsets_on_negative_screens() {
        for dpi in [96, 120, 144, 192] {
            for edge in 0..4 {
                for at in [0, 103, 2100, 3444, 6939, 9900, 10000] {
                    let d = Dock { edge, at };
                    let rc = d.rect(WORK, dpi);
                    assert_eq!(rc[2] - rc[0], scaled(36, dpi));
                    assert!(
                        rc[0] >= WORK[0]
                            && rc[1] >= WORK[1]
                            && rc[2] <= WORK[2]
                            && rc[3] <= WORK[3]
                    );
                    let got = Dock::snap(WORK, dpi, [rc[0], rc[1]], edge);
                    assert_eq!(got.edge, edge);
                    assert!(got.at.abs_diff(at) <= 5, "{d:?} -> {got:?}");
                    assert_eq!(got.rect(WORK, dpi), rc);
                }
            }
        }
    }
    #[test]
    fn nearest_edge_keeps_the_grabbed_window_origin_and_ties_are_stable() {
        let w = [0, 0, 1048, 1048];
        assert_eq!(Dock::snap(w, 96, [300, 190], 3), Dock { edge: 0, at: 2940 });
        assert_eq!(Dock::snap(w, 96, [900, 540], 0), Dock { edge: 1, at: 5340 });
        assert_eq!(Dock::snap(w, 96, [602, 991], 0), Dock { edge: 2, at: 5960 });
        assert_eq!(Dock::snap(w, 96, [6, 186], 2), Dock { edge: 3, at: 1800 });
        assert_eq!(Dock::snap(w, 96, [506, 506], 3).edge, 3);
        assert_eq!(Dock::snap(w, 96, [-66, 300], 1).at, 2940);
    }
    #[test]
    fn old_corners_keep_orientation_and_rotation_preserves_relative_position() {
        let w = [0, 0, 1048, 1048];
        for (i, expected) in [
            [1006, 1006, 1042, 1042],
            [6, 1006, 42, 1042],
            [6, 6, 42, 42],
            [1006, 6, 1042, 42],
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(Dock::legacy(i as u8).rect(w, 96), *expected);
        }
        let mid = Dock { edge: 1, at: 5000 };
        assert_eq!(mid.rect([-640, -200, 144, 1200], 144), [81, 473, 135, 527]);
        assert_eq!(Dock::default().label(), "右侧 · 70%");
    }
    #[test]
    fn small_or_changed_work_areas_never_produce_offscreen_entries() {
        assert_eq!(Dock::default().rect([5, -9, 25, 11], 192), [5, -9, 25, 11]);
        assert_eq!(Dock::default().rect([5, 5, 5, 5], 96), [5, 5, 5, 5]);
    }
    #[test]
    fn notices_and_grip_yield_only_when_the_pin_would_overlap() {
        let pin = [100, 300, 136, 336];
        let grip = [100, 275, 120, 337];
        assert_eq!(
            avoid(grip, Some(pin), [0, 0, 1200, 600], 8),
            [100, 230, 120, 292]
        );
        let notice = [66, 260, 400, 332];
        assert_eq!(
            avoid(notice, Some(pin), [0, 0, 1200, 340], 8),
            [66, 220, 400, 292]
        );
        assert_eq!(avoid(grip, None, [0, 0, 1200, 600], 8), grip);
    }
}
