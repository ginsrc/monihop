//! Physical desktop adapter. The process must opt in to PerMonitorV2 before creating any windows.
//! Coordinates are physical desktop pixels [left, top, right, bottom], except for
//! Placement::normal, which always stays in Windows workspace coordinates.

type Rect = [i32; 4];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub id: String,
    pub area: Rect,
    pub work: Rect,
    pub primary: bool,
}

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

#[derive(Clone, Debug)]
pub struct Window {
    pub hwnd: isize,
    pub app: String,
    pub rect: Rect,
    key: Owner,
    pub(crate) resizable: bool,
    maximized: bool,
    pub(crate) drag_restore: Option<Rect>,
}

impl Window {
    pub(crate) fn drag_maximized(&self) -> bool {
        self.maximized || self.drag_restore.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    pid: u32,
    thread: u32,
    created: [u32; 2],
    class_atom: u16,
}

#[derive(Clone, Debug)]
pub struct Undo {
    before: Placement,
    original: Option<Screen>,
    dpi: u32,
    after: Window,
    projected: Option<Projection>,
    transfer: Option<Transfer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transfer {
    Drop(u8),
    Borrow(u8),
}

impl Undo {
    pub(crate) fn borrowed_window(&self) -> &Window {
        &self.after
    }

    pub(crate) fn origin_id(&self) -> Option<&str> {
        self.original.as_ref().map(|s| s.id.as_str())
    }
}

#[derive(Clone, Copy, Debug)]
struct Projection {
    // GetWindowRect includes invisible resize borders. Keep that rectangle
    // for SetWindowPos and DWM's physical frame for the local view.
    outer: Rect,
    visible: Rect,
    // We temporarily put a maximized app in normal mode so the taskbar
    // cannot constrain its frame. Preserve the user's original restore box.
    normalized: bool,
}

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MonitorInfo {
    cb: u32,
    area: Rect,
    work: Rect,
    flags: u32,
    name: [u16; 32],
}

#[repr(C)]
struct Device {
    cb: u32,
    name: [u16; 32],
    description: [u16; 128],
    flags: u32,
    id: [u16; 128],
    key: [u16; 128],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Placement {
    length: u32,
    flags: u32,
    show: u32,
    min: [i32; 2],
    max: [i32; 2],
    normal: Rect,
}

const _: () = {
    assert!(size_of::<MonitorInfo>() == 104);
    assert!(size_of::<Device>() == 840);
    assert!(size_of::<Placement>() == 44);
};

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumDisplayMonitors(
        dc: isize,
        clip: *const Rect,
        callback: unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32,
        state: isize,
    ) -> i32;
    fn GetMonitorInfoW(m: isize, mi: *mut MonitorInfo) -> i32;
    fn EnumDisplayDevicesW(name: *const u16, index: u32, d: *mut Device, flags: u32) -> i32;
    fn MonitorFromRect(r: *const Rect, mode: u32) -> isize;
    fn EnumWindows(callback: unsafe extern "system" fn(isize, isize) -> i32, state: isize) -> i32;
    fn GetWindowThreadProcessId(h: isize, pid: *mut u32) -> u32;
    fn GetWindowLongW(h: isize, index: i32) -> i32;
    fn GetClassLongW(h: isize, index: i32) -> u32;
    fn GetWindow(h: isize, cmd: u32) -> isize;
    fn GetShellWindow() -> isize;
    fn GetDesktopWindow() -> isize;
    fn GetClassNameW(h: isize, s: *mut u16, n: i32) -> i32;
    fn GetWindowRect(h: isize, r: *mut Rect) -> i32;
    fn ShowWindow(h: isize, cmd: i32) -> i32;
    fn ShowWindowAsync(h: isize, cmd: i32) -> i32;
    fn IsIconic(h: isize) -> i32;
    fn IsWindowVisible(h: isize) -> i32;
    fn IsZoomed(h: isize) -> i32;
    fn GetWindowPlacement(h: isize, p: *mut Placement) -> i32;
    fn SetWindowPlacement(h: isize, p: *const Placement) -> i32;
    fn SetWindowPos(
        h: isize,
        insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetCursorPos(pt: *mut Point) -> i32;
}
#[link(name = "shcore")]
unsafe extern "system" {
    fn GetDpiForMonitor(h: isize, kind: u32, x: *mut u32, y: *mut u32) -> i32;
}
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(h: isize, attr: u32, value: *mut c_void, bytes: u32) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn CloseHandle(h: isize) -> i32;
    fn GetProcessTimes(
        h: isize,
        create: *mut [u32; 2],
        exit: *mut [u32; 2],
        kernel: *mut [u32; 2],
        user: *mut [u32; 2],
    ) -> i32;
    fn QueryFullProcessImageNameW(h: isize, flags: u32, out: *mut u16, n: *mut u32) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, flags: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        context: u32,
        iid: *const Guid,
        out: *mut *mut VirtualDesktop,
    ) -> i32;
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

// ABI prefix: IUnknown then IVirtualDesktopManager::IsWindowOnCurrentVirtualDesktop.
#[repr(C)]
struct VirtualDesktop {
    vtable: *const DesktopMethods,
}
#[repr(C)]
struct DesktopMethods {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut VirtualDesktop) -> u32,
    on_current: unsafe extern "system" fn(*mut VirtualDesktop, isize, *mut i32) -> i32,
}

struct DesktopCheck {
    ptr: *mut VirtualDesktop,
    balance: bool,
}

impl DesktopCheck {
    // Keep all operations on the calling thread. COM may already be initialized for WinRT.
    fn open() -> Self {
        const CLASS: Guid = Guid(
            0xaa509086,
            0x5ca9,
            0x4c25,
            [0x8f, 0x95, 0x58, 0x9d, 0x3c, 0x07, 0xb4, 0x8a],
        );
        const IID: Guid = Guid(
            0xa5cd92ff,
            0x29be,
            0x454c,
            [0x8d, 0x04, 0xd8, 0x28, 0x79, 0xfb, 0x3f, 0x1b],
        );
        let mut ptr = null_mut();
        // SAFETY: no pointer escapes this thread, the requested IID defines the vtable.
        unsafe {
            let hr = CoInitializeEx(null_mut(), 2);
            if (hr >= 0 || hr as u32 == 0x80010106)
                && CoCreateInstance(&CLASS, null_mut(), 1, &IID, &mut ptr) < 0
            {
                ptr = null_mut()
            }
            Self {
                ptr,
                balance: hr >= 0,
            }
        }
    }
    fn current(&self, hwnd: isize) -> bool {
        if self.ptr.is_null() {
            return false;
        }
        let mut yes = 0;
        // SAFETY: open acquired one live reference to IVirtualDesktopManager.
        unsafe { ((*(*self.ptr).vtable).on_current)(self.ptr, hwnd, &mut yes) >= 0 && yes != 0 }
    }
}
impl Drop for DesktopCheck {
    fn drop(&mut self) {
        // SAFETY: release only references owned by this instance, before balancing COM.
        unsafe {
            if !self.ptr.is_null() {
                ((*(*self.ptr).vtable).release)(self.ptr);
            }
            if self.balance {
                CoUninitialize();
            }
        }
    }
}

fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(s.split(|v| *v == 0).next().unwrap_or_default())
}

pub fn screens() -> Vec<Screen> {
    screen_devices()
        .into_iter()
        .map(|(screen, _)| screen)
        .collect()
}

// A DISPLAY name is a transient Win32 call argument, never a routing key.
// Resolve it together with the verified interface ID on each mode change.
pub(crate) fn screen_devices() -> Vec<(Screen, [u16; 32])> {
    unsafe extern "system" fn push(h: isize, _dc: isize, _rect: *mut Rect, state: isize) -> i32 {
        // SAFETY: synchronous callback owns the exclusive borrow of the caller's vec.
        // MonitorInfo and Device are C structs of integers with cb initialized before use.
        unsafe {
            let mut info: MonitorInfo = zeroed();
            info.cb = size_of::<MonitorInfo>() as u32;
            if GetMonitorInfoW(h, &mut info) == 0 {
                return 0;
            }
            let mut paths = Vec::new();
            let mut device: Device = zeroed();
            device.cb = size_of::<Device>() as u32;
            for i in 0..32 {
                if EnumDisplayDevicesW(info.name.as_ptr(), i, &mut device, 1) == 0 {
                    break;
                }
                if device.flags & 1 == 0 {
                    continue;
                }
                let path = wide(&device.id);
                if !path.is_empty() {
                    paths.push(path.to_ascii_lowercase());
                }
            }
            paths.sort();
            paths.dedup();
            // Never use a DISPLAY number as a remembered route. Stable path missing
            // means this monitor can be shown but is not eligible as a destination.
            let id = paths.join("|");
            let list = &mut *(state as *mut Vec<(Screen, [u16; 32])>);
            list.push((
                Screen {
                    id,
                    area: info.area,
                    work: info.work,
                    primary: info.flags & 1 != 0,
                },
                info.name,
            ));
        }
        1
    }
    let mut list = Vec::<(Screen, [u16; 32])>::new();
    // SAFETY: enumeration is synchronous. Callback retains no reference to list.
    if unsafe { EnumDisplayMonitors(0, std::ptr::null(), push, &mut list as *mut _ as isize) } == 0
    {
        return vec![];
    }
    list.sort_by_key(|(s, _)| (!s.primary, s.area[0], s.area[1]));
    list
}

