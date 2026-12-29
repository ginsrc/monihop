//! Single-instance startup, message loop and orderly shutdown.
use super::*;
fn run() -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(-4);
        let hr = CoInitializeEx(null(), 2);
        if hr < 0 {
            return Err(format!("无法初始化图形线程 {hr:X}"));
        }
        let m = CreateMutexW(null(), 0, wide(r"Local\MoniHop.Rust.Preview.v2").as_ptr());
        if m == 0 {
            return Err("无法建立单实例。".into());
        }
        if GetLastError() == 183 {
            let old = FindWindowW(wide(MAIN).as_ptr(), null());
            if old != 0 {
                PostMessageW(old, quick_shell::TOGGLE, 0, 0);
            }
            CloseHandle(m);
            CoUninitialize();
            return Ok(());
        }
        if !register(MAIN, wnd)
            || !register(VIDEO, video)
            || !project::register_classes()
            || !quick_shell::register_all()
            || !borrow::register_class()
        {
            return Err("窗口类初始化失败".into());
        }
        let h = quick_shell::window(MAIN, 0);
        if h == 0 {
            return Err("主窗口创建失败".into());
        }
        let tracker = quick_anchor::Tracker::start();
        let mut a = App::new(h);
        a.quick.track_ok = tracker.available();
        a.fit_panel();
        a.tray = tray(h, true);
        a.taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        WTSRegisterSessionNotification(h, 0);
        if SetTimer(h, 2, 1600, 0) == 0 {
            a.tell("自动刷新不可用，可点「刷新」更新窗口。");
        }
        APP.with(|c| c.replace(Some(a)));

        APP.with(|state| {
            let mut app = state.borrow_mut();
            let a = app.as_mut().unwrap();
            a.quick.dark = quick_shell::dark_theme();
            a.drag = true;
            a.borrow_init();
            a.load_preferences();
            if let Err(e) = drag::set_enabled(h, a.drag) {
                a.drag = false;
                a.tell(e);
                a.toast_show(a.local(), e, None)
            }
        });
        if std::env::args_os().any(|a| a == "--panel")
            || APP.with(|c| !c.borrow().as_ref().unwrap().tray)
        {
            ShowWindow(h, 5);
        } else if std::env::args_os().any(|a| a == "--quick") {
            PostMessageW(h, quick_shell::TOGGLE, 0, 0);
        }

        invalidate(h);
        crate::update::announce_start();
        let mut msg = Msg::default();
        let result = loop {
            let got = GetMessageW(&mut msg, 0, 0, 0);
            if got == 0 {
                break Ok(());
            }
            if got < 0 {
                break Err("消息循环异常。".into());
            }

            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        };
        if IsWindow(h) != 0 {
            SendMessageW(h, 0x10, 0, 0);
        }
        let pending = APP
            .with(|c| c.replace(None))
            .and_then(|a| a.updater.install);
        drop(tracker);
        CloseHandle(m);
        CoUninitialize();
        if result.is_ok()
            && let Some(pending) = pending
        {
            pending.finish();
        }
        result
    }
}
pub(crate) fn start() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == smart::WATCH)
    {
        smart::watch();
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == resolution::WATCH)
    {
        resolution::watch();
        return;
    }
    if let Err(e) = run() {
        error(&e);
        std::process::exit(1)
    }
}
