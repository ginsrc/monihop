//! A direct cast is an explicit one-shot authorization for a selected
//! window. Until its first frame is ready, the existing output stays intact.
use super::session::pointer;
use crate::app::*;
use crate::platform::desktop;
use crate::platform::desktop::Window;
use crate::platform::win::*;
use crate::presentation::policy;
use crate::presentation::policy::Output;
use crate::presentation::smart;
use std::time::{Duration, Instant};

pub(crate) const RETURN_FAILED: u32 = 0x8000 + 74;

/// Restore a window that MoniHop unminimized, including on a failed start
/// or cancelled optional preview. Never apply this to a recycled HWND.
pub(crate) struct Restore {
    source: Window,
    panel: H,
}
impl Restore {
    pub fn disarm(mut self) {
        self.panel = 0;
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        if self.panel != 0
            && desktop::same_instance(&self.source)
            && desktop::minimize_after_cast(&self.source).is_err()
        {
            // SAFETY: asynchronous notification to our panel, no pointers.
            unsafe {
                PostMessageW(self.panel, RETURN_FAILED, 0, 0);
            }
        }
    }
}
#[derive(Default)]
pub(crate) struct Session {
    pub direct: bool,
    pub fitted: Option<std::rc::Rc<smart::Fit>>,
    pub restore: Option<Restore>,
    pub continuity: policy::Continuity,
}

impl Beam {
    pub(crate) fn valid_source(&self) -> bool {
        // Only real-window relocation requires the stricter move eligibility.
        if self.strategy == Strategy::Project {
            desktop::valid(&self.source)
        } else {
            available(&self.source) && unsafe { IsIconic(self.source.hwnd) == 0 }
        }
    }
    pub(crate) fn next_frame(&mut self) -> Result<bool, String> {
        if self.strategy == Strategy::Mirror {
            return self.engine().tick_mirror();
        }
        self.engine().tick()
    }
}
pub(crate) fn available(w: &Window) -> bool {
    desktop::inspect_presentable(w.hwnd).is_some_and(|v| desktop::same_window(w, &v))
}

impl App {
    pub(crate) fn direct_pending(&self) -> bool {
        self.prep.as_ref().is_some_and(|p| p.session.direct)
    }
    pub(crate) fn auto_paused(&self) -> bool {
        matches!(self.gate.output, Output::Live(_))
            && self
                .live
                .as_ref()
                .is_some_and(|v| v.session.continuity.paused())
    }
    pub(crate) fn single_window_mode(&self) -> bool {
        self.mode == 3 && self.strategy == Strategy::Mirror
    }
    pub(crate) fn same_live_source(&self) -> bool {
        self.single_window_mode()
            && matches!(self.gate.output, Output::Live(_))
            && self
                .live
                .as_ref()
                .zip(self.entry())
                .is_some_and(|(live, entry)| {
                    live.strategy == Strategy::Mirror && desktop::same_window(&live.source, entry)
                })
    }
    pub(crate) fn update_picker(&mut self) {
        if self.mode != 3
            || self.is_projecting()
            || self.compact
            || self.prep.is_some()
            || self.pressed.is_some()
            || !viewable(self.hwnd)
        {
            return;
        }
        self.reconcile_picker();
    }

    pub(crate) fn reconcile_picker(&mut self) {
        let mut list = self.candidates();
        // Keep rows stable as the foreground application changes. Track the
        // selection by owner as well as HWND, not its row or executable name.
        list.sort_by_key(|w| {
            self.list
                .iter()
                .position(|old| desktop::same_window(w, old))
                .unwrap_or(usize::MAX)
        });
        let selected = self
            .entry()
            .and_then(|old| list.iter().position(|new| desktop::same_window(new, old)));
        let lost = self.entry().is_some() && selected.is_none();
        self.list = list;
        self.selection = selected.unwrap_or(usize::MAX);
        let page = self.page.min(self.list.len().saturating_sub(1) / 3);
        self.page = if self.picker_open {
            page
        } else {
            selected.map_or(page, |i| i / 3)
        };
        if lost {
            self.tell("刚才选择的窗口已不可用，请重新选择。");
        }
        invalidate(self.hwnd);
    }