fn unique<'a>(id: &str, s: &'a [Screen]) -> Option<&'a Screen> {
    if id.is_empty() {
        return None;
    }
    let mut found = s.iter().filter(|m| m.id == id);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

fn dimensions(r: Rect) -> (i32, i32) {
    (r[2].saturating_sub(r[0]), r[3].saturating_sub(r[1]))
}

fn overlap(a: Rect, b: Rect) -> i64 {
    let (w, h) = dimensions([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]);
    i64::from(w.max(0)) * i64::from(h.max(0))
}

pub fn monitor(w: &Window, s: &[Screen]) -> Option<usize> {
    s.iter()
        .enumerate()
        .map(|(i, m)| (i, overlap(w.rect, m.area)))
        .filter(|(_, a)| *a > 0)
        .max_by_key(|(_, a)| *a)
        .map(|(i, _)| i)
}

impl Screen {
    /// Work area is dynamic (e.g. the taskbar settles after reconnect).
    /// Route only by the same physical output and desktop geometry.
    pub(crate) fn same_output(&self, other: &Self) -> bool {
        self.id == other.id && self.area == other.area && self.primary == other.primary
    }
    pub(crate) fn dpi(&self) -> u32 {
        let (mut x, mut y) = (0, 0);
        // SAFETY: input rect and both outputs remain live through each call.
        unsafe {
            let h = MonitorFromRect(&self.area, 0);
            if h != 0 && GetDpiForMonitor(h, 0, &mut x, &mut y) >= 0 && x != 0 {
                x
            } else {
                96
            }
        }
    }
    fn half(&self, right: bool) -> Rect {
        let mut r = self.work;
        let mid = r[0] + (r[2] - r[0]) / 2;
        if right {
            r[0] = mid;
        } else {
            r[2] = mid;
        }
        r
    }
    fn drag_half(&self, second: bool) -> Rect {
        let (width, height) = dimensions(self.area);
        if width >= height {
            return self.half(second);
        }
        let mut r = self.work;
        let mid = r[1] + (r[3] - r[1]) / 2;
        r[if second { 1 } else { 3 }] = mid;
        r
    }
    fn offset(&self, mut r: Rect, sign: i32) -> Rect {
        for (i, v) in r.iter_mut().enumerate() {
            *v += sign * (self.work[i % 2] - self.area[i % 2]);
        }
        r
    }
    fn to_workspace(&self, r: Rect) -> Rect {
        self.offset(r, -1)
    }
    fn to_desktop(&self, r: Rect) -> Rect {
        self.offset(r, 1)
    }
}

fn translate(r: Rect, src: Rect, dst: Rect, ratio: f64, resizable: bool) -> Rect {
    let mut out = [0; 4];
    for i in 0..2 {
        let room = (dst[i + 2] - dst[i]).max(1);
        let len = (r[i + 2] - r[i]).max(1);
        let mut size = len;
        if resizable {
            size = ((f64::from(len) * ratio).round() as i32).clamp(1, room)
        }
        let center = (f64::from(r[i] - src[i]) + f64::from(len) / 2.0)
            / f64::from((src[i + 2] - src[i]).max(1));
        let shift = (center * f64::from(room) - f64::from(size) / 2.0).floor() as i32;
        out[i] = dst[i] + shift.clamp(0, (room - size).max(0));
        out[i + 2] = out[i] + size;
    }
    out
}

fn near(a: Rect, b: Rect, tolerance: i32) -> bool {
    a.into_iter()
        .zip(b)
        .all(|(x, y)| x.abs_diff(y) <= tolerance as u32)
}

struct Process(isize);
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: owned non-null process handle from OpenProcess.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub(crate) fn owner_key(hwnd: isize) -> Option<Owner> {
    identify(hwnd).map(|(key, _)| key)
}

fn identify(hwnd: isize) -> Option<(Owner, Process)> {
    let (mut pid, mut created, mut exit, mut kernel, mut user) =
        (0, [0; 2], [0; 2], [0; 2], [0; 2]);
    // SAFETY: writable out parameters and limited-query handles are valid for the duration.
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, &mut pid);
        if thread == 0 || pid == 0 {
            return None;
        }
        let handle = OpenProcess(0x1000, 0, pid);
        if handle == 0 {
            return None;
        }
        let process = Process(handle);
        if GetProcessTimes(process.0, &mut created, &mut exit, &mut kernel, &mut user) == 0
            || exit != [0, 0]
        {
            return None;
        }
        let class_atom = GetClassLongW(hwnd, -32) as u16;
        if class_atom == 0 {
            return None;
        }
        Some((
            Owner {
                pid,
                thread,
                created,
                class_atom,
            },
            process,
        ))
    }
}

fn class_name(hwnd: isize) -> Option<String> {
    let mut class = [0u16; 256];
    // SAFETY: the buffer belongs to this call. No titles or paths are queried.
    (unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) } > 0)
        .then(|| wide(&class))
}

fn eligible_class(hwnd: isize, cast: bool) -> Option<String> {
    if hwnd == 0 {
        return None;
    }
    let mut cloaked = 0u32;
    // SAFETY: Win32 checks handle validity. A failed DWM query is not evidence of eligibility.
    unsafe {
        let excluded = 0x0800_0000 | 0x80; // WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
        if hwnd == GetDesktopWindow()
            || hwnd == GetShellWindow()
            || (!cast && IsIconic(hwnd) != 0)
            || IsWindowVisible(hwnd) == 0
            || (!cast && GetWindow(hwnd, 4) != 0)
            || GetWindowLongW(hwnd, -20) & excluded != 0
            || GetWindowLongW(hwnd, -16) & 0x4000_0000 != 0
            || DwmGetWindowAttribute(hwnd, 14, (&raw mut cloaked).cast(), 4) < 0
            || cloaked != 0
        {
            return None;
        }
        let class = class_name(hwnd)?;
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) || (!cast && class == "Windows.UI.Core.CoreWindow")
        {
            return None;
        }
        Some(class)
    }
}

fn inspect_with(
    hwnd: isize,
    desktop: &DesktopCheck,
    include_self: bool,
    cast: bool,
) -> Option<Window> {
    let class = eligible_class(hwnd, cast)?;
    let (key, process) = identify(hwnd)?;
    if !include_self && key.pid == std::process::id() {
        return None;
    }
    if !desktop.current(hwnd) {
        return None;
    }
    let mut path = [0u16; 1024];
    let mut n = path.len() as u32;
    let mut rect = [0; 4];
    // SAFETY: use the executable basename as a label, never call GetWindowText.
    let (style, mut maximized) = unsafe {
        if QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut n) == 0
            || GetWindowRect(hwnd, &mut rect) == 0
        {
            return None;
        }
        (GetWindowLongW(hwnd, -16) as u32, IsZoomed(hwnd) != 0)
    };
    // SAFETY: querying the iconic state does not restore the HWND.
    if cast && unsafe { IsIconic(hwnd) } != 0 {
        (rect, maximized) = before_minimize(hwnd)?;
    }
    let (width, height) = dimensions(rect);
    if width < 1 || height < 1 {
        return None;
    }
    let path = wide(&path);
    let app = std::path::Path::new(&path)
        .file_stem()?
        .to_string_lossy()
        .into_owned();
    if cast {
        // SAFETY: read only. An owned WS_EX_APPWINDOW is explicitly represented on the taskbar.
        let (ex, owned) = unsafe { (GetWindowLongW(hwnd, -20) as u32, GetWindow(hwnd, 4) != 0) };
        if !castable_frame(&app, &class, ex, owned)
            || (key.pid != std::process::id() && !ordinary_token(&process))
        {
            return None;
        }
    }
    Some(Window {
        hwnd,
        app,
        rect,
        key,
        resizable: style & 0x0004_0000 != 0,
        maximized,
        drag_restore: None,
    })
}

