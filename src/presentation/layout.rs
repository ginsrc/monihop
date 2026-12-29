//! Display coordinates are physical pixels. No application window is resized.
pub fn fit((w, h): (i32, i32), (sw, sh): (i32, i32)) -> [i32; 4] {
    crate::presentation::policy::fit([sw, sh], [w, h])
}
pub fn region([l, t, r, b]: [i32; 4], [x, y]: [i32; 2], [u, v]: [i32; 2]) -> Option<[f32; 4]> {
    if !(l..r).contains(&x) || !(t..b).contains(&y) {
        return None;
    }
    let (u, v) = (u.clamp(l, r), v.clamp(t, b));
    if (u - x).abs() < 10 || (v - y).abs() < 10 {
        return None;
    }
    let fx = |p| (p - l) as f32 / (r - l) as f32;
    let fy = |p| (p - t) as f32 / (b - t) as f32;
    Some([fx(x.min(u)), fy(y.min(v)), fx(x.max(u)), fy(y.max(v))])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_display_shape_with_letterboxing_for_private_preview() {
        assert_eq!(fit((800, 600), (2560, 1440)), [0, 75, 800, 525]);
        assert_eq!(fit((2560, 1440), (2560, 1440)), [0, 0, 2560, 1440]);
    }
    #[test]
    fn crop_maps_reverse_drag_and_ignores_preview_margins() {
        let r = [0, 75, 800, 525];
        assert_eq!(region(r, [600, 300], [200, 0]), Some([0.25, 0., 0.75, 0.5]));
        assert_eq!(region(r, [24, 26], [140, 500]), None);
        assert_eq!(region(r, [0, 140], [2, 340]), None);
    }
}
