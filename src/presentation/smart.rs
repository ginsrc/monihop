//! Temporary local layout for smart whole-window sharing.
//! The primary mode never changes. A private preview doesn't own a layout.
use crate::app::*;
use crate::platform::desktop;
use crate::platform::desktop::Undo;
use crate::platform::win::*;
use crate::presentation::resolution;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use std::{
    io::{BufRead, Read, Write},
    process::Child,
    rc::Rc,
    thread,
};

pub(crate) const WATCH: &str = "--watch-smart-window";

fn dimensions([x, y, r, b]: R) -> (i32, i32) {
    (r - x, b - y)
}

fn aligned(size: (i32, i32), frame: (i32, i32), visible: R, area: R) -> bool {
    size == frame && dimensions(visible) == size && dimensions(area) == size
}

// A same-window refresh shares its original placement with the live beam.
// Restore only after the last beam has detached its capture and output.
pub(crate) struct Fit {
    record: Option<Record>,
    pending: Returns,
    panel: H,
    size: (i32, i32),
}

struct Record {
    undo: Undo,
    helper: Child,
}

impl Record {
    fn restore(&mut self) -> Result<(), String> {
        if desktop::is_original_owner(&self.undo) {
            desktop::unproject(&self.undo)?;
        }
        if let Some(mut pipe) = self.helper.stdin.take() {
            let _ = pipe.write_all(b"!");
        }
        Ok(())
    }
}

// A failed return must outlive its beam. Keep the existing recovery helper
// armed until a retry succeeds or MoniHop exits and its pipe is closed.
#[derive(Clone, Default)]
pub(crate) struct Returns(Rc<RefCell<Vec<Record>>>);

impl Returns {
    pub(crate) fn pending(&self) -> bool {
        !self.0.borrow().is_empty()
    }

    pub(crate) fn retry(&self) -> Result<(), String> {
        let mut records = self.0.borrow_mut();
        let mut problem = None;
        records.retain_mut(|record| match record.restore() {
            Ok(()) => false,
            Err(reason) => {
                problem = Some(reason);
                true
            }
        });
        problem.map_or(Ok(()), Err)
    }
}

impl Drop for Fit {
    fn drop(&mut self) {
        if let Some(mut record) = self.record.take()
            && record.restore().is_err()
        {
            self.pending.0.borrow_mut().push(record);
            invalidate(self.panel);
        }
    }
}

// Build the rollback record independently in both processes. No window
// title, content, saved geometry or other private state goes to disk.
pub(crate) fn watch() {
    unsafe {
        SetProcessDpiAwarenessContext(-4);
    }
    let mut input = std::io::stdin().lock();
    let mut line = String::new();
    if (&mut input).take(8192).read_line(&mut line).is_err() || !line.ends_with('\n') {
        return;
    }
    let Some((parameters, signature)) = line.trim_end().split_once('\t') else {
        return;
    };
    let mut values = parameters.split_whitespace();
    let Some(hwnd) = values.next().and_then(|s| s.parse::<H>().ok()) else {
        return;
    };
    let Some(w) = values.next().and_then(|s| s.parse::<i32>().ok()) else {
        return;
    };
    let Some(h) = values.next().and_then(|s| s.parse::<i32>().ok()) else {
        return;
    };
    let minimized = values.next() == Some("1");
    let screens = desktop::screens();
    let Some(primary) = screens.iter().find(|s| s.primary) else {
        return;
    };
    let Some(target) = desktop::sync_area(primary, (w, h)) else {
        return;
    };
    let Some(win) = desktop::inspect(hwnd) else {
        return;
    };
    let Ok(undo) = desktop::sync_snapshot(&win, primary, (w, h)) else {
        return;
    };
    if signature != format!("{undo:?}") {
        return;
    }
    let mut output = std::io::stdout().lock();
    if output.write_all(b"+").and_then(|_| output.flush()).is_err() {
        return;
    }
    let mut done = [0];
    if input.read_exact(&mut done).is_ok() && done == *b"!" {
        return;
    }
    // A crash never authorizes us to move a replacement HWND or interfere
    // with another layout the user has applied in the meantime.
    for _ in 0..3 {
        thread::sleep(Duration::from_millis(250));
        if !desktop::is_original_owner(&undo) {
            return;
        }
        if visible_bounds(hwnd) != target && !desktop::minimized(&win) {
            continue;
        }
        if desktop::unproject(&undo).is_ok() {
            if minimized && desktop::same_instance(&win) {
                let _ = desktop::minimize_after_cast(&win);
            }
            return;
        }
    }
}

