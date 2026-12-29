//! Win32 desktop shell. All HWND access is confined to the UI thread.
#![allow(non_snake_case)]
use std::ffi::c_void;
use std::ptr::null;
pub type H = isize;
pub type R = [i32; 4];
#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct Pt {
    pub x: i32,
    pub y: i32,
}
#[repr(C)]
#[derive(Default)]
pub struct Msg {
    pub hwnd: H,
    pub kind: u32,
    pub wp: usize,
    pub lp: isize,
    time: u32,
    point: Pt,
    private: u32,
}
#[repr(C)]
pub struct Class {
    style: u32,
    proc: unsafe extern "system" fn(H, u32, usize, isize) -> isize,
    extra: i32,
    winextra: i32,
    inst: H,
    icon: H,
    cursor: H,
    brush: H,
    menu: *const u16,
    class: *const u16,
}
#[repr(C)]
#[derive(Default)]
pub struct Paint {
    hdc: H,
    erase: i32,
    rect: R,
    restore: i32,
    inc: i32,
    pub rgb: [u8; 32],
}
#[repr(C)]
#[derive(Default)]
struct Thumb {
    flags: u32,
    dest: R,
    src: R,
    opacity: u8,
    show: i32,
    client: i32,
}
#[repr(C)]
struct Notify {
    cb: u32,
    hwnd: H,
    id: u32,
    flags: u32,
    msg: u32,
    icon: H,
    tip: [u16; 128],
    state: u32,
    mask: u32,
    info: [u16; 256],
    timeout: u32,
    title: [u16; 64],
    m: u32,
    guid: [u8; 16],
    balloon: H,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> H;
    pub fn CreateMutexW(sec: *const c_void, own: i32, name: *const u16) -> H;
    pub fn GetLastError() -> u32;
    pub fn CloseHandle(h: H) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoInitializeEx(p: *const c_void, kind: u32) -> i32;
    pub fn CoUninitialize();
}
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmRegisterThumbnail(dest: H, src: H, t: *mut H) -> i32;
    fn DwmUpdateThumbnailProperties(t: H, p: *const Thumb) -> i32;
    pub fn DwmUnregisterThumbnail(t: H) -> i32;
    pub fn DwmGetWindowAttribute(h: H, id: u32, d: *mut c_void, len: u32) -> i32;
    pub fn DwmFlush() -> i32;
}
#[link(name = "wtsapi32")]
unsafe extern "system" {
    pub fn WTSRegisterSessionNotification(w: H, flags: u32) -> i32;
    pub fn WTSUnRegisterSessionNotification(w: H) -> i32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(mode: u32, data: *const Notify) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    pub fn SetProcessDpiAwarenessContext(a: H) -> i32;
    fn RegisterClassW(c: *const Class) -> u16;
    pub fn LoadCursorW(modul: H, id: *const u16) -> H;
    fn LoadIconW(modul: H, id: *const u16) -> H;
    fn LoadImageW(module: H, id: *const u16, kind: u32, width: i32, height: i32, flags: u32) -> H;
    fn DestroyIcon(icon: H) -> i32;
    pub fn FindWindowW(class: *const u16, name: *const u16) -> H;
    pub fn GetMessageW(msg: *mut Msg, h: H, min: u32, max: u32) -> i32;
    #[cfg(test)]
    pub fn PeekMessageW(msg: *mut Msg, h: H, min: u32, max: u32, mode: u32) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
    pub fn SendMessageW(h: H, m: u32, w: usize, l: isize) -> isize;
    pub fn PostMessageW(h: H, m: u32, w: usize, l: isize) -> i32;
    pub fn DefWindowProcW(h: H, m: u32, w: usize, l: isize) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn SetWindowLongPtrW(h: H, idx: i32, l: isize) -> isize;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        menu: H,
        inst: H,
        p: *const c_void,
    ) -> H;
    pub fn DestroyWindow(w: H) -> i32;
    pub fn ShowWindow(w: H, how: i32) -> i32;
    pub fn IsWindow(w: H) -> i32;
    pub fn IsWindowVisible(w: H) -> i32;
    pub fn IsIconic(w: H) -> i32;
    pub fn SetWindowPos(w: H, after: H, x: i32, y: i32, width: i32, height: i32, flags: u32)
    -> i32;
    pub fn GetWindowRect(h: H, r: *mut R) -> i32;
    pub fn GetClientRect(h: H, r: *mut R) -> i32;
    pub fn GetCursorPos(p: *mut Pt) -> i32;
    pub fn ClientToScreen(h: H, p: *mut Pt) -> i32;
    pub fn GetForegroundWindow() -> H;
    pub fn SetForegroundWindow(h: H) -> i32;
    pub fn WindowFromPoint(p: Pt) -> H;
    pub fn GetAncestor(h: H, flags: u32) -> H;
    pub fn SetTimer(h: H, id: usize, ms: u32, fun: usize) -> usize;
    pub fn KillTimer(h: H, id: usize) -> i32;
    pub fn GetDpiForWindow(h: H) -> u32;
    pub fn GetSystemMetrics(idx: i32) -> i32;
    pub fn InvalidateRect(h: H, r: *const R, b: i32) -> i32;
    pub fn BeginPaint(h: H, p: *mut Paint) -> H;
    pub fn EndPaint(h: H, p: *const Paint) -> i32;
    pub fn FillRect(dc: H, r: *const R, brush: H) -> i32;
    pub fn DrawTextW(dc: H, s: *const u16, n: i32, r: *mut R, f: u32) -> i32;
    fn MessageBoxW(h: H, s: *const u16, t: *const u16, f: u32) -> i32;
    pub fn GetAsyncKeyState(v: i32) -> i16;
    pub fn RegisterWindowMessageW(s: *const u16) -> u32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateCompatibleDC(h: H) -> H;
    pub fn CreateCompatibleBitmap(dc: H, w: i32, h: i32) -> H;
    pub fn DeleteDC(h: H) -> i32;
    pub fn DeleteObject(h: H) -> i32;
    pub fn CreateSolidBrush(c: u32) -> H;
    pub fn SelectObject(h: H, v: H) -> H;
    pub fn GetStockObject(n: i32) -> H;
    pub fn RoundRect(h: H, x: i32, y: i32, r: i32, b: i32, dx: i32, dy: i32) -> i32;
    pub fn SetBkMode(h: H, mode: i32) -> i32;
    pub fn SetTextColor(h: H, c: u32) -> u32;
    pub fn CreateFontW(
        height: i32,
        w: i32,
        es: i32,
        or: i32,
        weight: i32,
        it: u32,
        ul: u32,
        s: u32,
        charset: u32,
        precision: u32,
        clip: u32,
        quality: u32,
        fam: u32,
        name: *const u16,
    ) -> H;
    pub fn BitBlt(
        dest: H,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: H,
        sx: i32,
        sy: i32,
        op: u32,
    ) -> i32;
}
pub fn wide(t: &str) -> Vec<u16> {
    t.encode_utf16().chain([0]).collect()
}
pub fn rgb(x: u32) -> u32 {
    (x & 255) << 16 | (x & 0xff00) | (x >> 16) & 255
}
pub fn error(s: &str) {
    unsafe {
        MessageBoxW(0, wide(s).as_ptr(), wide("MoniHop · 跃屏").as_ptr(), 0x10);
    }
}
pub fn confirm(h: H, s: &str) -> bool {
    unsafe { MessageBoxW(h, wide(s).as_ptr(), wide("MoniHop · 跃屏").as_ptr(), 0x124) == 6 }
}
pub fn icon() -> H {
    unsafe {
        let ico = LoadIconW(GetModuleHandleW(null()), 101 as _);
        if ico == 0 {
            LoadIconW(0, 32512 as _)
        } else {
            ico
        }
    }
}
/// Explicit sizes avoid scaling the system-sized class icon down to 16px.
/// Keep owned handles separate from shared LoadIconW handles.
struct SizedIcon(H);
impl Drop for SizedIcon {
    fn drop(&mut self) {
        // SAFETY: only successful, non-shared LoadImageW calls enter the cache.
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

pub fn brand_icon(side: i32) -> H {
    thread_local! {
        static ICONS: std::cell::RefCell<Vec<(i32,SizedIcon)>>=const{std::cell::RefCell::new(Vec::new())};
    }
    let side = side.clamp(12, 256);
    ICONS.with_borrow_mut(|icons| {
        if let Some((_, i)) = icons.iter().find(|(s, _)| *s == side) {
            return i.0;
        }
        // SAFETY: 101 is the group icon compiled into this process. Do not
        // request LR_SHARED, which can return a previously loaded size.
        let h = unsafe { LoadImageW(GetModuleHandleW(null()), 101 as _, 1, side, side, 0) };
        if h == 0 {
            return icon();
        }
        if icons.len() >= 16 {
            icons.remove(0);
        }
        icons.push((side, SizedIcon(h)));
        h
    })
}
pub fn tray(h: H, add: bool) -> bool {
    unsafe {
        let mut n: Notify = std::mem::zeroed();
        n.cb = size_of::<Notify>() as _;
        n.hwnd = h;
        n.flags = 7;
        n.msg = 0x8042;
        n.id = 1;
        n.icon = brand_icon(GetSystemMetrics(49)); // SM_CXSMICON
        let t = wide("MoniHop · 跃屏");
        n.tip[..t.len()].copy_from_slice(&t);
        Shell_NotifyIconW(if add { 0 } else { 2 }, &n) != 0
    }
}
pub const MAIN: &str = "MoniHop.Rust.Desk.R1";
pub const VIDEO: &str = "MoniHop.Rust.Video.R1";
pub fn register(
    name: &str,
    proc: unsafe extern "system" fn(H, u32, usize, isize) -> isize,
) -> bool {
    unsafe {
        let cname = wide(name);
        let c = Class {
            style: 0,
            proc,
            extra: 0,
            winextra: 0,
            inst: GetModuleHandleW(null()),
            icon: icon(),
            cursor: LoadCursorW(0, 32512 as _),
            brush: if name == VIDEO { GetStockObject(4) } else { 0 },
            menu: null(),
            class: cname.as_ptr(),
        };
        RegisterClassW(&c) != 0
    }
}
pub fn create(class: &str, title: &str, style: u32, ex: u32, r: R, owner: H) -> H {
    unsafe {
        CreateWindowExW(
            ex,
            wide(class).as_ptr(),
            wide(title).as_ptr(),
            style,
            r[0],
            r[1],
            r[2] - r[0],
            r[3] - r[1],
            owner,
            0,
            GetModuleHandleW(null()),
            null(),
        )
    }
}
pub fn surface(r: R, owner: H) -> Result<H, String> {
    let h = create(
        VIDEO,
        "MoniHop · 会议画面",
        0x80000000,
        0x08000080,
        r,
        owner,
    );
    if h == 0 {
        Err(format!("输出窗口创建失败 ({})", unsafe {
            GetLastError()
        }))
    } else {
        Ok(h)
    }
}
pub fn place(h: H, r: R, top: H, visible: bool) -> bool {
    unsafe {
        SetWindowPos(
            h,
            top,
            r[0],
            r[1],
            r[2] - r[0],
            r[3] - r[1],
            0x10 | if visible { 0x40 } else { 0 },
        ) != 0
    }
}
pub fn client(h: H) -> R {
    let mut r = [0; 4];
    unsafe {
        GetClientRect(h, &mut r);
    }
    r
}
pub fn winrect(h: H) -> R {
    let mut r = [0; 4];
    unsafe {
        GetWindowRect(h, &mut r);
    }
    r
}
pub fn pos(h: H) -> Pt {
    let mut p = Pt::default();
    unsafe {
        ClientToScreen(h, &mut p);
    }
    p
}
pub fn cursor() -> Pt {
    let mut pt = Pt::default();
    unsafe {
        GetCursorPos(&mut pt);
    }
    pt
}
pub fn invalidate(h: H) {
    unsafe {
        InvalidateRect(h, null(), 0);
    }
}
pub fn thumbnail(dst: H, src: H, rect: R) -> H {
    unsafe {
        let mut id = 0;
        if DwmRegisterThumbnail(dst, src, &mut id) < 0 {
            return 0;
        }
        let info = Thumb {
            flags: 0x1 | 0x4 | 0x8 | 0x10,
            dest: rect,
            opacity: 255,
            show: 1,
            client: 1,
            ..Default::default()
        };
        if DwmUpdateThumbnailProperties(id, &info) < 0 {
            DwmUnregisterThumbnail(id);
            return 0;
        }
        id
    }
}
pub fn focus(h: H) {
    unsafe {
        ShowWindow(h, 9);
        SetForegroundWindow(h);
    }
}
pub fn destroy(h: H) {
    if h != 0 {
        unsafe {
            DestroyWindow(h);
        }
    }
}
pub fn hide(h: H) {
    if h != 0 {
        unsafe {
            ShowWindow(h, 0);
        }
    }
}
pub fn viewable(h: H) -> bool {
    unsafe { h != 0 && IsWindowVisible(h) != 0 && IsIconic(h) == 0 }
}
pub fn contains(r: R, x: i32, y: i32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}
