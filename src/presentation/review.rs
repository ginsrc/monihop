//! Private, enlarged preflight. A crop cannot obtain a publication ticket
//! until the renderer presents the newly bounded texture.
use crate::app::*;
use crate::platform::win::*;
use crate::presentation::layout;
use crate::ui::draw::*;
use std::time::Instant;
pub const FRAME: R = SLOT;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetCapture(h: H) -> H;
    fn GetCapture() -> H;
    fn ReleaseCapture() -> i32;
}
pub struct Outline {
    hwnd: H,
    start: [i32; 2],
    bounds: R,
    lines: [H; 4],
}
impl Outline {
    fn begin(hwnd: H, start: [i32; 2], bounds: R) -> Option<Self> {
        if !contains(bounds, start[0], start[1]) {
            return None;
        }
        unsafe {
            SetCapture(hwnd);
            if GetCapture() != hwnd {
                return None;
            }
        }
        let lines = std::array::from_fn(|_| {
            create("STATIC", "", 0x80000006, 0x080000a0, [0, 0, 0, 0], hwnd)
        });
        let sel = Self {
            hwnd,
            start,
            bounds,
            lines,
        };
        (!sel.lines.contains(&0)).then_some(sel)
    }
    fn update(&self, [x, y]: [i32; 2]) {
        let [a, b, c, d] = self.bounds;
        let [u, v] = self.start;
        let (x, y) = (x.clamp(a, c), y.clamp(b, d));
        let o = pos(self.hwnd);
        let (l, t, r, b) = (
            o.x + x.min(u),
            o.y + y.min(v),
            o.x + x.max(u),
            o.y + y.max(v),
        );
        for (hwnd, rect) in self.lines.iter().zip([
            [l, t, r, t + 2],
            [l, b - 2, r, b],
            [l, t, l + 2, b],
            [r - 2, t, r, b],
        ]) {
            place(*hwnd, rect, 0, true);
        }
    }
}
impl Drop for Outline {
    fn drop(&mut self) {
        unsafe {
            if GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
        for h in self.lines {
            destroy(h)
        }
    }
}
impl App {
    pub(crate) fn reviewing(&self) -> bool {
        self.prep
            .as_ref()
            .is_some_and(|p| p.strategy != Strategy::Mirror)
    }
    pub(crate) fn source_hint(&self) -> &'static str {
        match self.strategy {
            Strategy::Project => "原窗移到大屏，主屏操作",
            Strategy::Mirror => "原窗留在主屏，整窗同步",
            Strategy::Crop => "只展示框选的部分",
        }
    }
    pub(crate) fn reset_region(&mut self) -> Result<(), String> {
        self.change_region(None)
    }
    fn change_region(&mut self, rect: Option<[f32; 4]>) -> Result<(), String> {
        let Some(p) = &mut self.prep else {
            return Ok(());
        };
        if !p.ready || p.strategy != Strategy::Crop || p.crop_ready == rect.is_some() {
            return Ok(());
        }
        p.outline = None;
        p.ready = false;
        p.ticket = self.gate.choose(p.source.hwnd);
        p.started = Instant::now();
        p.crop_ready = rect.is_some();
        let e = p.engine();
        if let Err(err) = e.set_crop(rect) {
            self.cancel();
            return Err(err);
        }
        self.tell("正在生成新的本机预览…");
        Ok(())
    }
    fn drag_region(&mut self, h: H, msg: u32, pt: [i32; 2]) -> Option<isize> {
        let p = self.prep.as_mut()?;
        if p.hwnd != h || !p.ready || p.strategy != Strategy::Crop || p.crop_ready {
            return None;
        }
        match msg {
            0x201 => {
                let [_, _, w, b] = client(h);
                let e = p.engine();
                let bounds = layout::fit((w, b), e.dimensions());
                p.outline = Outline::begin(h, pt, bounds);
                if p.outline.is_none() {
                    self.tell("请从预览画面内开始框选。");
                }
            }
            0x200 => {
                if let Some(s) = &p.outline {
                    s.update(pt);
                }
            }
            0x202 => {
                let outline = p.outline.take()?;
                let area = layout::region(outline.bounds, outline.start, pt);
                drop(outline);
                if let Some(r) = area {
                    if let Err(err) = self.change_region(Some(r)) {
                        self.tell(err);
                    }
                } else {
                    self.tell("选区太小，请重新拖动框选。");
                }
                invalidate(self.hwnd);
            }
            0x215 | 0x1f => p.outline = None,
            _ => return None,
        }
        Some(0)
    }
}
pub(crate) fn video_message(h: H, msg: u32, _wp: usize, lp: isize) -> Option<isize> {
    if matches!(msg, 0x200..=0x202 | 0x215 | 0x1f) {
        return APP.with(|cell| {
            let mut state = cell.try_borrow_mut().ok()?;
            state
                .as_mut()?
                .drag_region(h, msg, [lp as i16 as i32, (lp >> 16) as i16 as i32])
        });
    }
    None
}