/// Inspect only an explicitly provided handle. Unlike enumeration this permits
/// the caller's normal test windows, not overlays with WS_EX_TOOLWINDOW.
pub fn inspect(hwnd: isize) -> Option<Window> {
    inspect_with(hwnd, &DesktopCheck::open(), true, false)
}

pub fn windows() -> Vec<Window> {
    enumerate(false)
}

fn enumerate(cast: bool) -> Vec<Window> {
    unsafe extern "system" fn append(hwnd: isize, param: isize) -> i32 {
        // SAFETY: EnumWindows calls synchronously with the vector supplied below.
        unsafe {
            (&mut *(param as *mut Vec<isize>)).push(hwnd);
        }
        1
    }
    let mut handles = Vec::<isize>::new();
    // SAFETY: vector lives through the callback, which only collects handles.
    if unsafe { EnumWindows(append, &mut handles as *mut _ as isize) } == 0 {
        return vec![];
    }
    let desktop = DesktopCheck::open();
    handles
        .into_iter()
        .filter_map(|h| inspect_with(h, &desktop, false, cast))
        .collect()
}

fn castable_frame(app: &str, class: &str, ex: u32, owned: bool) -> bool {
    const EX_APPWINDOW: u32 = 0x0004_0000;
    const EX_SKIP: u32 = 0x0800_0000 | 0x80 | 0x20; // NOACTIVATE, TOOLWINDOW, TRANSPARENT
    ex & EX_SKIP == 0
        && (!owned || ex & EX_APPWINDOW != 0)
        && !matches!(class, "#32768" | "tooltips_class32" | "SysShadow")
        && source_class_allowed(app, class)
}

// An iconic HWND has a placeholder GetWindowRect (typically -32000). Use its
// real restore bounds to label the display without ever showing the window.
fn before_minimize(hwnd: isize) -> Option<(Rect, bool)> {
    let p = placement(hwnd).ok()?;
    // SAFETY: use a live WINDOWPLACEMENT rectangle and an initialized cbSize.
    let mut info: MonitorInfo = unsafe { zeroed() };
    info.cb = size_of::<MonitorInfo>() as u32;
    let screen = unsafe { MonitorFromRect(&p.normal, 2) };
    if screen == 0 || unsafe { GetMonitorInfoW(screen, &mut info) } == 0 {
        return None;
    }
    if p.flags & 2 != 0 {
        return Some((info.work, true));
    }
    let mut rect = p.normal;
    for (i, v) in rect.iter_mut().enumerate() {
        *v = v.checked_add(info.work[i % 2] - info.area[i % 2])?;
    }
    Some((rect, false))
}

/// All presentation modes share this read-only list, including minimized
/// sources. Do not restore, move, focus or capture windows during enumeration.
pub fn presentation_windows() -> Vec<Window> {
    enumerate(true)
}

pub fn inspect_presentable(hwnd: isize) -> Option<Window> {
    inspect_with(hwnd, &DesktopCheck::open(), true, true)
}

/// Compare two snapshots without another Win32 query. Revalidate before acting.
pub fn same_window(a: &Window, b: &Window) -> bool {
    a.hwnd == b.hwnd && a.key == b.key
}

fn same_presentable(w: &Window) -> Result<Window, String> {
    inspect_presentable(w.hwnd)
        .filter(|now| same_window(now, w))
        .ok_or_else(|| "原窗口已关闭、更换或不在当前桌面。".into())
}

pub fn minimized(w: &Window) -> bool {
    // SAFETY: fast reject without performing process and desktop queries on a live frame.
    unsafe { IsIconic(w.hwnd) != 0 && same_presentable(w).is_ok() }
}

enum WindowChange {
    Restore,
    ReturnMinimized,
    DropMinimize,
}

