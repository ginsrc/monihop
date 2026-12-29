//! Shared placement rules for the panel, overlay and edge picker.
use crate::app::{Action, App};
use crate::platform::desktop::{self, Window};

pub(crate) mod borrow;
pub(crate) mod borrow_policy;

impl App {
    pub(crate) fn move_one(
        &mut self,
        from: Window,
        n: usize,
        layout: u8,
        borrow: bool,
    ) -> Result<(), String> {
        if self.active() || self.prep.is_some() {
            return Err("大屏正在使用中，请先结束投屏。".into());
        }
        if self.loan.is_some() {
            return Err("请先送回借窗或留在这里。".into());
        }
        self.screens = self.checked_screens()?;
        if !desktop::valid(&from) {
            return Err("窗口已变化，先刷新列表。".into());
        }
        let target = self.screens.get(n).ok_or("没有可用目标屏。")?;
        if desktop::monitor(&from, &self.screens) == Some(n) {
            return Err("窗口已在这块屏上，请改选其他屏幕。".into());
        }
        if borrow {
            let undo = desktop::borrow(&from, target, self.borrow.keys.layout())?;
            self.begin_loan(undo, n);
            self.tell("已借入真实窗口。修改会保存，点送回可恢复原位。")
        } else {
            self.undo = Some(desktop::send(&from, target, layout)?);
            if !self.quick.open() {
                self.toast_show(self.local(), "窗口已移到目标屏", Some(Action::Undo));
            }
            self.tell("窗口已移到目标屏。可撤销上次移动。");
            if self.follow
                && let Some(target) = self.screens.get(n)
                && desktop::jump(target).is_err()
            {
                self.tell("窗口已移动，鼠标未能跟随。")
            }
        }
        self.refresh_list(from.hwnd);
        Ok(())
    }
}
