//! Translate a panel action or hotkey into an application operation.
use super::*;
impl App {
    // Every WM_HOTKEY is validated against a live registration before it gets
    // here. No global keyboard hooks and no simulated clicks.
    pub(crate) fn run_hotkey(&mut self, key: hotkeys::Hotkey) {
        use shortcut_policy::Route;
        // The five physical button states also cover a swapped primary button.
        let held = [1, 2, 4, 5, 6]
            .into_iter()
            .any(|vk| unsafe { GetAsyncKeyState(vk) } < 0);
        let protected = self.active()
            || self.prep.is_some()
            || self.project_return.is_some()
            || self.smart_returns.pending();
        match shortcut_policy::route(self.recording().is_some(), protected, held) {
            Route::Edit => self.shortcut_duplicate(key),
            Route::Ignore => (),
            Route::Run if key == hotkeys::Hotkey::Borrow => self.borrow_key(cursor()),
            Route::Run => {
                if self.borrow_overlay_open() && !self.shortcut_open() {
                    return;
                }
                let here =
                    quick_anchor::at(&self.screens, cursor()).unwrap_or_else(|| self.local());
                match jump::execute(&self.screens, key, self.borrow.keys.relative()) {
                    Ok(n) => self.show_ring(n),
                    Err(e) => {
                        self.tell(e.clone());
                        if !self.screens.is_empty() {
                            self.toast_show(here, &e, None)
                        }
                    }
                }
            }
        }
    }
    pub(crate) fn shortcut_caption(&self, key: hotkeys::Hotkey) -> String {
        let keys = &self.borrow.keys;
        if keys.configured(key) && !keys.registered(key) {
            "按键不可用".into()
        } else {
            keys.label(key)
        }
    }
    pub(crate) fn act(&mut self, id: Action) -> Result<(), String> {
        use Action::*;
        if let Quick(cmd) = id {
            return self.quick_command(cmd);
        }
        if id == QuickMenu {
            self.quick_toggle(cursor(), self.hwnd, false)?;
            if self.quick.open() && self.active() && self.prep.is_none() {
                self.quick_exec(quick_view::Cmd::Windows)
            }
            return Ok(());
        }
        if id == Simple {
            if self.prep.is_some() {
                return Err("请先完成或取消当前预览。".into());
            }
            return self.show_simple();
        }
        if self.is_projecting()
            && !matches!(
                id,
                ShowController | Switch | Black | End | Freeze | Pin | Hide | Expand
            )
        {
            return Err("点「换窗口」选择下一份内容。".into());
        }
        match id {
            Simple => unreachable!(),
            ScreenPage => {
                self.screen_page = (self.screen_page + 1) % self.screens.len().div_ceil(4).max(1);
            }
            WindowMenu => {
                if self.prep.is_some() {
                    return Err("请先确认或取消预览。".into());
                }
                self.picker_open = !self.picker_open;
                if self.picker_open {
                    self.refresh_list(self.entry().map_or(0, |w| w.hwnd));
                }
                self.mirror()
            }
            Resume => {
                if self.live.is_none() || !self.single_window_mode() {
                    return Err("请重新选择窗口。".into());
                }
                let from = self.live.as_ref().unwrap().source.clone();
                self.refresh_list(from.hwnd);
                if !self.entry().is_some_and(|w| desktop::same_window(w, &from)) {
                    return Err("原窗口已关闭，无法恢复。".into());
                }
                if self.compact {
                    self.mini(false);
                }
                self.picker_open = false;
                return self.act(Cast);
            }
            BorrowLayout(k) => {
                self.set_borrow_layout(k)?;
            }
            BorrowAt(index) => {
                let w = self
                    .list
                    .get(index)
                    .cloned()
                    .ok_or("请重新选择要借入的窗口。")?;
                self.move_one(w, self.target, 0, true)?;
            }
            RetryReturn => {
                if self.smart_returns.pending() {
                    self.smart_returns.retry()?;
                    self.tell("已恢复原窗口位置。");
                }
                if let Some(u) = self.project_return.as_ref() {
                    desktop::unproject(u)?;
                    self.project_return = None;
                    self.tell("已取回原窗口。");
                }
            }
            Switch => {
                if self.is_projecting() {
                    self.freeze_project()?;
                    if self.compact {
                        self.mini(false);
                    }
                    focus(self.hwnd);
                    self.tell("大屏保持上一帧。选择下个窗口，预览后确认切换。");
                }
            }
            ShowController => {
                if let Some(stage) = self.live.as_mut().and_then(|v| v.project.as_mut()) {
                    stage.show()
                }
            }
            MatchPrimary => {
                if !self.match_available() {
                    return Err("请在投屏前选择独立扩展屏。".into());
                }
                self.match_primary = !self.match_primary;
                self.tell(if self.match_primary {
                    "只调整所选窗口和大屏，结束时恢复。大屏可能短暂闪屏。"
                } else {
                    "保留大屏分辨率，窗口按比例缩放。"
                });
            }
            StrategyPick(strategy) => {
                if self.active()
                    && self.match_primary
                    && strategy != self.strategy
                    && (strategy == Strategy::Mirror || self.strategy == Strategy::Mirror)
                {
                    return Err("请先结束投屏，再更换分辨率模式。".into());
                }
                if self.holding() && strategy != Strategy::Project {
                    return Err("大屏正保留上一帧，可直接换窗口。切换模式前请先遮屏。".into());
                }
                self.cancel();
                if strategy != Strategy::Project {
                    self.audience = None;
                }
                if self.strategy != strategy {
                    self.strategy = strategy;
                    self.reconcile_picker();
                }
                self.tell(match strategy {
                    Strategy::Project => "原窗口临时移到大屏，在主屏的操作视图里控制。",
                    Strategy::Mirror => "窗口留在主屏，大屏同步显示整个窗口。",
                    Strategy::Crop => "在本机预览里拖出矩形，确认后只投选中的区域。",
                });
            }
            Redraw => {
                self.reset_region()?;
            }
            Mode(m) => {
                if self.loan.is_some() && !matches!(m, 1 | 2) {
                    return Err("请先送回借窗或留在这里。".into());
                }
                if self.prep.is_some() {
                    return Err("请先完成或取消当前预览。".into());
                }
                if self.active() && m == 3 {
                    return Ok(());
                }
                if self.active() && m != 3 {
                    return Err("会议屏正被占用，结束投屏后可切换模式。".into());
                }
                self.cancel();
                self.picker_open = false;
                self.screen_page = 0;
                if m == 3 && self.mode != 3 {
                    self.strategy = self.borrow.prefs.strategy
                }
                self.mode = m;
                self.target = if m == 1 {
                    self.loan
                        .as_ref()
                        .and_then(|u| {
                            let current = desktop::inspect_presentable(u.borrowed_window().hwnd)?;
                            desktop::same_window(&current, u.borrowed_window())
                                .then(|| desktop::monitor(&current, &self.screens))
                                .flatten()
                        })
                        .unwrap_or_else(|| self.local())
                } else {
                    self.screens
                        .iter()
                        .enumerate()
                        .find(|(i, _)| *i != self.local())
                        .map_or(0, |(i, _)| i)
                };
                self.refresh();
                self.tell(
                    [
                        "先选窗口，再点屏幕直接送出。",
                        "先选接收屏，再选择需要临时借用的窗口。",
                        "点击屏幕图跳到中央。快捷键只移动鼠标，不切换应用。",
                        "请选择演示窗口。同一窗口内的标签页也会展示。",
                    ][m as usize],
                );
            }
            Refresh => {
                self.cancel();
                self.tell("已刷新窗口和显示器。");
                self.refresh();
            }
            FindBrowser => {
                let prefer = self.entry().map_or(0, |w| w.hwnd);
                self.cancel();
                self.refresh_list(prefer);
                let from = self.selection.wrapping_add(1).min(self.list.len());
                let Some(index) = (from..self.list.len())
                    .chain(0..from)
                    .find(|&idx| desktop::browser_name(&self.list[idx].app).is_some())
                else {
                    self.tell("未找到浏览器主窗口，请确认它在当前桌面。");
                    return Ok(());
                };
                self.picker_open = false;
                self.mirror();
                self.selection = index;
                self.page = index / 3;
                self.tell("已选中浏览器。再次点击可换到下一扇浏览器窗口。");
            }
            Select(i) => {
                self.picker_open = false;
                self.cancel();
                self.mirror();
                self.selection = i;
                self.tell(if self.single_window_mode() {
                    if self.auto_paused() && self.same_live_source() {
                        "大屏保持上一帧。还原窗口即可自动继续。"
                    } else if self.same_live_source() {
                        "正在同步此窗口。可直接回到原窗口操作。"
                    } else if self.entry().is_some_and(desktop::minimized) {
                        "投屏时会自动还原此窗口，结束后重新最小化。"
                    } else if self.active() {
                        "选好下一扇窗口后，点「切换投屏」。"
                    } else {
                        "只投此窗口，同一窗口内的标签页也会展示。"
                    }
                } else if self.mode == 3 && self.entry().is_some_and(desktop::minimized) {
                    "预览时自动还原，取消或结束后重新最小化。"
                } else {
                    "已选定窗口。确认前请留意同窗内的私密内容。"
                });
            }
            Next | Back => {
                self.cancel();
                let pages = (if self.mode == 1 {
                    self.borrow_indices().len()
                } else {
                    self.list.len()
                })
                .div_ceil(3)
                .max(1);
                self.page = if id == Next {
                    (self.page + 1) % pages
                } else {
                    (self.page + pages - 1) % pages
                };
            }
            Target(i) => {
                if self.active() {
                    return Err("演示会话中不能更换目标屏。".into());
                }
                self.cancel();
                self.recheck()?;
                if i >= self.screens.len() {
                    return Err("目标已失效".into());
                }
                self.target = i;
                if self.mode == 1 {
                    self.page = 0;
                }
                self.update_smart_size();
                if self.screens[i].primary {
                    self.match_primary = false;
                }
                match self.mode {
                    0 => {
                        let w = self.entry().cloned().ok_or("请先选择要投放的窗口。")?;
                        self.move_one(w, i, self.layout, false)?;
                    }
                    2 => {
                        desktop::jump(&self.screens[i])?;
                        self.show_ring(i);
                        self.tell("已跳到目标屏中心，未点击或改变应用焦点。");
                    }
                    3 => {
                        self.target_area()?;
                        self.tell("会议屏已选。请选择要展示的应用窗口。");
                    }
                    _ => self.tell("已修改接收屏，借用时只移动选中的一扇窗口。"),
                }
            }
            Layout(i) => {
                self.layout = i;
                self.quick.layout = i;
                self.save_preferences()?;
            }
            Follow => {
                self.follow = !self.follow;
                self.quick.follow = self.follow;
                self.save_preferences()?;
            }
            Pin => {
                self.pinned = !self.pinned;
                unsafe {
                    SetWindowPos(
                        self.hwnd,
                        if self.pinned { -1 } else { -2 },
                        0,
                        0,
                        0,
                        0,
                        0x13,
                    );
                }
            }
            Expand => {
                self.quick.auto_mini = false;
                self.mini(false);
            }
            Hide => {
                if self.first_project_review() {
                    self.end_display()?;
                    if self.tray {
                        hide(self.hwnd);
                    } else {
                        unsafe {
                            ShowWindow(self.hwnd, 6);
                        }
                    }
                } else if self.active()
                    && !self.compact
                    && (self.borrow.prefs.controls || !self.tray)
                {
                    self.cancel();
                    self.mini(true);
                } else if self.tray {
                    self.cancel();
                    hide(self.hwnd)
                } else {
                    unsafe {
                        ShowWindow(self.hwnd, 6);
                    }
                }
            }
            FocusSource => {
                let window = self.entry().ok_or("请先选择窗口。")?;
                if !self.same_live_source() || !direct::available(window) || !viewable(window.hwnd)
                {
                    return Err("投屏窗口已变化，请刷新。".into());
                }
                // Do not change window placement, even when the source is maximized.
                if unsafe { SetForegroundWindow(window.hwnd) } == 0 {
                    return Err("无法切回原窗口，可从任务栏打开。".into());
                }
            }
            Preview | Cast => {
                if id == Preview
                    && self.same_live_source()
                    && (self.auto_paused() || self.entry().is_some_and(desktop::minimized))
                {
                    return Err("当前窗口已最小化，点击「继续投屏」即可恢复。".into());
                }
                drag::cancel();
                self.toast_hide();
                self.prepare_source(id == Cast)?;
            }
            Publish => self.publish()?,
            Cancel => {
                if self.first_project_review() {
                    self.end_display()?;
                    self.tell("预览已取消，原窗口已取回。");
                } else {
                    let direct = self.direct_pending();
                    self.cancel();
                    if self.project_return.is_none() {
                        self.tell(if direct {
                            "已取消连接，大屏保持原状。"
                        } else {
                            "已取消预览，大屏保持原状。"
                        });
                    }
                }
            }
            Color => {
                self.ink = (self.ink + 1) % 3;
                self.pen = true;
            }
            Size => {
                self.large = !self.large;
            }
            Laser => {
                self.pen = !self.pen;
                self.tell(if self.pen {
                    "指向正在展示的窗口时显示光点。"
                } else {
                    "指示光点已关闭。"
                });
            }
            Freeze => {
                let projected = self.is_projecting();
                self.freeze()?;
                if projected {
                    focus(self.hwnd);
                }
            }
            Black => {
                self.picker_open = false;
                if self.active() && self.protect() {
                    self.tell("已临时遮屏。可重新投屏，或结束投屏。");
                }
            }
            End => {
                self.picker_open = false;
                self.end_display()?;
            }
            Go | Recall => {
                let from = self.entry().cloned().ok_or("请选择窗口。")?;
                let n = if id == Recall {
                    self.local()
                } else {
                    self.target
                };
                let borrow = id == Go && self.mode == 1;
                self.move_one(from, n, if borrow { 3 } else { 0 }, borrow)?;
            }
            Undo | Return => {
                if self.active() {
                    return Err("大屏保护中，不能执行恢复。".into());
                }
                let undo = (if id == Return { &self.loan } else { &self.undo })
                    .as_ref()
                    .ok_or("没有可恢复的记录。")?;
                if id == Undo
                    && desktop::changed(undo)
                    && !confirm(self.hwnd, "窗口位置或状态发生过变化。仍要恢复原位吗？")
                {
                    return Ok(());
                }
                desktop::restore(undo)?;
                if id == Return {
                    self.finish_loan()
                } else {
                    self.undo = None
                }
                self.refresh();
                self.tell("窗口已恢复到原来的位置。");
            }
            Keep => {
                if self.loan.is_none() {
                    return Err("暂无借入窗口。".into());
                }
                self.undo = self.loan.take();
                self.finish_loan();
                self.tell("已保留在这里，不会创建长期规则。");
            }
            Drag => {
                drag::set_enabled(self.hwnd, !self.drag || self.loan.is_some())?;
                self.drag = !self.drag;
                self.save_preferences()?;
                self.tell(if self.drag {
                    "拖动标题栏即可看到「投放」，滑入后选屏。"
                } else {
                    "已关闭拖拽投放。"
                });
            }
            EditShortcut(key) => {
                let [x, y] = center(self.hwnd);
                self.shortcuts_at(Pt { x, y })?;
                self.edit_shortcut(key);
            }
            Settings => {
                let [x, y] = center(self.hwnd);
                self.shortcuts_at(Pt { x, y })?;
            }
            Quick(..) | QuickMenu => unreachable!(),
        }
        Ok(())
    }
}
pub(crate) fn action(a: &mut App, id: Action) {
    if let Err(e) = a.act(id) {
        a.tell(e);
        a.preview_failed = matches!(id, Action::Preview | Action::Publish);
    }
    a.borrow_refresh();
    a.over = None;
    a.pressed = None;
    invalidate(a.hwnd)
}