// SW_SHOWNOACTIVATE honors a minimized window's restore-to-maximized flag.
// Writing its placement with show = 4 instead loses that flag for some windows.
fn change_state(w: &Window, action: WindowChange) -> Result<Window, String> {
    let minimize = !matches!(action, WindowChange::Restore);
    let current = same_presentable(w)?;
    let p = placement(w.hwnd)?;
    if matches!(action, WindowChange::DropMinimize)
        && (p.show == 2 || current.maximized != w.maximized || !near(current.rect, w.rect, 2))
    {
        return Err("窗口状态已变化，已取消最小化。".into());
    }
    if (p.show == 2) == minimize {
        return if minimize {
            Ok(current)
        } else {
            Err("原窗口状态已变化，请重新选择。".into())
        };
    }
    // SAFETY: query only. Don't try to change a hung or modal application.
    if unsafe { IsHungAppWindow(w.hwnd) != 0 || IsWindowEnabled(w.hwnd) == 0 } {
        return Err("原窗口暂不可用，请先处理弹窗或等待应用恢复。".into());
    }
    let maximized = if minimize {
        p.show == 3
    } else {
        p.flags & 2 != 0
    };
    request_cast_change(w, minimize)?;
    for _ in 0..48 {
        // SAFETY: allow the async request and any DWM cloaking change to settle.
        if (unsafe { IsIconic(w.hwnd) } != 0) == minimize
            && let Ok(now) = same_presentable(w)
            && now.maximized == maximized
        {
            return Ok(now);
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    // A foreign UI queue may still contain the request. Queue the inverse
    // behind it only if a failed change would leave the wrong visibility.
    match action {
        WindowChange::ReturnMinimized => Err("未能确认窗口已重新最小化。".into()),
        WindowChange::DropMinimize => {
            request_cast_change(w, false).map_err(|e| format!("最小化超时，无法还原。{e}"))?;
            Err("最小化超时，已请求还原窗口。".into())
        }
        WindowChange::Restore => {
            request_cast_change(w, true).map_err(|e| format!("还原超时，无法撤销。{e}"))?;
            Err("还原超时，已请求重新最小化，请等待应用恢复。".into())
        }
    }
}

fn request_cast_change(w: &Window, minimize: bool) -> Result<(), String> {
    let command = if minimize { 7 } else { 4 }; // SW_SHOWMINNOACTIVE / SW_SHOWNOACTIVATE
    if !same_instance(w) || !DesktopCheck::open().current(w.hwnd) {
        return Err("原窗口已关闭或更换。".into());
    }
    // SAFETY: same identity on the current desktop. Never block on a foreign
    // UI thread. ShowWindow returns the previous visibility, not success.
    unsafe {
        if w.key.thread == GetCurrentThreadId() {
            ShowWindow(w.hwnd, command);
        } else if ShowWindowAsync(w.hwnd, command) == 0 {
            return Err(os_error("切换原窗口状态"));
        }
    }
    Ok(())
}

pub fn restore_for_cast(w: &Window) -> Result<Window, String> {
    change_state(w, WindowChange::Restore)
}

pub fn minimize_after_cast(w: &Window) -> Result<(), String> {
    change_state(w, WindowChange::ReturnMinimized).map(|_| ())
}

/// Check process lifetime as well as HWND, thread, class, visibility and current desktop.
pub fn valid(w: &Window) -> bool {
    eligible_class(w.hwnd, false).is_some()
        && identify(w.hwnd).is_some_and(|(owner, _)| owner == w.key)
        && DesktopCheck::open().current(w.hwnd)
}

fn fresh(w: &Window) -> Result<Window, String> {
    inspect(w.hwnd)
        .filter(|current| current.key == w.key)
        .ok_or_else(|| "窗口已关闭、最小化或不在当前桌面，请重新选择。".into())
}

fn placement(hwnd: isize) -> Result<Placement, String> {
    let mut p = Placement {
        length: size_of::<Placement>() as u32,
        flags: 0,
        show: 0,
        min: [0; 2],
        max: [0; 2],
        normal: [0; 4],
    };
    // SAFETY: length matches the Win32 WINDOWPLACEMENT layout.
    if unsafe { GetWindowPlacement(hwnd, &mut p) } == 0 {
        Err("无法读取原窗口位置。".into())
    } else {
        Ok(p)
    }
}

fn os_error(action: &str) -> String {
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(5) {
        return "权限不足，无法移动这个窗口。".into();
    }
    format!("{action}失败（{err}）。")
}

fn apply(w: &Window, to: &Screen, rect: Rect, zoom: bool) -> Result<Window, String> {
    let (width, height) = dimensions(rect);
    if width <= 0 || height <= 0 || overlap(rect, to.work) == 0 {
        return Err("目标位置不可用。".into());
    }
    if !valid(w) {
        return Err("窗口已失效，已停止移动。".into());
    }
    // Avoid waiting synchronously on the foreign UI thread. SetWindowPlacement
    // expects workspace pixels whereas SetWindowPos expects desktop pixels.
    if w.maximized || zoom {
        let p = Placement {
            length: size_of::<Placement>() as u32,
            flags: 0x0004,                  // WPF_ASYNCWINDOWPLACEMENT
            show: if zoom { 3 } else { 4 }, // SW_SHOWMAXIMIZED / SW_SHOWNOACTIVATE
            min: [-1, -1],
            max: [-1, -1],
            normal: to.to_workspace(rect),
        };
        // SAFETY: bounds and identity checked above. API copies the placement.
        let old = placement(w.hwnd)?;
        if unsafe { SetWindowPlacement(w.hwnd, &p) } == 0 {
            return Err(os_error("设置位置"));
        }
        // Updating the restore rect alone leaves an already maximized window on
        // its old display. Move the maximized frame separately without restoring it.
        if w.maximized && zoom {
            let flags = 0x4000 | 0x0004 | 0x0010 | 0x0200 | 1;
            // SAFETY: coordinates are physical. NOSIZE lets Windows fit the new display.
            if unsafe { SetWindowPos(w.hwnd, 0, to.work[0], to.work[1], 0, 0, flags) } == 0 {
                let error = os_error("移动最大化窗口");
                if valid(w) {
                    let mut back = old;
                    back.flags |= 4;
                    // SAFETY: only try a bounded rollback for the same live window.
                    if unsafe { SetWindowPlacement(w.hwnd, &back) } == 0 {
                        return Err(format!("{error}还原位置也未能恢复。"));
                    }
                }
                return Err(error);
            }
        }
    } else {
        let flags = 0x4000 | 0x0004 | 0x0010 | 0x0200 | u32::from(!w.resizable); // ASYNCWINDOWPOS | NOZORDER | NOACTIVATE | NOOWNERZORDER
        // SAFETY: no pointers are passed. A nonzero return only means the request was accepted.
        if unsafe { SetWindowPos(w.hwnd, 0, rect[0], rect[1], width, height, flags) } == 0 {
            return Err(os_error("移动窗口"));
        }
    }

    await_placement(w, to, rect, zoom)
}

// PMv2 clients can accept WM_DPICHANGED's suggested rectangle even when
// SetWindowPos already supplied physical pixels. Correct that exact second
// scale once, never an arbitrary resize or a delayed/ignored initial move.
fn await_placement(w: &Window, to: &Screen, rect: Rect, zoom: bool) -> Result<Window, String> {
    let mut previous = None;
    let mut stable = 0;
    let mut corrected = false;
    let mut reached_screen = false;
    let mut samples = 0;
    while samples < 40 {
        samples += 1;
        if samples > 1 {
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let mut observed = [0; 4];
        // SAFETY: writable physical RECT. Recheck identity before using
        // this observation for a follow-up or returning success.
        if unsafe { GetWindowRect(w.hwnd, &mut observed) } == 0 {
            return Err("窗口已关闭。".into());
        }
        if previous != Some(observed) {
            previous = Some(observed);
            stable = 1;
            continue;
        }
        stable += 1;
        if stable < 3
            || overlap(observed, to.area) == 0
            || (!zoom && (observed[1] < to.area[1] - 16 || observed[1] >= to.work[3]))
        {
            continue;
        }
        let exact = zoom || near(observed, rect, 2);
        if !exact && stable != 4 && samples != 40 {
            continue;
        }
        let current = fresh(w)?;
        if current.rect != observed || current.maximized != zoom {
            continue;
        }
        let list = screens();
        if unique(&to.id, &list) != Some(to) {
            return Err("目标屏工作区已变化，请重新投放。".into());
        }
        if monitor(&current, &list).is_none_or(|i| list[i].id != to.id) {
            continue;
        }
        reached_screen = true;
        if exact {
            return Ok(current);
        }
        let on_anchor = observed[0].abs_diff(rect[0]) <= 24 && observed[1].abs_diff(rect[1]) <= 24;
        if !corrected
            && !zoom
            && w.resizable
            && w.rect != observed
            && on_anchor
            && let Some(source) = monitor(w, &list).map(|i| &list[i])
            && dpi_resized(rect, observed, source.dpi(), to.dpi())
        {
            // Do not race an application/user move during monitor enumeration.
            let live = fresh(&current)?;
            if live.rect != observed || live.maximized {
                continue;
            }
            position_frame(&live, rect)?;
            corrected = true;
            previous = None;
            samples = 0;
            continue;
        }
        if near(observed, rect, 24) || (!w.resizable && on_anchor) {
            return Ok(current);
        }
    }
    Err(if reached_screen {
        "应用调整了窗口大小，未能按布局放置。"
    } else {
        "窗口未到达目标屏，请检查应用状态。"
    }
    .into())
}

fn live_destination<'a>(selected: &Screen, list: &'a [Screen]) -> Result<&'a Screen, String> {
    let to = unique(&selected.id, list)
        .filter(|live| live.same_output(selected))
        .ok_or("目标屏已断开或布局已变，请重新选屏。")?;
    let [l, t, r, b] = to.work;
    let [x, y, u, v] = to.area;
    if l >= r || t >= b || l < x || t < y || r > u || b > v {
        return Err("目标屏工作区暂不可用，请稍后重试。".into());
    }
    Ok(to)
}

pub fn send(w: &Window, to: &Screen, layout: u8) -> Result<Undo, String> {
    if layout == 4 {
        // Minimize only after a verified move, using the same undo contract as drag-and-drop.
        return transfer_window(w, to, w, Transfer::Drop(4));
    }
    if layout > 3 {
        return Err("未知布局。".into());
    }
    let list = screens();
    let to = live_destination(to, &list)?;
    let w = fresh(w)?;
    let original = monitor(&w, &list).map(|i| list[i].clone());
    let from = original
        .as_ref()
        .or_else(|| list.iter().find(|m| m.primary))
        .ok_or("无法确认来源屏。")?;
    let before = placement(w.hwnd)?;
    let normal = if w.maximized {
        from.to_desktop(before.normal)
    } else {
        w.rect
    };
    let dpi = from.dpi();
    let dest = if w.resizable && layout >= 2 {
        to.half(layout == 3)
    } else {
        translate(
            normal,
            from.work,
            to.work,
            to.dpi() as f64 / dpi as f64,
            w.resizable,
        )
    };
    let zoom = w.resizable && (layout == 1 || (layout == 0 && w.maximized));
    let after = apply(&w, to, dest, zoom)?;
    Ok(Undo {
        before,
        original,
        dpi,
        after,
        projected: None,
        transfer: None,
    })
}

pub(crate) fn drag_restore_rect(hwnd: isize) -> Option<Rect> {
    let p = placement(hwnd).ok()?;
    (p.show == 3).then_some(p.normal)
}

fn drag_style(style: u32) -> [bool; 3] {
    const THICKFRAME: u32 = 0x0004_0000;
    const MAXIMIZEBOX: u32 = 0x0001_0000;
    const MINIMIZEBOX: u32 = 0x0002_0000;
    let resizable = style & THICKFRAME != 0;
    [
        resizable && style & MAXIMIZEBOX != 0,
        resizable,
        style & MINIMIZEBOX != 0,
    ]
}

fn drag_capabilities(w: &Window) -> Result<[bool; 3], String> {
    let (owner, process) = identify(w.hwnd).ok_or("无法确认窗口身份。")?;
    if owner != w.key || (owner.pid != std::process::id() && !ordinary_token(&process)) {
        return Err("窗口已更换或权限不足，未投放。".into());
    }
    // SAFETY: read-only, on the same window and process instance. Never
    // ask a possibly hung foreign thread to process a synchronous message.
    unsafe {
        if IsHungAppWindow(w.hwnd) != 0 || IsWindowEnabled(w.hwnd) == 0 || IsIconic(w.hwnd) != 0 {
            return Err("窗口暂不可用，请先处理弹窗或等待应用恢复。".into());
        }
        Ok(drag_style(GetWindowLongW(w.hwnd, -16) as u32))
    }
}

pub(crate) fn drag_support(w: &Window) -> [bool; 3] {
    drag_capabilities(w).unwrap_or([false; 3])
}

// Windows includes invisible resize margins in GetWindowRect. Measure those
// on the destination once so adjacent halves meet even across different DPIs.
fn drag_tile(w: &Window, to: &Screen, half: Rect) -> Result<Window, String> {
    let moved = apply(w, to, half, false)?;
    // GetWindowRect can precede the DWM frame on a mixed-DPI move. Only
    // sample again, never post another move to chase the stale boundary.
    let (moved, visible) = match visible_frame(&moved) {
        Some(visible) => (moved, visible),
        None => settled(w, half).map_err(|_| "未能确认窗口边界。")?,
    };
    if near(visible, half, 1) {
        return Ok(moved);
    }
    let adjusted = calibrate(half, moved.rect, visible).ok_or("无法计算分屏位置。")?;
    if moved.maximized
        || !near(moved.rect, half, 24)
        || !valid(&moved)
        || unique(&to.id, &screens()) != Some(to)
    {
        return Err("窗口或屏幕已变化。".into());
    }
    position_frame(&moved, adjusted)?;
    let (tiled, actual) = settled(&moved, adjusted).map_err(|_| "未能确认分屏位置。")?;
    if !near(actual, half, 3) {
        return Err("应用限制了窗口大小，无法分屏。".into());
    }
    Ok(tiled)
}

pub(crate) fn drag_position(w: &Window, from: &Screen, to: &Screen, list: &[Screen]) -> bool {
    from.id != to.id
        && overlap(w.rect, from.area) > 0
        && monitor(w, list).is_some_and(|i| {
            let id = &list[i].id;
            id == &from.id || id == &to.id
        })
}

/// A loan keeps the near half on the receiver even in portrait orientation.
/// Fixed frames retain their size and always keep the title bar accessible.
fn borrow_rect(from: &Screen, to: &Screen, normal: Rect, resizable: bool, layout: u8) -> Rect {
    let right = from.area[2] > to.area[0];
    let [left, top, end, bottom] = to.work;
    let (width, height) = dimensions(to.work);
    if resizable {
        if layout == 0 {
            return to.half(right);
        }
        let (dx, dy) = (width / 10, height / 10);
        return [left + dx, top + dy, end - dx, bottom - dy];
    }
    let (w, h) = dimensions(normal);
    let spare = (width - w).max(0);
    let x = left
        + match layout {
            0 if right => spare,
            0 => 0,
            _ => spare / 2,
        };
    let y = top + (height - h).max(0) / 2;
    [x, y, x + w, y + h]
}

pub(crate) fn borrow(w: &Window, to: &Screen, layout: u8) -> Result<Undo, String> {
    transfer_window(w, to, w, Transfer::Borrow(layout))
}

/// The drag's initial rectangle is the user's original layout. At button-up
/// Windows has already translated the window and may have unmaximized it.
/// Keep that later snapshot solely for validating and performing the move.
pub(crate) fn drag_send(
    w: &Window,
    to: &Screen,
    layout: u8,
    origin: &Window,
) -> Result<Undo, String> {
    transfer_window(w, to, origin, Transfer::Drop(layout))
}

fn transfer_window(
    w: &Window,
    to: &Screen,
    origin: &Window,
    transfer: Transfer,
) -> Result<Undo, String> {
    use Transfer::{Borrow, Drop};
    let current = fresh(w)?;
    if !same_window(origin, &current)
        || !near(current.rect, w.rect, 2)
        || current.maximized != w.maximized
    {
        return Err("窗口已变化，未投放。".into());
    }
    let [maximize, split, minimize] = drag_capabilities(&current)?;
    let was_max = origin.drag_maximized();
    let supported = match transfer {
        Drop(0) | Borrow(0 | 1) => !was_max || maximize,
        Drop(1) | Borrow(2) => maximize,
        Drop(2 | 3) => split,
        Drop(4) => minimize && (!was_max || maximize),
        _ => false,
    };
    if !supported {
        return Err("此窗口不支持所选布局。".into());
    }
    let list = screens();
    let from = monitor(origin, &list)
        .and_then(|i| unique(&list[i].id, &list))
        .ok_or("无法确认原屏，未投放。")?;
    let to = live_destination(to, &list)?;
    if from.id == to.id {
        return Err("请选择另一块屏幕。".into());
    }
    // Dragging a wide window can change its majority monitor before
    // release. It must still intersect the original screen and may
    // straddle the chosen destination, never an unrelated third screen.
    if !drag_position(&current, from, to, &list) {
        return Err("窗口已离开操作屏，请重新拖动。".into());
    }
    let mut before = placement(current.hwnd)?;
    if before.show != if current.maximized { 3 } else { 1 } {
        return Err("窗口正在切换状态，未投放。".into());
    }
    before.show = if was_max { 3 } else { 1 };
    before.normal = if was_max {
        origin
            .drag_restore
            .or_else(|| drag_restore_rect(current.hwnd))
            .ok_or("缺少最大化前的位置，未投放。")?
    } else {
        from.to_workspace(origin.rect)
    };
    let dpi = from.dpi();
    let mut undo = Undo {
        before,
        original: Some(from.clone()),
        dpi,
        after: current.clone(),
        projected: None,
        transfer: None,
    };
    let result = (|| {
        let normal = from.to_desktop(before.normal);
        let mut landed = match transfer {
            Borrow(layout @ (0 | 1)) => {
                let dest = borrow_rect(from, to, normal, current.resizable, layout);
                if layout == 0 && current.resizable {
                    drag_tile(&current, to, dest)?
                } else {
                    apply(&current, to, dest, false)?
                }
            }
            Drop(layout @ (2 | 3)) => drag_tile(&current, to, to.drag_half(layout == 3))?,
            _ => {
                let dest = translate(
                    normal,
                    from.work,
                    to.work,
                    to.dpi() as f64 / dpi as f64,
                    current.resizable,
                );
                apply(
                    &current,
                    to,
                    dest,
                    matches!(transfer, Drop(1) | Borrow(2)) || was_max,
                )?
            }
        };
        if transfer == Drop(4) {
            // Minimize only after the move has been read back. An iconic
            // HWND has placeholder geometry, so check the *restore* screen.
            let expected = landed.maximized;
            landed = change_state(&landed, WindowChange::DropMinimize)?;
            if landed.maximized != expected {
                return Err("应用更改了窗口的还原状态。".into());
            }
        }
        let screens = screens();
        if unique(&to.id, &screens) != Some(to)
            || monitor(&landed, &screens).is_none_or(|i| screens[i].id != to.id)
        {
            return Err("未能确认目标屏上的窗口位置。".into());
        }
        Ok(landed)
    })();
    match result {
        Ok(landed) => {
            undo.after = landed;
            undo.transfer = Some(transfer);
            Ok(undo)
        }
        Err(reason) => {
            // A late application constraint can reject the requested size
            // *after* moving. Compensate once, only for the original HWND.
            let hidden = transfer == Drop(4) && minimized(&current);
            undo.transfer = hidden.then_some(transfer);
            if (hidden || changed(&undo))
                && same_instance(&current)
                && let Err(back) = restore(&undo)
            {
                return Err(format!("{reason}回退未确认。{back}"));
            }
            Err(reason)
        }
    }
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: isize, access: u32, token: *mut isize) -> i32;
    fn GetTokenInformation(
        token: isize,
        kind: u32,
        data: *mut c_void,
        bytes: u32,
        used: *mut u32,
    ) -> i32;
    fn GetSidSubAuthorityCount(sid: *const c_void) -> *const u8;
    fn GetSidSubAuthority(sid: *const c_void, index: u32) -> *const u32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn IsHungAppWindow(h: isize) -> i32;
    fn IsWindowEnabled(h: isize) -> i32;
}

