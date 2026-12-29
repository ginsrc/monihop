//! Manual updates. The UI thread never waits for GitHub, an archive or a worker.
mod http;
mod install;
mod release;

use crate::app::App;
use crate::platform::win::{H, PostMessageW, invalidate};
use release::{Latest, Release};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(crate) const CHANGED: u32 = 0x8000 + 320;
pub(crate) const RESTART: u32 = CHANGED + 1;
const BUSY: &str = "请先结束投屏或预览、归还借窗，等窗口和分辨率恢复后再更新。";

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Ahead(String),
    Available(Release),
    Downloading(u8),
    Ready(install::Pending),
    Failed(&'static str),
}

enum Event {
    Progress(u8),
    Done(Result<State, &'static str>),
}

#[derive(Default)]
pub(crate) struct Updater {
    state: State,
    worker: Option<Receiver<Event>>,
    restart_requested: bool,
    pub(crate) install: Option<install::Pending>,
}

pub(crate) struct View {
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) action: &'static str,
    pub(crate) busy: bool,
    pub(crate) warning: bool,
    pub(crate) progress: Option<u8>,
}

impl Updater {
    pub(crate) fn edition(&self) -> &'static str {
        release::channel().map_or("渠道待确认", |c| c.name())
    }
    pub(crate) fn view(&self) -> View {
        use State::*;
        let (title, detail, action) = match &self.state {
            Idle => (
                "软件更新".into(),
                "从 GitHub 获取最新正式版".into(),
                "检查更新",
            ),
            Checking => ("正在检查更新".into(), "正在连接 GitHub…".into(), "检查中…"),
            Current => (
                "已是最新版本".into(),
                format!("GitHub 正式版  {}", release::CURRENT),
                "重新检查",
            ),
            Ahead(latest) => (
                "无需更新".into(),
                format!("GitHub 正式版 {latest}，低于本机版本"),
                "重新检查",
            ),
            Available(next) => (
                format!("发现新版本  {}", next.version),
                format!(
                    "{}  ·  {:.1} MB  ·  GitHub",
                    next.channel.name(),
                    next.bytes as f64 / 1_000_000.0
                ),
                "下载更新",
            ),
            Downloading(percent) => (
                if *percent < 100 {
                    "正在下载更新"
                } else {
                    "正在校验更新包"
                }
                .into(),
                "完成后可自行选择重启时间".into(),
                "下载中…",
            ),
            Ready(install) if install.channel == release::Channel::Setup => (
                format!("安装包 {} 已就绪", install.version),
                "校验通过，继续将退出并打开安装向导。".into(),
                "启动安装",
            ),
            Ready(install) => (
                format!("版本 {} 已就绪", install.version),
                "校验通过，重启后生效。保留本机设置。".into(),
                "重启并更新",
            ),
            Failed(msg) => ("更新未完成".into(), (*msg).into(), "重新检查"),
        };
        View {
            title,
            detail,
            action,
            busy: self.worker.is_some() || self.restart_requested,
            warning: matches!(self.state, Failed(_)),
            progress: match self.state {
                Downloading(p) => Some(p),
                _ => None,
            },
        }
    }

    fn start(
        &mut self,
        hwnd: H,
        step: State,
        job: impl FnOnce(&dyn Fn(u8)) -> Result<State, &'static str> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let launched = std::thread::Builder::new()
            .name("monihop-update".into())
            .spawn(move || {
                let send = |event| {
                    if tx.send(event).is_ok() {
                        // SAFETY: just a wakeup. No pointer or user-supplied message payload is trusted.
                        unsafe {
                            PostMessageW(hwnd, CHANGED, 0, 0);
                        }
                    }
                };
                let result = job(&|p| send(Event::Progress(p)));
                send(Event::Done(result));
            });
        if launched.is_ok() {
            self.worker = Some(rx);
            self.state = step;
        } else {
            self.state = State::Failed("无法启动更新任务，请稍后再试。");
        }
    }

    fn poll(&mut self) -> bool {
        let Some(rx) = &self.worker else {
            return false;
        };
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(Event::Progress(value)) => {
                    self.state = State::Downloading(value);
                    changed = true;
                }
                Ok(Event::Done(result)) => {
                    self.state = result.unwrap_or_else(State::Failed);
                    self.worker = None;
                    return true;
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Failed("更新任务中断，请重试。");
                    self.worker = None;
                    return true;
                }
            }
        }
    }
}

impl App {
    pub(crate) fn poll_update(&mut self) {
        if self.updater.poll() && self.shortcut_open() {
            invalidate(self.borrow.menu);
        }
    }

    fn safe_to_restart(&self) -> bool {
        !self.active()
            && self.live.is_none()
            && self.prep.is_none()
            && self.loan.is_none()
            && self.project_return.is_none()
            && !self.smart_returns.pending()
            && self.display_lease.is_none()
            && self
                .mode_change
                .is_none_or(|at| at.elapsed().as_secs() >= 4)
    }

    pub(crate) fn update_clicked(&mut self) -> Result<String, String> {
        if self.updater.worker.is_some() || self.updater.restart_requested {
            return Ok(String::new());
        }
        match &self.updater.state {
            State::Available(_) => {
                let State::Available(next) = std::mem::take(&mut self.updater.state) else {
                    unreachable!()
                };
                self.updater
                    .start(self.hwnd, State::Downloading(0), move |progress| {
                        install::prepare(next, progress).map(State::Ready)
                    });
            }
            State::Ready(_) => {
                if !self.safe_to_restart() {
                    return Err(BUSY.into());
                }
                // Post instead of re-entering the main procedure from the settings window.
                if unsafe { PostMessageW(self.hwnd, RESTART, 0, 0) } == 0 {
                    return Err("无法安排重启，请重试。".into());
                }
                self.updater.restart_requested = true;
            }
            _ => self.updater.start(self.hwnd, State::Checking, |_| {
                Ok(match release::check()? {
                    Latest::Current => State::Current,
                    Latest::LocalAhead(v) => State::Ahead(v),
                    Latest::New(next) => State::Available(next),
                })
            }),
        }
        Ok(String::new())
    }

    pub(crate) fn begin_restart(&mut self) -> bool {
        if !std::mem::take(&mut self.updater.restart_requested) {
            return false;
        }
        if !self.safe_to_restart() {
            self.borrow.warning = true;
            self.borrow.message = BUSY.into();
            invalidate(self.borrow.menu);
            return false;
        }
        if let State::Ready(pending) = std::mem::take(&mut self.updater.state) {
            self.updater.install = Some(pending);
            return true;
        }
        false
    }
}

pub(crate) use install::announce_start;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_error_is_retryable_and_does_not_mark_current() {
        let (tx, rx) = mpsc::channel();
        let mut app = Updater {
            state: State::Checking,
            worker: Some(rx),
            ..Default::default()
        };
        assert!(app.view().busy);
        tx.send(Event::Done(Err("offline"))).unwrap();
        assert!(app.poll());
        let view = app.view();
        assert!(view.warning && !view.busy);
        assert_eq!(view.action, "重新检查");
    }
}