    pub(crate) fn resolve_source(&self, w: &Window) -> Result<(Window, Option<Restore>), String> {
        let fresh = desktop::inspect_presentable(w.hwnd)
            .filter(|v| desktop::same_window(v, w))
            .ok_or("窗口已经关闭或变化，请重新选择。")?;
        if !desktop::minimized(&fresh) {
            return Ok((fresh, None));
        }
        let screen = self.screens.get(self.target).ok_or("请先选择会议屏。")?;
        if desktop::monitor(&fresh, &self.screens) == Some(self.target)
            || !physically_separate(fresh.rect, screen.area)
        {
            return Err("此窗口将还原到会议屏，请先将它移回操作屏。".into());
        }
        let restored = desktop::restore_for_cast(&fresh)?;
        let lease = Restore {
            source: fresh,
            panel: self.hwnd,
        };
        if !physically_separate(visible_bounds(restored.hwnd), screen.area) {
            return Err("窗口还原后与会议屏重叠，请移回操作屏。".into());
        }
        Ok((restored, Some(lease)))
    }

    pub(crate) fn advance_live(&mut self, check: bool) -> Result<(), String> {
        let Some(v) = self.live.as_mut() else {
            return Ok(());
        };
        let output = self.gate.output;
        let mirror = v.strategy == Strategy::Mirror;
        let is_live = matches!(output, Output::Live(_));
        if mirror {
            // IsIconic alone is not evidence that this is the same window.
            // Re-check the full identity on transitions and at each health check.
            let iconic = unsafe { IsIconic(v.source.hwnd) != 0 };
            let transition = iconic != (v.session.continuity == policy::Continuity::Minimized);
            if (check || (transition && is_live)) && !available(&v.source) {
                return Err("投屏窗口已关闭或不在当前桌面。".into());
            }
            if !is_live {
                v.next_frame()?;
                return Ok(());
            }
            if iconic {
                let pause = v.session.continuity.minimize(output);
                if pause {
                    v.engine().stop_capture();
                }
                // Drop any laser marker, and redraw only the last committed texture.
                v.next_frame()?;
                if pause {
                    self.down = false;
                    self.timer();
                    self.tell("窗口已最小化，大屏保留最后画面。还原后自动继续。");
                }
                return Ok(());
            }
            if v.session.continuity.restored(output) {
                v.engine().restart_capture()?;
                v.started = Instant::now();
                self.timer();
                self.tell("正在恢复同步，大屏暂时保留最后画面。");
                return Ok(());
            }
            if v.session.continuity.paused() && v.started.elapsed() > Duration::from_secs(5) {
                v.engine().stop_capture();
                self.gate.freeze();
                self.timer();
                self.tell("未收到还原后的画面，已保持上一帧。点「继续投屏」重试。");
                return Ok(());
            }
        } else if check && !v.valid_source() {
            return Err("来源已失效，请恢复后重新预览。".into());
        }
        let ptr = if self.pen && is_live {
            pointer(v.source.hwnd)
        } else {
            None
        };
        v.engine()
            .set_pen([0xff142e, 0xf49b08, 0x276bff][self.ink], self.large);
        v.engine().set_pointer(ptr);
        let down = ptr.is_some()
            && unsafe { GetAsyncKeyState(if GetSystemMetrics(23) != 0 { 2 } else { 1 }) < 0 };
        if down && !self.down {
            v.engine().flash_pointer();
        }
        self.down = down;
        let before = v.renderer.as_ref().unwrap().size();
        let fresh = v.next_frame()?;
        if v.session.continuity.presented(fresh) {
            self.tell("已恢复实时投屏。");
        } else if fresh && mirror && before != v.renderer.as_ref().unwrap().size() {
            invalidate(self.hwnd);
        }
        Ok(())
    }
}