/// Identity only, including process creation time. This also works when the
/// source is minimized or otherwise ineligible for a new presentation.
pub fn same_instance(w: &Window) -> bool {
    identify(w.hwnd).is_some_and(|(owner, _)| owner == w.key)
}

fn ordinary_token(process: &Process) -> bool {
    let mut raw = 0;
    // SAFETY: TOKEN_QUERY grants no mutation rights. Process is also an
    // owning CloseHandle wrapper for token handles.
    if unsafe { OpenProcessToken(process.0, 8, &mut raw) } == 0 {
        return false;
    }
    let token = Process(raw);
    let mut used = 0;
    let mut label = [0usize; 16];
    // SAFETY: TokenIntegrityLevel returns TOKEN_MANDATORY_LABEL, whose first
    // field points to an integrity SID in this aligned, live output buffer.
    unsafe {
        if GetTokenInformation(
            token.0,
            25,
            label.as_mut_ptr().cast(),
            size_of_val(&label) as u32,
            &mut used,
        ) == 0
            || label[0] == 0
        {
            return false;
        }
        let sid = label[0] as *const c_void;
        let count = *GetSidSubAuthorityCount(sid);
        if count == 0 || *GetSidSubAuthority(sid, u32::from(count - 1)) > 0x2000 {
            return false;
        }
        for class in [20, 26] {
            // TokenElevation and TokenUIAccess
            let mut value = 0u32;
            if GetTokenInformation(token.0, class, (&raw mut value).cast(), 4, &mut used) == 0
                || value != 0
            {
                return false;
            }
        }
    }
    true
}