impl App {
    pub(crate) fn update_smart_size(&mut self) {
        if self.active() {
            return;
        }
        self.smart_size = resolution::smart_size(&self.screens, self.target).ok();
        if self.smart_size.is_none() {
            self.match_primary = false;
        }
    }

    fn fit_smart_window(&self, p: &Beam, size: (i32, i32)) -> Result<Rc<Fit>, String> {
        let main = self
            .screens
            .iter()
            .find(|s| s.primary)
            .ok_or("未能确认主屏。")?;
        let target = desktop::sync_area(main, size).ok_or("当前主屏无法放下匹配窗口。")?;
        let source = &p.source;
        if let Some(active) = self
            .live
            .as_ref()
            .filter(|v| desktop::same_window(&v.source, source))
            .and_then(|v| v.session.fitted.as_ref())
        {
            if active.size != size {
                return Err("目标尺寸已变化，请先结束投屏。".into());
            }
            if visible_bounds(source.hwnd) != target {
                desktop::fit_for_sync(source, main, size)?;
            }
            return Ok(Rc::clone(active));
        }
        let snapshot = desktop::sync_snapshot(source, main, size)?;
        let request = format!(
            "{} {} {} {}\t{snapshot:?}",
            source.hwnd,
            size.0,
            size.1,
            u8::from(p.session.restore.is_some())
        );
        let mut helper = resolution::arm_helper(WATCH, &request)
            .map_err(|_| "无法建立原窗口恢复保护，已取消智能匹配。")?;
        if !matches!(helper.try_wait(), Ok(None)) || desktop::changed(&snapshot) {
            return Err("窗口状态已变化，请稍后重试。".into());
        }
        let undo = desktop::fit_for_sync(source, main, size)?;
        Ok(Rc::new(Fit {
            record: Some(Record { undo, helper }),
            pending: self.smart_returns.clone(),
            panel: self.hwnd,
            size,
        }))
    }

    /// Both direct Cast and private preview confirmation arrive here with
    /// an authorized first frame. After a resize only a *new* frame can
    /// authorize the display change. Never upscale a pre-resize texture.
    pub(crate) fn stage_smart_window(&mut self) -> Result<(), String> {
        self.recheck()?;
        let dest = self.target_area()?;
        let p = self.prep.as_ref().ok_or("未选择窗口。")?;
        if !p.ready
            || !self.gate.can_publish(p.ticket)
            || p.strategy != Strategy::Mirror
            || !p.valid_source()
            || !physically_separate(visible_bounds(p.source.hwnd), dest)
        {
            return Err("窗口状态或位置已变化，请重新选择。".into());
        }
        let size = resolution::smart_size(&self.screens, self.target)?;
        if Some(size) != self.smart_size {
            return Err("适配尺寸已变化，请刷新后重试。".into());
        }
        let fit = self.fit_smart_window(p, size)?;
        let p = self.prep.as_mut().unwrap();
        p.session.fitted = Some(fit);
        p.session.direct = true;
        hide(p.hwnd);
        p.ready = false;
        p.ticket = self.gate.choose(p.source.hwnd);
        p.engine().restart_capture()?;
        p.started = Instant::now();
        self.timer();
        self.tell(format!(
            "已调整原窗口，正在核对 {} × {} 画面。",
            size.0, size.1
        ));
        Ok(())
    }

    pub(crate) fn smart_aligned(&self, area: R) -> bool {
        self.prep.as_ref().is_some_and(|p| {
            let Some(fit) = &p.session.fitted else {
                return false;
            };
            let Some(engine) = &p.renderer else {
                return false;
            };
            let visible = visible_bounds(p.source.hwnd);
            let Some(main) = self.screens.iter().find(|s| s.primary) else {
                return false;
            };
            p.valid_source()
                && desktop::sync_area(main, fit.size) == Some(visible)
                && aligned(fit.size, engine.size(), visible, area)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const AREA: [i32; 4] = [-1920, -182, 0, 898];

    #[test]
    fn never_publish_an_old_frame_during_smart_matching() {
        let size = (1920, 1080);
        assert!(!aligned(size, (1920, 1140), [0, 30, 1920, 1110], AREA));
        assert!(!aligned(size, (1920, 1080), [0, 0, 1920, 1140], AREA));
        assert!(!aligned(
            size,
            (1920, 1080),
            [0, 30, 1920, 1110],
            [-1920, -182, 0, 1018]
        ));
        assert!(aligned(size, (1920, 1080), [0, 30, 1920, 1110], AREA));
    }
}
