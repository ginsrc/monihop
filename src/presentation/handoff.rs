//! Pure policy for leaving the native control session. No system hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Stay,
    Leave,
    Return,
}
pub fn decide(
    focused: bool,
    inside: bool,
    dragging: bool,
    escape: bool,
    edge_ms: u128,
) -> Decision {
    if !focused || !inside || (dragging && escape) {
        Decision::Leave
    } else if !dragging && (escape || edge_ms >= 220) {
        Decision::Return
    } else {
        Decision::Stay
    }
}
pub fn fits(src: [i32; 4], area: [i32; 4]) -> bool {
    area[2] > area[0] && area[3] > area[1] && src.iter().zip(area).all(|(a, b)| a.abs_diff(b) <= 3)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_away_never_warps_the_pointer() {
        assert_eq!(decide(false, true, false, true, 1000), Decision::Leave);
        assert_eq!(decide(true, false, false, false, 0), Decision::Leave);
    }
    #[test]
    fn do_not_interrupt_native_drag() {
        assert_eq!(decide(true, true, true, false, 2000), Decision::Stay);
        assert_eq!(decide(true, true, true, true, 20), Decision::Leave);
    }
    #[test]
    fn exit_by_edge_dwell_or_escape() {
        assert_eq!(decide(true, true, false, false, 20), Decision::Stay);
        assert_eq!(decide(true, true, false, false, 240), Decision::Return);
        assert_eq!(decide(true, true, false, true, 0), Decision::Return);
    }
    #[test]
    fn only_the_fitted_window_can_go_live() {
        let area = [-2560, -180, 0, 1260];
        assert!(fits(area, area));
        assert!(!fits([0, 0, 1920, 1080], area));
        assert!(!fits([-2400, -180, 0, 1260], area));
    }
}