fn project_style(style: u32, extended: u32) -> bool {
    const CAPTION: u32 = 0x00c0_0000;
    const THICKFRAME: u32 = 0x0004_0000;
    const MAXIMIZEBOX: u32 = 0x0001_0000;
    const EX_APPWINDOW: u32 = 0x0004_0000;
    // Some resizable main windows draw the entire title bar themselves.
    // fresh() already requires an unowned top-level window on this desktop.
    let main_frame =
        style & CAPTION == CAPTION || (extended & EX_APPWINDOW != 0 && style & MAXIMIZEBOX != 0);
    let excluded = 0x0800_0000 | 0x80 | 0x20 | 8; // NOACTIVATE, TOOLWINDOW, TRANSPARENT, TOPMOST
    main_frame && style & THICKFRAME != 0 && style & 0xc800_0000 == 0 && extended & excluded == 0
}

pub(crate) fn visible_frame(w: &Window) -> Option<Rect> {
    visible_at(w.hwnd, w.rect)
}

fn visible_at(hwnd: isize, outer: Rect) -> Option<Rect> {
    let mut frame = [0; 4];
    // SAFETY: DWMWA_EXTENDED_FRAME_BOUNDS returns a physical RECT.
    let hr = unsafe {
        DwmGetWindowAttribute(hwnd, 9, (&raw mut frame).cast(), size_of::<Rect>() as u32)
    };
    (hr >= 0 && inside_screen(outer, frame) && near(outer, frame, 96)).then_some(frame)
}

pub fn browser_name(app: &str) -> Option<&'static str> {
    Some(match app.to_ascii_lowercase().as_str() {
        "msedge" => "Microsoft Edge 浏览器",
        "chrome" => "Google Chrome 浏览器",
        "firefox" => "Firefox 浏览器",
        "brave" => "Brave 浏览器",
        "opera" => "Opera 浏览器",
        "vivaldi" => "Vivaldi 浏览器",
        "360se" => "360 安全浏览器",
        "360chrome" | "360chromex" => "360 极速浏览器",
        "qqbrowser" => "QQ 浏览器",
        "sogouexplorer" => "搜狗浏览器",
        "arc" => "Arc 浏览器",
        "chromium" => "Chromium 浏览器",
        _ => return None,
    })
}

pub fn source_name(w: &Window) -> &str {
    if w.app.eq_ignore_ascii_case("explorer")
        && class_name(w.hwnd).as_deref() == Some("CabinetWClass")
    {
        "文件资源管理器"
    } else {
        browser_name(&w.app).unwrap_or(&w.app)
    }
}

fn source_class_allowed(app: &str, class: &str) -> bool {
    match app.to_ascii_lowercase().as_str() {
        // explorer.exe also hosts the shell. Allow only the folder frame.
        "explorer" => class == "CabinetWClass",
        "dwm"
        | "winlogon"
        | "logonui"
        | "shellexperiencehost"
        | "startmenuexperiencehost"
        | "searchhost"
        | "searchui"
        | "textinputhost"
        | "credentialuibroker"
        | "consent"
        | "taskmgr"
        | "systemsettings" => false,
        _ => true,
    }
}

fn allowed(w: &Window, destination: Destination) -> Result<(), &'static str> {
    let class = class_name(w.hwnd).ok_or("窗口已变化，请刷新后重新选择。")?;
    if !source_class_allowed(&w.app, &class) {
        return Err("系统界面不能投屏，请选择普通应用或文件夹窗口。");
    }
    let (owner, process) = identify(w.hwnd).ok_or("无法核实窗口身份，请刷新后重选。")?;
    if owner != w.key {
        return Err("原窗口已经关闭或更换，请刷新后重选。");
    }
    if owner.pid != std::process::id() && !ordinary_token(&process) {
        return Err("无法确认普通权限，请选择非管理员运行的窗口。");
    }
    // SAFETY: query only. fresh() additionally checks the current desktop,
    // visibility, ownership, shell handles and window identity.
    unsafe {
        if IsWindowEnabled(w.hwnd) == 0 {
            return Err("窗口暂不可用，请先处理它的对话框。");
        }
        if IsHungAppWindow(w.hwnd) != 0 {
            return Err("窗口未响应，请等待它恢复。");
        }
        let ex = GetWindowLongW(w.hwnd, -20) as u32;
        if ex & 8 != 0 {
            return Err("这个窗口已置顶，请先取消置顶。");
        }
        if !w.resizable {
            return Err(match destination {
                Destination::Audience => "窗口大小固定，无法铺满大屏，可用「同步整窗」。",
                Destination::Operator => "窗口大小固定，请取消智能匹配后再投屏。",
            });
        }
        if !project_style(GetWindowLongW(w.hwnd, -16) as u32, ex) {
            return Err(match destination {
                Destination::Audience => "窗口样式不支持移至大屏，可用「同步整窗」。",
                Destination::Operator => "窗口样式不支持智能匹配，请取消勾选后再投屏。",
            });
        }
    }
    Ok(())
}

pub fn check_projectable(w: &Window) -> Result<Window, String> {
    let current = fresh(w)?;
    allowed(&current, Destination::Audience)?;
    visible_frame(&current).ok_or("暂时无法获取窗口边界，请等窗口稳定后重试。")?;
    Ok(current)
}

#[cfg(test)]
fn projectable(w: &Window) -> bool {
    check_projectable(w).is_ok()
}

fn inside_screen(screen: Rect, area: Rect) -> bool {
    area[0] >= screen[0]
        && area[1] >= screen[1]
        && area[2] <= screen[2]
        && area[3] <= screen[3]
        && area[0] < area[2]
        && area[1] < area[3]
}

fn calibrate(area: Rect, outer: Rect, visible: Rect) -> Option<Rect> {
    let mut requested = area;
    for i in 0..4 {
        requested[i] = area[i].checked_add(outer[i].checked_sub(visible[i])?)?;
    }
    Some(requested)
}

fn position_frame(w: &Window, rect: Rect) -> Result<(), String> {
    let (width, height) = dimensions(rect);
    if width <= 0 || height <= 0 || !same_instance(w) {
        return Err("窗口已失效或位置不可用。".into());
    }
    // Preserve maximized state and its underlying restore rectangle. Never
    // set the foreground, change Z order or wait on the foreign UI thread.
    let flags = 0x4000 | 0x0004 | 0x0010 | 0x0200;
    // SAFETY: no pointers cross processes; owner is rechecked on readback.
    if unsafe { SetWindowPos(w.hwnd, 0, rect[0], rect[1], width, height, flags) } == 0 {
        return Err(os_error("调整窗口位置"));
    }
    Ok(())
}

fn settled(w: &Window, requested: Rect) -> Result<(Window, Rect), String> {
    let mut previous = None;
    let mut stable = None;
    for _ in 0..42 {
        std::thread::sleep(std::time::Duration::from_millis(8));
        let mut rect = [0; 4];
        // SAFETY: writable RECT, the readback is matched to the original
        // process and current desktop again via fresh().
        if unsafe { GetWindowRect(w.hwnd, &mut rect) } == 0 {
            break;
        }
        if previous == Some(rect) && (rect != w.rect || near(rect, requested, 2)) {
            // DWM may still report the old frame for a few samples after
            // a DPI transition. Wait within the same deadline, without
            // issuing another move against the stale resize borders.
            let current = fresh(w)?;
            if current.rect == rect
                && let Some(frame) = visible_frame(&current)
            {
                if stable == Some((rect, frame)) {
                    return Ok((current, frame));
                }
                stable = Some((rect, frame));
            }
        }
        previous = Some(rect);
    }
    Err(if previous == Some(w.rect) {
        "应用未按请求移动，请检查窗口状态后重试。"
    } else {
        "窗口仍在调整大小，请稍后重新预览。"
    }
    .into())
}

// A maximized frame restricted to rcWork and a one-pixel mismatch after
// a DPI change both cause scaling or padding. Recalibrate either one.
fn fills_target(requested: Rect, actual: Rect) -> bool {
    requested == actual
}

fn target_present(to: &Screen, list: &[Screen]) -> bool {
    // A taskbar change affects rcWork, not the full-screen output coordinates.
    unique(&to.id, list).is_some_and(|current| current.area == to.area)
}

