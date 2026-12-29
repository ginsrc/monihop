//! Presentation lifetime, preview validation and audience protection.
use crate::app::*;
use crate::platform::desktop;
use crate::platform::desktop::Screen;
use crate::platform::win::*;
use crate::presentation::audience;
use crate::presentation::direct;
use crate::presentation::engine;
use crate::presentation::policy;
use crate::presentation::policy::Output;
use crate::presentation::resolution;
use crate::ui::draw::*;
use std::time::{Duration, Instant};
impl App {
    pub(crate) fn match_available(&self) -> bool {
        self.smart_size.is_some()
            && self.single_window_mode()
            && !self.active()
            && self.prep.is_none()
            && self.target != self.local()
            && self
                .screens
                .get(self.target)
                .is_some_and(|s| !s.primary && !s.id.is_empty() && !s.id.contains('|'))
            && self.screens.iter().any(|s| s.primary)
    }

    // Display changes can be delivered reentrantly or queued. Ignore only
    // notifications matching our verified mode and the full current layout.
    pub(crate) fn expected_mode_notice(&self) -> bool {
        self.mode_change
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4))
            && self.recheck().is_ok()
            && self.display_lease.as_ref().is_none_or(|l| l.is_current())
    }

    fn match_display(&mut self) -> Result<R, String> {
        let original = self.screens[self.target].clone();
        if let Some(lease) = &self.display_lease {
            if !lease.is_current() {
                return Err("显示设置已更改，请结束后重新投屏。".into());
            }
            return self.target_area();
        }
        let Some(lease) = resolution::Lease::prepare(&self.screens, self.target)? else {
            return self.target_area();
        };
        self.recheck()?;
        self.display_lease = Some(lease);
        let old = self.target_area()?;
        if !self.guard_valid(old) {
            if self.active() {
                return Err("无法核实大屏保护层，已取消。".into());
            }
            self.guard_at(old)?;
        }
        unsafe {
            DwmFlush();
        }
        self.display_lease.as_mut().unwrap().apply()?;
        let screens = desktop::screens();
        let index = screens
            .iter()
            .position(|s| s.id == original.id && !s.primary)
            .ok_or("扩展屏已断开。")?;
        if self.screens.len() != screens.len()
            || !self
                .screens
                .iter()
                .filter(|s| s.id != original.id)
                .all(|s| {
                    screens
                        .iter()
                        .any(|n| n.id == s.id && n.area == s.area && n.primary == s.primary)
                })
        {
            return Err("其他显示器的位置发生变化，已取消匹配。".into());
        }
        self.screens = screens;
        self.target = index;
        self.mode_change = Some(Instant::now());
        let area = self.target_area()?;
        self.guard_at(area)?;
        unsafe {
            DwmFlush();
        }
        self.recheck()?;
        if !self.guard_valid(area)
            || !self.prep.as_ref().is_some_and(|p| {
                p.valid_source() && physically_separate(visible_bounds(p.source.hwnd), area)
            })
        {
            return Err("切换后窗口位置变化，未展示。".into());
        }
        Ok(area)
    }

    fn restore_display_mode(&mut self) -> Result<Option<resolution::Outcome>, String> {
        let Some(lease) = &mut self.display_lease else {
            return Ok(None);
        };
        let outcome = lease
            .restore()
            .map_err(|e| format!("分辨率未恢复，请重试结束。{e}"))?;
        self.display_lease = None;
        let id = self.screens.get(self.target).map(|s| s.id.clone());
        self.screens = desktop::screens();
        self.target = self
            .screens
            .iter()
            .position(|s| Some(&s.id) == id.as_ref())
            .or_else(|| self.screens.iter().position(|s| !s.primary))
            .unwrap_or(0);
        self.mode_change = Some(Instant::now());
        Ok(Some(outcome))
    }

    pub(crate) fn mirror(&mut self) {
        self.remove_small();
        if self.picker_open || self.prep.is_some() {
            return;
        }
        let output = self
            .audience
            .as_ref()
            .map(|a| a.hwnd)
            .filter(|&h| viewable(h));
        if let Some(handle) = output.or_else(|| self.live.as_ref().map(|v| v.hwnd)) {
            let [w, h] = [client(handle)[2], client(handle)[3]];
            let [l, t, r, b] = px(
                client(self.hwnd)[2] as f32 / if self.compact { 520. } else { WIDTH as f32 },
                if self.compact {
                    [12, 11, 104, 63]
                } else if self.is_projecting() {
                    LIVE_FRAME
                } else {
                    SLOT
                },
            );
            let [x, y, z, u] = policy::fit([w, h], [r - l, b - t]);
            self.small = thumbnail(self.hwnd, handle, [l + x, t + y, l + z, t + u]);
        }
    }
    pub(crate) fn first_project_review(&self) -> bool {
        self.prep
            .as_ref()
            .and_then(|p| p.project.as_ref())
            .is_some_and(|s| s.first_preview)
    }
    pub(crate) fn cancel(&mut self) {
        if self.prep.as_ref().is_some_and(|v| v.project.is_some()) {
            if let Some(a) = &mut self.audience {
                a.suspend();
            }
            if let Err(e) = self.unstage() {
                self.tell(e);
            }
        }
        self.gate.cancel();
        self.prep = None;
        self.mirror();
        self.timer();
    }
    pub(crate) fn timer(&self) {
        unsafe {
            if self.prep.is_some() || self.live.is_some() {
                SetTimer(
                    self.hwnd,
                    1,
                    if self.is_projecting() || self.binding() {
                        16
                    } else if ((matches!(self.gate.output, Output::Frozen(_))
                        || self.live.as_ref().is_some_and(|v| {
                            v.session.continuity == policy::Continuity::Minimized
                        }))
                        && self.prep.is_none())
                        || self
                            .prep
                            .as_ref()
                            .is_some_and(|p| p.ready && p.project.is_some())
                    {
                        // DWM drives the private preview. Only poll its geometry
                        // until confirmation begins a first-frame handoff.
                        150
                    } else {
                        30
                    },
                    0,
                );
            } else if self.active() {
                SetTimer(self.hwnd, 1, 450, 0);
            } else {
                KillTimer(self.hwnd, 1);
            }
        }
    }
    pub(crate) fn target_area(&self) -> Result<R, String> {
        let Some(dst) = self.screens.get(self.target) else {
            return Err("请先连接独立扩展屏。".into());
        };
        if self.screens.len() < 2
            || !physically_separate(visible_bounds(self.hwnd), dst.area)
            || self.screens.iter().enumerate().any(|(i, s)| {
                i != self.target && (!physically_separate(s.area, dst.area) || s.id == dst.id)
            })
        {
            return Err("请选择操作面板以外的独立扩展屏。".into());
        }
        Ok(dst.area)
    }
    pub(crate) fn checked_screens(&self) -> Result<Vec<Screen>, String> {
        let live = desktop::screens();
        if different(&self.screens, &live) {
            return Err("屏幕已变化，请刷新并重新选屏。".into());
        }
        Ok(live)
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.checked_screens().map(drop)
    }
    pub(crate) fn prepare_source(&mut self, direct: bool) -> Result<(), String> {
        if self.smart_returns.pending() {
            return Err("请先重试取回原窗口。".into());
        }
        if self.loan.is_some() {
            return Err("请先送回借窗，或确认留在这里。".into());
        }
        self.recheck()?;
        let src = self.entry().cloned().ok_or("请先选择一个可演示的窗口。")?;
        if direct && !self.single_window_mode() {
            return Err("请先选择「同步整窗」。".into());
        }
        if !direct
            && self.live.as_ref().is_some_and(|v| {
                v.strategy == Strategy::Mirror && desktop::same_window(&v.source, &src)
            })
            && (self.auto_paused() || desktop::minimized(&src))
        {
            return Err("此窗口正暂停同步，请先冻结大屏，再预览同一窗口。".into());
        }
        if self.strategy == Strategy::Project {
            if self.project_return.is_some() {
                return Err("请先重试取回上一个窗口。".into());
            }
            let result = self.start_preview(src);
            if result.is_err() {
                self.cancel();
            }
            return result;
        }
        let dest = self.target_area()?;
        let target = self.screens[self.target].area;
        let (src, restore) = self.resolve_source(&src)?;
        if !physically_separate(visible_bounds(src.hwnd), target) {
            if self.single_window_mode() && self.match_primary {
                return Err("智能匹配需要原窗口位于主屏，请先移回。".into());
            }
            if !confirm(
                self.hwnd,
                "所选窗口位于会议屏。\n要先在会议屏铺上保护底色，再把原窗口取回操作屏吗？\n原窗口将保留在操作屏。",
            ) {
                return Ok(());
            }
            self.recheck()?;
            if !self.guard_valid(dest) {
                if self.active() {
                    self.protect();
                    return Err("已中断演示，请核对保护底窗后重试。".into());
                }
                self.guard_at(dest)?;
                self.gate.black();
                self.timer();
                unsafe {
                    DwmFlush();
                }
            }
            let to = &self.screens[self.local()];
            desktop::send(&src, to, 0)?;
            if !physically_separate(visible_bounds(src.hwnd), target) || !desktop::valid(&src) {
                return Err("取回后窗口仍跨屏，请手动移回后重试。".into());
            }
            self.refresh_list(src.hwnd);
        }
        self.cancel();
        // The direct path renders at the final pixel dimensions off-screen.
        // Only an approved, successfully presented frame can make this HWND visible.
        let hwnd = if direct {
            surface(dest, 0)?
        } else {
            surface(self.slot(), self.hwnd)?
        };
        let engine = match engine::Engine::new(src.hwnd, hwnd) {
            Ok(v) => Box::new(v),
            Err(e) => {
                destroy(hwnd);
                return Err(e);
            }
        };
        self.remove_small();
        let ticket = self.gate.choose(src.hwnd);
        self.prep = Some(Beam {
            session: direct::Session {
                direct,
                restore,
                ..Default::default()
            },
            renderer: Some(engine),
            project: None,
            strategy: self.strategy,
            crop_ready: false,
            outline: None,
            source: src,
            hwnd,
            ticket,
            started: Instant::now(),
            ready: false,
        });
        if direct {
            self.timer();
            self.tell("正在连接所选窗口，按 Esc 可取消。");
            return Ok(());
        }
        self.panel_position();
        if self.prep.is_none() {
            return Err("预览位置不安全，已撤销。".into());
        }
        self.timer();
        self.tell("正在读取所选窗口，仅供本机预览。");
        Ok(())
    }
    pub(crate) fn guard_valid(&self, area: R) -> bool {
        if !viewable(self.guard) || !audience::topmost(self.guard) || winrect(self.guard) != area {
            return false;
        }
        let mut cloaked = 0u32;
        // DWMWA_CLOAKED also covers switching desktops.
        let hr = unsafe {
            DwmGetWindowAttribute(self.guard, 14, std::ptr::from_mut(&mut cloaked).cast(), 4)
        };
        hr >= 0 && cloaked == 0
    }
    pub(crate) fn guard_at(&mut self, where_: R) -> Result<(), String> {
        if self.guard == 0 {
            self.guard = surface(where_, 0)?
        }
        if !place(self.guard, where_, -1, true) || !self.guard_valid(where_) {
            self.gate.black();
            self.timer();
            return Err("无法确认黑色底窗已覆盖目标屏，请核对投影。".into());
        }
        Ok(())
    }
    pub(crate) fn publish(&mut self) -> Result<(), String> {
        let matching = self.match_primary && self.single_window_mode();
        if matching
            && self
                .prep
                .as_ref()
                .is_some_and(|p| p.session.fitted.is_none())
        {
            let result = self.stage_smart_window();
            if result.is_err() {
                self.cancel();
            }
            return result;
        }
        let first_match = matching && self.display_lease.is_none() && self.live.is_none();
        let had_guard = self.active();
        let result = self.publish_prepared(matching);
        if first_match && result.is_err() {
            // No published content yet. Roll back the temporary display mode
            // even if device creation, resizing or the first Present failed.
            self.cancel();
            if !had_guard && self.active() {
                self.end_display()?;
            } else if self.restore_display_mode()?.is_some() && had_guard {
                // A previous explicit blackout (or taking a source back
                // from the audience display) must still cover the old size.
                let area = self.target_area()?;
                self.guard_at(area)?;
            }
        }
        result
    }
    fn publish_prepared(&mut self, matching: bool) -> Result<(), String> {
        self.recheck()?;
        let mut area = self.target_area()?;
        if self.prep.as_ref().is_some_and(|v| v.project.is_some()) {
            if self.binding() {
                return Ok(());
            }
            let result = self.start_project(area);
            if result.is_err() {
                // An initial size or capture refusal must not strand a
                // newly created guard. Preserve an intentional blackout,
                // pending recovery or a previous approved frame on switch.
                if self.first_project_review() && self.guard_valid(area) {
                    self.end_display()?;
                } else {
                    self.cancel();
                }
            }
            return result;
        }
        let p = self.prep.as_ref().ok_or("请重新预览。")?;
        if !p.ready
            || !self.gate.can_publish(p.ticket)
            || (p.strategy == Strategy::Crop && !p.crop_ready)
            || !p.valid_source()
            || !physically_separate(
                visible_bounds(p.source.hwnd),
                self.screens[self.target].area,
            )
        {
            return Err("所选窗口已变化，请重新选择。".into());
        }
        if matching {
            let (w, h) = self.smart_size.ok_or("当前没有可用的匹配尺寸。")?;
            if !self.smart_aligned([0, 0, w, h]) {
                return Err("原窗口尺寸已变化，已取消智能匹配。".into());
            }
            area = self.match_display()?;
            if !self.smart_aligned(area) {
                return Err("窗口和大屏尺寸不符，已取消智能匹配。".into());
            }
        }
        if !self.guard_valid(area) {
            if self.active() {
                self.protect();
                return Err("底窗状态变化，请核对大屏并重新投屏。".into());
            }
            self.guard_at(area)?;
            unsafe {
                DwmFlush();
            }
        }
        let mut p = self.prep.take().unwrap();
        hide(p.hwnd);
        unsafe {
            SetWindowLongPtrW(p.hwnd, -8, 0);
        }
        let ready = place(p.hwnd, area, 0, false) && winrect(p.hwnd) == area;
        if matching {
            p.engine().set_pixel_match(true);
        }
        if !ready
            || ((matching || !p.session.direct) && p.engine().repaint().is_err())
            || !self.gate.publish(p.ticket)
            || !place(p.hwnd, area, -1, true)
            || winrect(p.hwnd) != area
        {
            self.protect();
            return Err("未能在目标屏绘制，已停止发送。请核对大屏。".into());
        }
        let strategy = p.strategy;
        if let Some(old) = self.live.as_mut()
            && desktop::same_window(&old.source, &p.source)
        {
            if p.session.restore.is_none() {
                p.session.restore = old.session.restore.take();
            } else if let Some(redundant) = old.session.restore.take() {
                redundant.disarm();
            }
        }
        self.live = Some(p);
        self.mirror();
        self.timer();
        self.tell(match strategy {
            Strategy::Crop => "仅展示框选区域。滚动时区域内的内容也会改变。",
            Strategy::Project => "原窗口已移至大屏。",
            Strategy::Mirror if matching => "已智能匹配所选窗口和大屏，结束投屏将自动恢复。",
            Strategy::Mirror => "正在展示指定窗口。同一窗口内的标签和工作表也会同步。",
        });
        Ok(())
    }
    pub(crate) fn protect(&mut self) -> bool {
        self.gate.black();
        if let Some(l) = &self.live {
            hide(l.hwnd)
        }
        let covered = self
            .screens
            .get(self.target)
            .map(|s| s.area)
            .is_some_and(|area| self.guard_at(area).is_ok());
        self.remove_small();
        if let Some(a) = &mut self.audience {
            a.black();
        }
        let retired = self.unstage();
        self.prep = None;
        self.live = None;
        if let Err(e) = retired {
            self.tell(e);
            self.timer();
            return false;
        }
        self.timer();
        if !covered {
            self.tell("无法确认大屏覆盖状态，请先断开投影。");
        }
        covered
    }
    // Retire the content under the existing opaque guard. Never expose the
    // real window while it is moving back to the operator display.
    fn retire_display(&mut self) -> Result<(), String> {
        self.gate.black();
        self.remove_small();
        if let Some(l) = &self.live {
            hide(l.hwnd);
        }
        if let Some(output) = &mut self.audience {
            output.black();
        }
        let result = self.unstage();
        self.live = None;
        self.prep = None;
        if self.compact {
            if self.quick.auto_mini && result.is_ok() && !self.smart_returns.pending() {
                hide(self.hwnd);
            }
            self.quick.auto_mini = false;
            self.mini(false);
        }
        self.timer();
        result
    }
    fn release_display(&mut self) {
        self.gate.reset();
        self.audience = None;
        let guard = std::mem::take(&mut self.guard);
        self.timer();
        destroy(guard);
        invalidate(self.hwnd);
    }
    // A disconnected target cannot be kept covered. Preserve the window return record on error.
    pub(crate) fn abort_display(&mut self) {
        if let Err(e) = self.retire_display() {
            self.tell(e);
        }
        if let Err(e) = self.restore_display_mode() {
            // Closing the pipe asks the independent helper to retry.
            self.display_lease = None;
            self.tell(e);
        }
        self.release_display();
    }
    pub(crate) fn end_display(&mut self) -> Result<(), String> {
        let previous = self.entry().map_or(0, |w| w.hwnd);
        if let Some(undo) = self.project_return.as_ref() {
            if desktop::is_original_owner(undo) {
                desktop::unproject(undo)?;
            }
            self.project_return = None;
        }
        self.retire_display()?;
        let restored = self.restore_display_mode()?;
        self.release_display();
        self.refresh_list(previous);
        if self.smart_returns.pending() {
            return Err("投屏已结束，原窗口位置尚未恢复，请重试取回。".into());
        }
        self.tell(if restored == Some(resolution::Outcome::Restored) {
            "已结束投屏，原窗口和大屏已恢复。"
        } else if restored == Some(resolution::Outcome::External) {
            "已结束，屏幕或设置已改变，保留当前显示设置。"
        } else if self.screens.len() == 1 {
            "试用已结束，原窗口已取回。"
        } else {
            "投屏已结束，扩展屏已恢复桌面。"
        });
        Ok(())
    }
    pub(crate) fn freeze(&mut self) -> Result<(), String> {
        if self.is_projecting() {
            return self.freeze_project();
        }
        self.cancel();
        let paused = self.auto_paused();
        if let Some(v) = self.live.as_mut() {
            if !matches!(self.gate.output, Output::Live(_)) {
                return Err("请选择需要恢复的内容并预览。".into());
            }
            v.engine().set_pointer(None);
            v.engine().stop_capture();
            if !paused && v.engine().repaint().is_err() {
                self.protect();
                return Err("冻结失败，请检查大屏。".into());
            }
            self.gate.freeze();
            self.timer();
            self.tell(if self.single_window_mode() {
                "已手动冻结。点「继续投屏」才会重新同步。"
            } else {
                "画面已冻结。主屏可继续操作，恢复前重新预览。"
            });
        }
        Ok(())
    }
    pub(crate) fn tick(&mut self) {
        let check = self.last_check.elapsed() > Duration::from_millis(400);
        if check {
            self.last_check = Instant::now();
            if self.active()
                && !self.target_area().is_ok_and(|area| {
                    self.guard_valid(area)
                        && self
                            .audience
                            .as_ref()
                            .is_none_or(|a| self.gate.output == Output::Black || a.visible_at(area))
                })
            {
                if self.protect() {
                    self.tell("检测到底窗异常，已重新遮屏。请核对输出。");
                }
                return;
            }
        }
        if let Some(stage) = self.live.as_mut().and_then(|v| v.project.as_mut()) {
            if let Err(e) = stage.tick(check).and_then(|()| {
                self.audience
                    .as_mut()
                    .ok_or("找不到投屏输出。")?
                    .tick()
                    .map(|_| ())
            }) {
                self.protect();
                self.tell(e);
            }
            return;
        }
        if self.prep.as_ref().is_some_and(|v| v.project.is_some()) {
            if let Err(e) = self.prepare_frame() {
                self.cancel();
                self.tell(e);
                self.preview_failed = true;
            }
            return;
        }
        if let Err(msg) = self.advance_live(check) {
            if self.protect() {
                self.tell(format!("已遮屏 · {msg}"));
            }
            return;
        }
        if let Some(p) = self.prep.as_mut() {
            if (check && !p.valid_source())
                || (!p.ready && p.started.elapsed() > Duration::from_secs(5))
            {
                let direct = p.session.direct;
                let matching = p.session.fitted.is_some();
                self.cancel();
                self.tell(if matching {
                    "未收到匹配尺寸的画面，已取消智能匹配。"
                } else if direct {
                    "未收到有效画面，请检查窗口或内容保护设置。"
                } else {
                    "预览已失效或超时，请检查来源再试。"
                });
                return;
            }
            match p.next_frame() {
                Ok(true) if !p.ready => {
                    if p.session.fitted.is_some() && Some(p.engine().size()) != self.smart_size {
                        return;
                    }
                    p.ready = true;
                    if p.session.direct {
                        self.gate.ready(p.ticket);
                        if let Err(e) = self.publish() {
                            self.cancel();
                            self.tell(e);
                        }
                        return;
                    }
                    let instruction = match p.strategy {
                        Strategy::Crop if !p.crop_ready => {
                            "按住鼠标左键，在画面内拖出要展示的区域。"
                        }
                        Strategy::Crop => "预览已裁剪。只有框选范围会出现在大屏。",
                        _ => "请先核对左侧预览。确认后才会更新会议大屏。",
                    };
                    if p.strategy != Strategy::Crop || p.crop_ready {
                        self.gate.ready(p.ticket);
                    }
                    self.tell(instruction);
                }
                Ok(_) => (),
                Err(e) => {
                    self.cancel();
                    self.tell(e);
                }
            }
        }
    }
}
pub(super) fn pointer(source: H) -> Option<(f32, f32)> {
    let p = cursor();
    unsafe {
        if GetAncestor(WindowFromPoint(p), 2) != source || GetForegroundWindow() != source {
            return None;
        }
        let mut r = [0i32; 4];
        if DwmGetWindowAttribute(source, 9, r.as_mut_ptr().cast(), 16) < 0 {
            return None;
        }
        policy::map_point(r, [p.x, p.y])
    }
}
