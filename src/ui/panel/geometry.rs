//! Pure geometry of the desk window and the physical monitor targets.
type Box4 = [i32; 4];
/// Fit all monitors at one scale. Reserve space below *each* device for
/// its stand and label. On an illegible layout use the numbered list.
pub fn fit(screens: &[Box4], [x, y, r, b]: Box4) -> Option<Vec<Box4>> {
    if screens.is_empty()
        || screens.len() > 4
        || screens.iter().any(|v| v[2] <= v[0] || v[3] <= v[1])
    {
        return None;
    }
    let min = |k: usize| screens.iter().map(|v| v[k]).min().unwrap();
    let max = |k: usize| screens.iter().map(|v| v[k]).max().unwrap();
    let (w, h) = (r - x - 32, b - y - 70);
    if w < 90 || h < 46 {
        return None;
    }
    // For a single row, align on the baseline and leave equal gaps even
    // when Windows desktop coordinates have widely separated origins.
    let row = min(3) > max(1);
    if row {
        let gap = if screens.len() < 3 { 24 } else { 16 };
        let sum: i64 = screens
            .iter()
            .map(|a| i64::from(a[2]) - i64::from(a[0]))
            .sum();
        let high = screens
            .iter()
            .map(|a| i64::from(a[3]) - i64::from(a[1]))
            .max()?;
        let scale = (f64::from(w - gap * (screens.len() as i32 - 1)) / sum as f64)
            .min(f64::from(h) / high as f64);
        let mut order: Vec<_> = (0..screens.len()).collect();
        order.sort_by_key(|&i| screens[i][0]);
        let mut out = vec![[0; 4]; screens.len()];
        let mut l =
            (x + r - (sum as f64 * scale).round() as i32 - gap * (screens.len() as i32 - 1)) / 2;
        let base = (y + b - 44 + (high as f64 * scale).round() as i32) / 2;
        for i in order {
            let a = screens[i];
            let dx = ((f64::from(a[2]) - f64::from(a[0])) * scale).round() as i32;
            let dy = ((f64::from(a[3]) - f64::from(a[1])) * scale).round() as i32;
            if dx < 92 || dy < 46 {
                return None;
            }
            out[i] = [l, base - dy, l + dx, base];
            l += dx + gap;
        }
        return Some(out);
    }
    None
}
pub fn shell([l, t, r, b]: Box4, dpi: u32, small: bool) -> Box4 {
    let (width, height) = if small { (520, 74) } else { (706, 534) };
    let pad = (((r - l).min(b - t) - 1) / 4).clamp(0, 16);
    let scale = (dpi.max(96) as f64 / 96.)
        .min(f64::from((r - l - 2 * pad).max(1)) / width as f64)
        .min(f64::from((b - t - 2 * pad).max(1)) / height as f64);
    let (w, h) = (
        (width as f64 * scale).round() as i32,
        (height as f64 * scale).round() as i32,
    );
    let x = if small {
        l + (r - l - w) / 2
    } else {
        r - pad - w
    };
    let y = if small {
        b - pad - h
    } else {
        t + (b - t - h) / 2
    };
    [x, y, x + w, y + h]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_order_with_negative_origins_and_stands() {
        let layout = fit(
            &[[0, 0, 1920, 1200], [-2560, -165, 0, 1275]],
            [175, 140, 681, 367],
        )
        .unwrap();
        let [a, b] = [layout[0], layout[1]];
        assert!(b[2] + 12 <= a[0] && a[2] - a[0] < b[2] - b[0]);
        for [l, t, r, b] in layout {
            assert!(l >= 181 && r <= 675 && t >= 146 && b + 50 <= 367)
        }
    }
    #[test]
    fn portrait_vertical_stack_uses_list_if_space_is_too_small() {
        let layout = fit(
            &[[0, 0, 900, 1600], [0, -1080, 1920, 0]],
            [175, 140, 681, 367],
        );
        assert!(layout.as_ref().is_none_or(|v| v[1][3] + 54 <= v[0][1]));
        assert!(fit(&[[0, 0, 0, 0]], [0, 0, 500, 300]).is_none());
    }
    #[test]
    fn desk_and_control_strip_stay_in_their_work_area() {
        for outer in [
            [-1280, 10, 0, 730],
            [8, 10, 850, 580],
            [-3840, -2160, 0, -58],
        ] {
            for dpi in [96, 120, 144, 240] {
                for small in [true, false] {
                    let [l, t, r, b] = shell(outer, dpi, small);
                    assert!(
                        l >= outer[0]
                            && r <= outer[2]
                            && t >= outer[1]
                            && b <= outer[3]
                            && r > l
                            && b > t
                    );
                    if small {
                        assert!(b - t <= 220 && outer[3] - b <= 52);
                    }
                }
            }
        }
    }
}