/// Size the visible frame in physical pixels. The invisible sizing border
/// may extend outside rcWork but the content and title bar must fit inside.
pub(crate) fn sync_area(primary: &Screen, (width, height): (i32, i32)) -> Option<Rect> {
    let (available_w, available_h) = dimensions(primary.work);
    if !primary.primary
        || !inside_screen(primary.area, primary.work)
        || !(1..=available_w).contains(&width)
        || !(1..=available_h).contains(&height)
    {
        return None;
    }
    let x = primary.work[0] + (available_w - width) / 2;
    let y = primary.work[1] + (available_h - height) / 2;
    Some([x, y, x + width, y + height])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Audience,
    Operator,
}

impl Destination {
    fn valid(self, to: &Screen, list: &[Screen]) -> bool {
        match self {
            Self::Audience => target_present(to, list),
            Self::Operator => to.primary && unique(&to.id, list) == Some(to),
        }
    }
}

fn prepare_sync(w: &Window, primary: &Screen, size: (i32, i32)) -> Result<(Undo, Rect), String> {
    let area = sync_area(primary, size).ok_or("主屏工作区放不下匹配尺寸，请取消智能匹配。")?;
    let undo = frame_snapshot(w, primary, area, Destination::Operator)?;
    Ok((undo, area))
}

/// Snapshot only. A recovery process can take the same snapshot before
/// the owner changes the frame. Never use a window title as an identifier.
pub(crate) fn sync_snapshot(
    w: &Window,
    primary: &Screen,
    size: (i32, i32),
) -> Result<Undo, String> {
    prepare_sync(w, primary, size).map(|(undo, _)| undo)
}

pub(crate) fn fit_for_sync(w: &Window, primary: &Screen, size: (i32, i32)) -> Result<Undo, String> {
    let (undo, area) = prepare_sync(w, primary, size)?;
    fit_frame(undo, primary, area, Destination::Operator)
}

/// Set only the source frame. The presentation owner manages its backdrop,
/// topmost state and whether a destination may be used.
pub fn project(w: &Window, to: &Screen, area: Rect) -> Result<Undo, String> {
    let undo = frame_snapshot(w, to, area, Destination::Audience)?;
    fit_frame(undo, to, area, Destination::Audience)
}

fn frame_snapshot(
    w: &Window,
    to: &Screen,
    area: Rect,
    destination: Destination,
) -> Result<Undo, String> {
    let list = screens();
    if !destination.valid(to, &list) || !inside_screen(to.area, area) {
        return Err("演示区域超出目标屏或目标屏已变化。".into());
    }
    let w = fresh(w)?;
    allowed(&w, destination)?;
    let source = monitor(&w, &list)
        .and_then(|i| unique(&list[i].id, &list))
        .ok_or("无法确认原屏，未移动窗口。")?;
    let before = placement(w.hwnd)?;
    if before.show != if w.maximized { 3 } else { 1 } {
        return Err("窗口状态正在变化，请稍后重试。".into());
    }
    let frame = visible_frame(&w).ok_or("无法核实窗口可见边界。")?;
    let normalize = w.maximized && (destination == Destination::Operator || area == to.area);
    Ok(Undo {
        before,
        original: Some(source.clone()),
        dpi: source.dpi(),
        after: w.clone(),
        transfer: None,
        projected: Some(Projection {
            outer: w.rect,
            visible: frame,
            normalized: normalize,
        }),
    })
}

fn fit_frame(
    mut undo: Undo,
    to: &Screen,
    area: Rect,
    destination: Destination,
) -> Result<Undo, String> {
    let w = &undo.after;
    let before = undo.before;
    let plan = undo.projected.ok_or("缺少窗口几何记录。")?;
    let normalize = plan.normalized;
    let mut frame = plan.visible;
    let mut current = w.clone();
    let mut moved = false;
    let result = (|| {
        // Invisible resize borders change on DPI transitions. Measure again
        // on the destination instead of scaling the requested content area.
        for attempt in 0..3 {
            let rect = calibrate(area, current.rect, frame).ok_or("演示坐标超出范围。")?;
            if normalize && attempt == 0 {
                // Move and unzoom under the opaque guard in a single request.
                // SetWindowPlacement uses workspace coordinates, unlike DWM.
                let normal = Placement {
                    flags: 4, // WPF_ASYNCWINDOWPLACEMENT
                    show: 4,  // SW_SHOWNOACTIVATE
                    normal: to.to_workspace(rect),
                    ..before
                };
                if !valid(&current) {
                    return Err("原窗口已关闭或更换。".into());
                }
                // SAFETY: copy the placement only to the verified original window.
                if unsafe { SetWindowPlacement(current.hwnd, &normal) } == 0 {
                    return Err(os_error("调整最大化窗口"));
                }
            } else {
                position_frame(&current, rect)?;
            }
            moved = true;
            (current, frame) = settled(&current, rect)?;
            allowed(&current, destination)?;
            if current.maximized != (w.maximized && !normalize) {
                return Err("演示前窗口状态已变化。".into());
            }
            if fills_target(area, frame) {
                let now = screens();
                if !destination.valid(to, &now)
                    || monitor(&current, &now).is_none_or(|i| now[i].id != to.id)
                {
                    return Err("目标屏已变化。".into());
                }
                // Only the remote projection needs to rise above its
                // peers. A local mirror must leave the user's Z order alone.
                if destination == Destination::Operator {
                    return Ok(current);
                }
                // HWND_TOP places an ordinary window above its peers, still
                // behind the topmost presentation layers. Only raise a verified
                // source, leaving rejected attempts in their previous Z order.
                if !same_instance(&current) {
                    return Err("原窗口已关闭。".into());
                }
                let flags = 0x4000 | 0x0200 | 0x0010 | 0x0002 | 0x0001;
                // SAFETY: asynchronous, no activation, no move/size or owner change.
                if unsafe { SetWindowPos(current.hwnd, 0, 0, 0, 0, 0, flags) } == 0 {
                    return Err(os_error("调整演示窗口顺序"));
                }
                return Ok(current);
            }
        }
        Err(match destination {
            Destination::Audience => "应用限制了窗口大小，无法铺满大屏，可用「同步整窗」。",
            Destination::Operator => "应用限制了窗口尺寸，请取消智能匹配后再投屏。",
        }
        .to_owned())
    })();
    match result {
        Ok(after) => {
            undo.after = after;
            Ok(undo)
        }
        Err(reason) => {
            if moved
                && same_instance(w)
                && let Err(back) = unproject(&undo)
            {
                return Err(format!("{reason}回退未确认，请核对窗口位置。{back}"));
            }
            Err(reason)
        }
    }
}

/// Check identity independently of visibility. A minimized source still needs
/// to be restored, whereas a recycled HWND must never be manipulated.
pub fn is_original_owner(u: &Undo) -> bool {
    same_instance(&u.after)
}

fn projection_origin<'a>(
    u: &'a Undo,
    list: &'a [Screen],
) -> Result<(Projection, &'a Screen, &'a Screen), String> {
    let frame = u.projected.ok_or("这不是演示位置记录。")?;
    let original = u.original.as_ref().ok_or("缺少原屏记录。")?;
    let to = unique(&original.id, list).ok_or("原屏未连接或无法唯一识别，已保留位置记录。")?;
    Ok((frame, original, to))
}

/// Initial physical bounds of the local view. Rebind only to the same display
/// interface, even if display ordering or the desktop origin has changed.
pub fn origin_rect(u: &Undo) -> Result<Rect, String> {
    if !is_original_owner(u) {
        return Err("原窗口已关闭。".into());
    }
    let list = screens();
    let (frame, original, to) = projection_origin(u, &list)?;
    if u.before.show == 3 {
        return Ok(to.work);
    }
    let dpi = to.dpi();
    if original.work == to.work && original.area == to.area && u.dpi == dpi {
        return Ok(frame.visible);
    }
    Ok(translate(
        frame.visible,
        original.work,
        to.work,
        dpi as f64 / u.dpi as f64,
        true,
    ))
}

// A per-monitor aware app can apply WM_DPICHANGED after the requested move,
// rescaling the already physical dimensions again. Do not undo arbitrary
// resizes or user moves. Only correct the known second scale at the same origin.
fn dpi_resized(target: Rect, actual: Rect, from: u32, to: u32) -> bool {
    if from == 0 || to == 0 || from == to || near(target, actual, 2) {
        return false;
    }
    let [x, y, _, _] = target;
    let (w, h) = dimensions(target);
    let scale = |n: i32| (f64::from(n) * f64::from(to) / f64::from(from)).round() as i32;
    near(
        [x, y, x.saturating_add(scale(w)), y.saturating_add(scale(h))],
        actual,
        3,
    )
}

