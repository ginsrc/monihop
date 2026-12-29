//! Pure publication policy. No Win32 objects or captured pixels belong here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Output {
    #[default]
    Idle,
    Live(isize),
    Frozen(isize),
    Black,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    sequence: u64,
    source: isize,
}
#[derive(Default)]
pub struct Gate {
    pub output: Output,
    sequence: u64,
    preview: Option<Ticket>,
    prepared: bool,
}
impl Gate {
    pub fn choose(&mut self, source: isize) -> Ticket {
        self.sequence = self.sequence.wrapping_add(1);
        let key = Ticket {
            sequence: self.sequence,
            source,
        };
        self.preview = Some(key);
        self.prepared = false;
        key
    }
    pub fn ready(&mut self, t: Ticket) {
        if Some(t) == self.preview {
            self.prepared = true
        }
    }
    pub fn cancel(&mut self) {
        self.preview = None;
        self.prepared = false;
    }
    pub fn can_publish(&self, t: Ticket) -> bool {
        self.prepared && self.preview == Some(t) && t.source != 0
    }
    pub fn publish(&mut self, t: Ticket) -> bool {
        if !self.can_publish(t) {
            return false;
        }
        self.cancel();
        self.output = Output::Live(t.source);
        true
    }
    pub fn freeze(&mut self) {
        self.cancel();
        if let Output::Live(id) = self.output {
            self.output = Output::Frozen(id);
        }
    }
    pub fn black(&mut self) {
        self.cancel();
        self.output = Output::Black;
    }
    pub fn reset(&mut self) {
        self.cancel();
        self.output = Output::Idle;
    }
}
/// A minimized source keeps the last approved frame. This is independent
/// from a user freeze, which revokes live output until an explicit action.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Continuity {
    #[default]
    Live,
    Minimized,
    Waiting,
}

impl Continuity {
    pub fn paused(self) -> bool {
        self != Self::Live
    }

    pub fn minimize(&mut self, output: Output) -> bool {
        if !matches!(output, Output::Live(_)) || *self == Self::Minimized {
            return false;
        }
        *self = Self::Minimized;
        true
    }
    pub fn restored(&mut self, output: Output) -> bool {
        if !matches!(output, Output::Live(_)) || *self != Self::Minimized {
            return false;
        }
        *self = Self::Waiting;
        true
    }
    pub fn presented(&mut self, fresh: bool) -> bool {
        if !fresh || *self != Self::Waiting {
            return false;
        }
        *self = Self::Live;
        true
    }
}

pub fn map_point([l, t, r, b]: [i32; 4], [x, y]: [i32; 2]) -> Option<(f32, f32)> {
    if !(l..r).contains(&x) || !(t..b).contains(&y) {
        return None;
    }
    Some((
        (x - l) as f32 / (r - l) as f32,
        (y - t) as f32 / (b - t) as f32,
    ))
}
pub fn fit([w, h]: [i32; 2], [width, height]: [i32; 2]) -> [i32; 4] {
    if w <= 0 || h <= 0 || width <= 0 || height <= 0 {
        return [0; 4];
    }
    let ratio = (width as f64 / w as f64).min(height as f64 / h as f64);
    let (a, b) = (
        (w as f64 * ratio).round() as i32,
        (h as f64 * ratio).round() as i32,
    );
    let (x, y) = ((width - a) / 2, (height - b) / 2);
    [x, y, x + a, y + b]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimize_holds_last_frame_without_cancelling_a_switch() {
        let mut g = Gate::default();
        let first = g.choose(7);
        g.ready(first);
        assert!(g.publish(first));
        let next = g.choose(8);
        let mut state = Continuity::Live;
        assert!(state.minimize(g.output));
        assert!(!state.minimize(g.output));
        assert!(state.restored(g.output));
        assert!(!state.restored(g.output));
        assert!(state.paused());
        assert!(!state.presented(false));
        assert!(state.presented(true));
        assert!(!state.paused());
        g.ready(next);
        assert!(g.publish(next));
        assert_eq!(g.output, Output::Live(8));
    }

    #[test]
    fn manual_freeze_and_blackout_never_auto_resume() {
        for output in [Output::Frozen(7), Output::Black, Output::Idle] {
            let mut state = Continuity::Live;
            assert!(!state.minimize(output));
            state.minimize(Output::Live(7));
            assert!(!state.restored(output));
            assert!(!state.presented(true));
        }
    }

    #[test]
    fn switch_only_commits_the_current_prepared_source_after_a_new_frame() {
        let mut gate = Gate::default();
        let a = gate.choose(11);
        gate.ready(a);
        assert!(gate.publish(a));
        gate.freeze();
        let b = gate.choose(22);
        assert!(!gate.can_publish(b));
        gate.ready(b);
        assert!(gate.can_publish(b));
        assert_eq!(gate.output, Output::Frozen(11));
        gate.cancel();
        assert!(!gate.can_publish(b));
        let next = gate.choose(22);
        gate.ready(next);
        assert!(!gate.can_publish(b));
        assert!(gate.can_publish(next));
        gate.black();
        assert!(!gate.can_publish(next));
    }
    #[test]
    fn only_confirmed_frames_can_be_published() {
        let mut gate = Gate::default();
        let a = gate.choose(10);
        assert!(!gate.publish(a));
        gate.ready(a);
        assert!(gate.publish(a));
        let b = gate.choose(20);
        assert_eq!(gate.output, Output::Live(10));
        assert!(!gate.publish(a));
        gate.cancel();
        gate.ready(b);
        assert!(!gate.publish(b));
        assert_eq!(gate.output, Output::Live(10));
    }
    #[test]
    fn black_is_a_barrier_for_pending_frames() {
        let mut gate = Gate::default();
        let a = gate.choose(11);
        gate.ready(a);
        gate.publish(a);
        gate.freeze();
        assert_eq!(gate.output, Output::Frozen(11));
        let b = gate.choose(22);
        gate.ready(b);
        gate.black();
        gate.ready(b);
        assert!(!gate.publish(b));
        assert_eq!(gate.output, Output::Black);
        let c = gate.choose(22);
        gate.ready(c);
        assert!(!gate.publish(b));
        assert!(gate.publish(c));
        gate.reset();
        assert_eq!(gate.output, Output::Idle);
        assert!(!gate.publish(c));
    }
    #[test]
    fn stale_previews_and_reused_handles_never_win() {
        let mut gate = Gate::default();
        let a = gate.choose(1);
        let b = gate.choose(1);
        gate.ready(a);
        assert!(!gate.publish(b));
        gate.ready(b);
        assert!(gate.publish(b));
        gate.freeze();
        let c = gate.choose(2);
        gate.cancel();
        assert!(!gate.publish(c));
        assert_eq!(gate.output, Output::Frozen(1));
    }
    #[test]
    fn physical_mapping_keeps_negative_origins_and_hides_off_source() {
        assert_eq!(
            map_point([-1600, 120, -320, 920], [-1280, 520]),
            Some((0.25, 0.50))
        );
        assert_eq!(map_point([-1600, 120, -320, 920], [-320, 540]), None);
        assert_eq!(map_point([0, 1, 0, 2], [0, 1]), None);
        assert_eq!(fit([1280, 800], [1920, 1080]), [96, 0, 1824, 1080]);
        assert_eq!(fit([1920, 1080], [1920, 1200]), [0, 60, 1920, 1140]);
    }
}
