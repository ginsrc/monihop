//! One presentation owns the output window and the D3D device across
//! switches. A candidate may replace the displayed texture only after review.
use crate::platform::win::*;
use crate::presentation::engine;
use std::time::{Duration, Instant};

const EXSTYLE: i32 = -20;
const LAYERED: i32 = 0x80000;
const TRANSPARENT: i32 = 0x20;
const TOPMOST: i32 = 8;
#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongW(h: H, idx: i32) -> i32;
    fn SetLayeredWindowAttributes(h: H, key: u32, alpha: u8, flags: u32) -> i32;
}

fn style(h: H) -> i32 {
    unsafe { GetWindowLongW(h, EXSTYLE) }
}
pub(crate) fn topmost(h: H) -> bool {
    style(h) & TOPMOST != 0
}

// Alpha is always opaque. Only mouse hit testing is temporarily forwarded
// during the existing, explicit native input hand-off.
pub(crate) fn make_opaque(h: H) -> Result<(), String> {
    let old = style(h);
    if old & LAYERED == 0 {
        unsafe {
            SetWindowLongPtrW(h, EXSTYLE, (old | LAYERED) as isize);
        }
    }
    if style(h) & LAYERED == 0 || unsafe { SetLayeredWindowAttributes(h, 0, 255, 2) } == 0 {
        return Err("无法建立不透明的投屏保护层。".into());
    }
    Ok(())
}
fn pass(h: H, enabled: bool) -> bool {
    let old = style(h);
    if old & LAYERED == 0 {
        return false;
    }
    let new = if enabled {
        old | TRANSPARENT
    } else {
        old & !TRANSPARENT
    };
    if new == old {
        return true;
    }
    unsafe {
        SetWindowLongPtrW(h, EXSTYLE, new as isize);
        // SWP_FRAMECHANGED | NOACTIVATE | NOZORDER | NOMOVE | NOSIZE
        SetWindowPos(h, 0, 0, 0, 0, 0, 0x37) != 0 && style(h) == new
    }
}
pub(crate) fn handoff(output: H, guard: H, enabled: bool) -> bool {
    let ok = pass(guard, enabled) & pass(output, enabled);
    if !ok && enabled {
        pass(output, false);
        pass(guard, false);
    }
    unsafe {
        DwmFlush();
    }
    ok
}

pub(crate) struct Audience {
    pub(crate) hwnd: H,
    gpu: Option<engine::Engine>,
    waiting: Option<Instant>,
}
impl Audience {
    pub(crate) fn new(area: R) -> Result<Self, String> {
        let this = Self {
            hwnd: surface(area, 0)?,
            gpu: None,
            waiting: None,
        };
        make_opaque(this.hwnd)?;
        if !place(this.hwnd, area, -1, false) || winrect(this.hwnd) != area {
            return Err("无法定位会议屏输出。".into());
        }
        Ok(this)
    }
    pub(crate) fn visible_at(&self, area: R) -> bool {
        topmost(self.hwnd) && winrect(self.hwnd) == area && viewable(self.hwnd)
    }
    /// Last frame actually committed to the audience swap chain. A window
    /// rectangle or a candidate's requested size is not a measured frame.
    pub(crate) fn frame_size(&self) -> Option<(i32, i32)> {
        let size = self.gpu.as_ref()?.size();
        (size.0 > 0 && size.1 > 0).then_some(size)
    }
    pub(crate) fn pending(&self) -> bool {
        self.waiting.is_some()
    }
    pub(crate) fn bind(&mut self, source: H) -> Result<(), String> {
        if let Some(gpu) = &mut self.gpu {
            gpu.switch_source(source)?;
        } else {
            self.gpu = Some(engine::Engine::new(source, self.hwnd)?);
        }
        // DWM's visible bounds and the WGC item size can disagree on
        // custom frames. Reject the candidate before the first GPU tick,
        // while the last approved frame is still intact.
        let [_, _, width, height] = client(self.hwnd);
        let size = self.gpu.as_ref().ok_or("投屏未就绪。")?.dimensions();
        if size != (width, height) {
            self.suspend();
            return Err(format!(
                "画面尺寸 {} × {} 与大屏不符，可用「同步整窗」。",
                size.0, size.1
            ));
        }
        self.waiting = Some(Instant::now());
        Ok(())
    }
    pub(crate) fn tick(&mut self) -> Result<bool, String> {
        if self
            .waiting
            .is_some_and(|start| start.elapsed() > Duration::from_secs(4))
        {
            return Err("未收到新窗口画面，已取消更换。请检查窗口后重试。".into());
        }
        let fresh = self.gpu.as_mut().ok_or("投屏未就绪。")?.tick()?;
        if fresh {
            self.waiting = None;
        }
        Ok(fresh)
    }
    pub(crate) fn reveal(&self, area: R) -> bool {
        if !viewable(self.hwnd) && !place(self.hwnd, area, -1, true) {
            return false;
        }
        self.visible_at(area)
    }
    pub(crate) fn suspend(&mut self) {
        self.waiting = None;
        if let Some(gpu) = &mut self.gpu {
            gpu.suspend();
        }
    }
    pub(crate) fn black(&mut self) {
        hide(self.hwnd);
        self.waiting = None;
        if self.gpu.as_mut().is_some_and(|gpu| gpu.black().is_err()) {
            self.gpu = None;
        }
    }
}
impl Drop for Audience {
    fn drop(&mut self) {
        hide(self.hwnd);
        drop(self.gpu.take());
        destroy(self.hwnd);
    }
}
