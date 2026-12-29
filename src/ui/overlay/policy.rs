//! Pure policy for a single invocation. No desktop, rendering or focus side effects.
pub(crate) fn default_target(here: usize, count: usize) -> Option<usize> {
    (count == 2 && here < 2).then(|| 1 - here)
}
pub(crate) fn clamp_page(offset: usize, step: i8, rows: usize, count: usize) -> usize {
    let rows = rows.max(1);
    (offset / rows)
        .saturating_add_signed(isize::from(step))
        .min(count.saturating_sub(1) / rows)
        * rows
}
pub(crate) fn allowed(mode: u8, presenting: bool, borrowed: bool) -> bool {
    match mode {
        0 | 1 => !presenting && !borrowed,
        2 => !presenting,
        3 => !borrowed,
        _ => false,
    }
}
pub(crate) fn commit<T: Eq + Copy>(press: Option<T>, release: Option<T>) -> Option<T> {
    press.filter(|_| press == release)
}
pub(crate) fn navigate<T: Copy + Eq>(choices: &[T], current: Option<T>, back: bool) -> Option<T> {
    let n = choices.len();
    if n == 0 {
        return None;
    }
    let i = current.and_then(|id| choices.iter().position(|v| *v == id));
    let next = match (i, back) {
        (None, false) => 0,
        (None, true) => n - 1,
        (Some(i), true) => (i + n - 1) % n,
        (Some(i), false) => (i + 1) % n,
    };
    Some(choices[next])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_target_requires_one_independent_choice() {
        assert_eq!(default_target(0, 2), Some(1));
        assert_eq!(default_target(1, 2), Some(0));
        for n in [0, 1, 3, 9] {
            assert_eq!(default_target(0, n), None)
        }
        assert_eq!(default_target(2, 2), None);
    }
    #[test]
    fn paging_stops_at_real_rows_even_when_windows_disappear() {
        assert_eq!(clamp_page(0, 1, 4, 5), 4);
        assert_eq!(clamp_page(4, -1, 4, 5), 0);
        assert_eq!(clamp_page(4, 1, 4, 5), 4);
        assert_eq!(clamp_page(4, 0, 4, 0), 0);
        assert_eq!(clamp_page(8, 0, 4, 6), 4);
    }
    #[test]
    fn audience_and_borrow_never_overlap() {
        for mode in 0..=2 {
            assert!(!allowed(mode, true, false))
        }
        assert!(allowed(3, true, false));
        assert!(!allowed(3, false, true));
        assert!(!allowed(0, false, true));
        assert!(allowed(2, false, true));
    }
    #[test]
    fn release_without_matching_press_never_dispatches() {
        assert_eq!(commit(None, Some(1)), None);
        assert_eq!(commit(Some(1), Some(2)), None);
        assert_eq!(commit(Some(1), None), None);
        assert_eq!(commit(Some(1), Some(1)), Some(1));
    }
    #[test]
    fn tab_wraps_and_does_not_select_disabled_or_stale_targets() {
        assert_eq!(navigate(&[2, 4, 9], Some(9), false), Some(2));
        assert_eq!(navigate(&[2, 4, 9], Some(2), true), Some(9));
        assert_eq!(navigate(&[2, 4], Some(7), false), Some(2));
        assert_eq!(navigate(&[], Some(7), true), None);
    }
}