/// Return a presentation without activating it. A user-minimized source
/// stays minimized, with its next restore position and maximize flag repaired.
pub fn unproject(u: &Undo) -> Result<(), String> {
    let w = &u.after;
    let list = screens();
    let (
        Projection {
            outer, normalized, ..
        },
        original,
        to,
    ) = projection_origin(u, &list)?;
    if !same_instance(w) || !DesktopCheck::open().current(w.hwnd) {
        return Err("原窗口已关闭或不在当前桌面。".into());
    }
    let same = original.work == to.work && original.area == to.area && u.dpi == to.dpi();
    let mut back = u.before;
    let was_max = back.show == 3;
    let mut target = outer;
    if !same {
        let normal = translate(
            original.to_desktop(back.normal),
            original.work,
            to.work,
            to.dpi() as f64 / u.dpi as f64,
            true,
        );
        back.normal = to.to_workspace(normal);
        target = if was_max {
            calibrate(to.work, outer, original.work).ok_or("无法还原原屏坐标。")?
        } else {
            normal
        };
    }
    let now = placement(w.hwnd)?;
    let minimized = now.show == 2;
    // A user can manually restore a maximized source during projection.
    // Returning it to its original normal bounds is safe. Forcing a maximize
    // here would steal foreground activation.
    let restore_max = normalized && was_max && now.show == 1;
    let manually_unzoomed = !normalized && was_max && now.show == 1;
    if manually_unzoomed {
        target = to.to_desktop(back.normal);
    }
    let reset_state = was_max != (now.show == 3);
    if minimized || reset_state || (was_max && !near(now.normal, back.normal, 1)) {
        // SW_SHOWMINNOACTIVE, SW_SHOWNA or SW_SHOWNOACTIVATE. Never send
        // SW_SHOWMAXIMIZED, which would raise and activate another app.
        back.show = if minimized || restore_max {
            7
        } else if was_max {
            8
        } else {
            4
        };
        back.flags = 4 | if was_max { 2 } else { 0 };
        if !same_instance(w) {
            return Err("原窗口已关闭。".into());
        }
        // SAFETY: SetWindowPlacement copies the complete WINDOWPLACEMENT.
        if unsafe { SetWindowPlacement(w.hwnd, &back) } == 0 {
            return Err(os_error("恢复窗口状态"));
        }
        if restore_max {
            // Restore the saved maximize flag without foreground activation.
            // Both asynchronous requests target the same owner thread.
            request_cast_change(w, false)?;
        }
    }
    if !minimized {
        position_frame(w, target)?;
    }
    let from_dpi = monitor(w, &list).map_or(0, |index| list[index].dpi());
    let to_dpi = to.dpi();
    let mut corrected = false;
    let mut verified = 0;
    const MAX_SAMPLES: usize = 42;
    for sample in 1..=MAX_SAMPLES {
        std::thread::sleep(std::time::Duration::from_millis(8));
        if !same_instance(w) {
            return Err("原窗口已关闭。".into());
        }
        let live = placement(w.hwnd)?;
        if !near(live.normal, back.normal, 2) {
            verified = 0;
            if !corrected
                && !was_max
                && !minimized
                && live.show == 1
                && sample >= 4
                && dpi_resized(target, to.to_desktop(live.normal), from_dpi, to_dpi)
                && target_present(to, &screens())
                && valid(w)
            {
                position_frame(w, target)?;
                corrected = true;
            }
            continue;
        }
        if minimized {
            if live.show == 2 && (live.flags & 2 != 0) == was_max {
                return Ok(());
            }
        } else if live.show == u.before.show || (manually_unzoomed && live.show == 1) {
            let mut current = [0; 4];
            // SAFETY: read-only query into our writable RECT.
            if unsafe { GetWindowRect(w.hwnd, &mut current) } != 0
                && near(current, target, 2)
                // Let DWM catch up before another immediate projection. A
                // hidden app may have no DWM frame despite a verified return.
                && (visible_at(w.hwnd, current).is_some() || sample == MAX_SAMPLES)
            {
                verified += 1;
                if verified >= 3 || sample == MAX_SAMPLES {
                    return Ok(());
                }
            } else {
                verified = 0;
            }
        }
    }
    Err("未能确认原窗口位置，已保留还原记录。".into())
}

pub fn changed(u: &Undo) -> bool {
    let now = if u.transfer == Some(Transfer::Drop(4)) {
        if !minimized(&u.after) {
            return true;
        }
        same_presentable(&u.after)
    } else {
        fresh(&u.after)
    };
    !now.is_ok_and(|w| w.maximized == u.after.maximized && near(w.rect, u.after.rect, 2))
}

// Move the hidden restore box first. Reopening and then moving the window
// would briefly expose it on the destination before Undo finishes.
fn undo_minimized(w: &Window, to: &Screen, dest: Rect, maximize: bool) -> Result<(), String> {
    let mut back = placement(w.hwnd)?;
    if back.show != 2 || !minimized(w) {
        return Err("窗口已切换状态，请重新撤销。".into());
    }
    back.flags = 4 | if maximize { 2 } else { 0 };
    back.show = 7; // SW_SHOWMINNOACTIVE, preserve WPF_RESTORETOMAXIMIZED.
    back.normal = to.to_workspace(dest);
    back.min = [-1, -1];
    back.max = [-1, -1];
    // SAFETY: same minimized owner, copied WINDOWPLACEMENT in workspace units.
    if unsafe { SetWindowPlacement(w.hwnd, &back) } == 0 {
        return Err(os_error("恢复最小化窗口位置"));
    }
    for _ in 0..42 {
        let now = placement(w.hwnd)?;
        if now.show != 2 || !same_instance(w) {
            break;
        }
        if near(now.normal, back.normal, 2) && (now.flags & 2 != 0) == maximize {
            let list = screens();
            if unique(&to.id, &list) != Some(to) {
                break;
            }
            restore_for_cast(w)?;
            // Restoring can trigger the deferred DPI change on the source
            // monitor. Validate it against the pre-restore destination DPI.
            let shown = await_placement(w, to, dest, maximize)?;
            if maximize || near(shown.rect, dest, 3) {
                return Ok(());
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    Err("未能确认最小化窗口还原到原屏，已保留撤销记录。".into())
}

/// The caller must confirm any changed placement and enforce destination
/// protection before restoring. The token is retained by the caller on failure.
pub fn restore(u: &Undo) -> Result<(), String> {
    if u.projected.is_some() {
        return unproject(u);
    }
    let original = u
        .original
        .as_ref()
        .ok_or("原窗口曾在屏幕外，不能自动送回。")?;
    let list = screens();
    let to = unique(&original.id, &list).ok_or("原屏未连接或无法唯一识别，已保留位置记录。")?;
    // A borrower can minimize the window after the loan. Returning it is
    // explicit, so restore its original visibility on the original display.
    let hidden =
        matches!(u.transfer, Some(Transfer::Drop(4) | Transfer::Borrow(_))) && minimized(&u.after);
    let current = if hidden {
        same_presentable(&u.after)?
    } else {
        fresh(&u.after)?
    };
    let source = original.to_desktop(u.before.normal);
    let dest = if original.work == to.work && u.dpi == to.dpi() {
        source
    } else {
        translate(
            source,
            original.work,
            to.work,
            to.dpi() as f64 / u.dpi as f64,
            current.resizable,
        )
    };
    if hidden {
        return undo_minimized(&current, to, dest, u.before.show == 3);
    }
    apply(&current, to, dest, u.before.show == 3).map(|_| ())
}

pub fn jump(to: &Screen) -> Result<(), String> {
    if unique(&to.id, &screens()) != Some(to) {
        return Err("屏幕已变化，未移动鼠标。".into());
    }
    let [left, top, right, bottom] = to.work;
    let position = [left + (right - left) / 2, top + (bottom - top) / 2];
    let mut actual = Point { x: 0, y: 0 };
    // SAFETY: target is current, readback detects a clipped pointer. No clicks are sent.
    unsafe {
        if SetCursorPos(position[0], position[1]) == 0 {
            return Err(os_error("移动指针"));
        }
        if GetCursorPos(&mut actual) == 0 || [actual.x, actual.y] != position {
            return Err("未能确认指针落点。".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod move_tests;

#[cfg(test)]
mod borrow_tests;

#[cfg(test)]
mod tests;
