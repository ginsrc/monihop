//! The presentation controls own a top-level viewer. DWM mirrors only the
//! chosen source HWND; this module never captures a display or injects input.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::rc::Rc;

type Rect = [i32; 4];
type Point = [i32; 2];

#[repr(C)]
#[derive(Default)]
struct Properties {
    flags: u32,
    dest: Rect,
    src: Rect,
    opacity: u8,
    show: i32,
    client_only: i32,
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmRegisterThumbnail(dest: isize, src: isize, id: *mut isize) -> i32;
    fn DwmQueryThumbnailSourceSize(id: isize, size: *mut Point) -> i32;
    fn DwmUpdateThumbnailProperties(id: isize, props: *const Properties) -> i32;
    fn DwmUnregisterThumbnail(id: isize) -> i32;
    fn DwmGetWindowAttribute(hwnd: isize, attr: u32, data: *mut c_void, len: u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAncestor(hwnd: isize, flags: u32) -> isize;
    fn GetWindow(hwnd: isize, cmd: u32) -> isize;
    fn GetDesktopWindow() -> isize;
    fn GetShellWindow() -> isize;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
    fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn IsIconic(hwnd: isize) -> i32;
}

fn size([l, t, r, b]: Rect) -> Option<Point> {
    let (w, h) = (r.checked_sub(l)?, b.checked_sub(t)?);
    (w > 0 && h > 0).then_some([w, h])
}

fn fit(view: Rect, [sw, sh]: Point) -> Option<Rect> {
    let [w, h] = size(view)?;
    if sw <= 0 || sh <= 0 {
        return None;
    }
    // Compute in i64 so both DPI-scaled dimensions and virtual offsets are safe.
    let scaled = |a: i32, b: i32, c: i32| {
        ((i64::from(a) * i64::from(b) + i64::from(c / 2)) / i64::from(c)).max(1) as i32
    };
    let (dw, dh) = if i64::from(w) * i64::from(sh) <= i64::from(h) * i64::from(sw) {
        (w, scaled(w, sh, sw))
    } else {
        (scaled(h, sw, sh), h)
    };
    let x = view[0] + (w - dw) / 2;
    let y = view[1] + (h - dh) / 2;
    Some([x, y, x + dw, y + dh])
}

fn project([x, y]: Point, from: Rect, to: Rect) -> Option<Point> {
    let [w, h] = size(from)?;
    let [tw, th] = size(to)?;
    if x < from[0] || y < from[1] || x >= from[2] || y >= from[3] {
        return None;
    }
    // Both outermost pixels remain reachable. Do not clamp clicks in black bars.
    let scale = |v: i32, n: i32, m: i32| {
        if n == 1 {
            return m / 2;
        }
        let d = i64::from(n - 1);
        ((i64::from(v) * i64::from(m - 1) + d / 2) / d) as i32
    };
    Some([
        to[0] + scale(x - from[0], w, tw),
        to[1] + scale(y - from[1], h, th),
    ])
}

/// Match the thumbnail's actual coordinate space before subtracting resize
/// margins. The destination is a per-monitor-DPI-aware top-level window.
fn geometry(outer: Rect, frame: Option<Rect>, query: Point) -> Option<(Rect, Rect)> {
    let whole = [0, 0, query[0], query[1]];
    size(whole)?;
    if let Some(f) = frame.filter(|r| size(*r).is_some()) {
        if size(f) == Some(query) {
            return Some((f, whole));
        }
        if size(outer) == Some(query)
            && f[0] >= outer[0]
            && f[1] >= outer[1]
            && f[2] <= outer[2]
            && f[3] <= outer[3]
        {
            return Some((
                f,
                [
                    f[0] - outer[0],
                    f[1] - outer[1],
                    f[2] - outer[0],
                    f[3] - outer[1],
                ],
            ));
        }
    }
    (size(outer) == Some(query)).then_some((outer, whole))
}

fn owner(h: isize) -> Option<(u32, u32)> {
    let mut pid = 0;
    // SAFETY: query only a supplied top-level handle and a writable local PID.
    unsafe {
        if h == 0 || GetAncestor(h, 2) != h || h == GetDesktopWindow() || h == GetShellWindow() {
            return None;
        }
        let thread = GetWindowThreadProcessId(h, &mut pid);
        (thread != 0 && pid != 0).then_some((thread, pid))
    }
}

fn bounds(hwnd: isize) -> (Rect, Option<Rect>) {
    let mut outer = [0; 4];
    let mut frame = [0; 4];
    // SAFETY: both attributes use native RECT layout. DWMWA_EXTENDED_FRAME_BOUNDS
    // returns physical desktop pixels and does not include invisible borders.
    unsafe {
        GetWindowRect(hwnd, &mut outer);
        let hr = DwmGetWindowAttribute(hwnd, 9, (&raw mut frame).cast(), 16);
        (outer, (hr >= 0).then_some(frame))
    }
}

/// Clip both projection and texture at the same desktop edges, without
/// squeezing off-screen sections of a menu into the visible portion.
fn popup_view(src: Rect, view: Rect, popup: Rect, crop: Rect) -> Option<(Rect, Rect, Rect)> {
    let [sw, sh] = size(src)?;
    let [dw, dh] = size(view)?;
    let cut = [
        src[0].max(popup[0]),
        src[1].max(popup[1]),
        src[2].min(popup[2]),
        src[3].min(popup[3]),
    ];
    size(cut)?;
    if size(popup)? != size(crop)? {
        return None;
    }
    let offset = |i: usize| crop[i % 2] + (cut[i] - popup[i % 2]);
    let edge = |i: usize, s: i32, d: i32| {
        let v = i64::from(cut[i] - src[i % 2]);
        view[i % 2] + ((v * i64::from(d) + i64::from(s / 2)) / i64::from(s)) as i32
    };
    let dest = [
        edge(0, sw, dw),
        edge(1, sh, dh),
        edge(2, sw, dw),
        edge(3, sh, dh),
    ];
    size(dest)?;
    Some((cut, [offset(0), offset(1), offset(2), offset(3)], dest))
}

struct Layer {
    id: isize,
    dest: isize,
    source: isize,
    identity: (u32, u32),
    rect: Rect,
    source_rect: Rect,
    crop: Rect,
    _ui_thread: PhantomData<Rc<()>>,
}

impl Layer {
    fn new(dest: isize, source: isize) -> Result<Self, String> {
        if source == dest || owner(dest).is_none_or(|(_, pid)| pid != std::process::id()) {
            return Err("操作窗不可用。".into());
        }
        let identity = owner(source).ok_or("请先选择需要操作的独立窗口。")?;
        let mut id = 0;
        // SAFETY: distinct top-level windows. Only our own window is a target.
        let hr = unsafe { DwmRegisterThumbnail(dest, source, &mut id) };
        if hr < 0 || id == 0 {
            return Err(format!("无法建立单窗镜像 (0x{hr:08X})"));
        }
        Ok(Self {
            id,
            dest,
            source,
            identity,
            rect: [0; 4],
            source_rect: [0; 4],
            crop: [0; 4],
            _ui_thread: PhantomData,
        })
    }

    fn measure(&self) -> Result<(Rect, Rect), String> {
        let mut cloaked = 0_u32;
        let mut query = [0; 2];
        // SAFETY: inspect the authorized window, our own viewer and our DWM
        // registration. The query output is exactly one Win32 SIZE.
        unsafe {
            if owner(self.source) != Some(self.identity)
                || IsWindowVisible(self.source) == 0
                || IsIconic(self.source) != 0
                || DwmGetWindowAttribute(self.source, 14, (&raw mut cloaked).cast(), 4) < 0
                || cloaked != 0
            {
                return Err("原窗口不可见或已关闭，请恢复后重试。".into());
            }
            let hr = DwmQueryThumbnailSourceSize(self.id, &mut query);
            if hr < 0 {
                return Err(format!("无法读取镜像尺寸 (0x{hr:08X})"));
            }
        }
        let (outer, frame) = bounds(self.source);
        geometry(outer, frame, query).ok_or_else(|| "窗口尺寸正在变化，请稍后重试。".into())
    }

    fn place(&mut self, source: Rect, crop: Rect, rect: Rect) -> Result<(), String> {
        if rect != self.rect || crop != self.crop {
            let props = Properties {
                // Both rectangles, opacity, visibility and non-client content.
                flags: 1 | 2 | 4 | 8 | 16,
                dest: rect,
                src: crop,
                opacity: 255,
                show: 1,
                client_only: 0,
            };
            // SAFETY: valid thumbnail and stack properties for this call.
            let hr = unsafe { DwmUpdateThumbnailProperties(self.id, &props) };
            if hr < 0 {
                return Err(format!("无法更新单窗镜像 (0x{hr:08X})"));
            }
        }
        self.rect = rect;
        self.source_rect = source;
        self.crop = crop;
        Ok(())
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        // SAFETY: registration is uniquely owned and never cloned.
        unsafe {
            DwmUnregisterThumbnail(self.id);
        }
    }
}

/// Keep this on the UI thread. Sync after moving either window, on DPI or
/// layout changes, and before routing input. Coordinates are physical pixels.
pub struct Mirror {
    popup: Option<Layer>,
    base: Layer,
}

impl Mirror {
    pub fn new(dest: isize, source: isize) -> Result<Self, String> {
        Ok(Self {
            popup: None,
            base: Layer::new(dest, source)?,
        })
    }

    pub fn sync(&mut self, viewport: Rect) -> Result<(), String> {
        let result = self.update(viewport);
        if result.is_err() {
            self.popup = None;
            self.base.rect = [0; 4];
            self.base.source_rect = [0; 4];
            let hidden = Properties {
                flags: 8, // DWM_TNP_VISIBLE
                ..Default::default()
            };
            // SAFETY: hide an unusable view. No stale coordinates remain even
            // if DWM already removed its underlying source.
            unsafe {
                DwmUpdateThumbnailProperties(self.base.id, &hidden);
            }
        }
        result
    }

    fn update(&mut self, viewport: Rect) -> Result<(), String> {
        let mut client = [0; 4];
        // SAFETY: read only the application's viewer client rectangle.
        if unsafe { GetClientRect(self.base.dest, &mut client) } == 0 {
            return Err("操作窗已关闭。".into());
        }
        let (source, crop) = self.base.measure()?;
        let view = [
            viewport[0].max(0),
            viewport[1].max(0),
            viewport[2].min(client[2]),
            viewport[3].min(client[3]),
        ];
        let rect =
            fit(view, size(source).ok_or("原窗口尺寸不可用。")?).ok_or("操作区域已收起。")?;
        let changed = rect != self.rect() || source != self.source_rect();
        self.base.place(source, crop, rect)?;
        if changed && let Some(h) = self.popup.as_ref().map(|p| p.source) {
            self.sync_popup(Some(h));
        }
        Ok(())
    }

    fn owns_popup(&self, mut h: isize) -> bool {
        if h == self.base.source || h == self.base.dest || size(self.rect()).is_none() {
            return false;
        }
        for _ in 0..16 {
            if owner(h).is_none_or(|(_, pid)| pid != self.base.identity.1) {
                return false;
            }
            // SAFETY: follow the explicit GW_OWNER chain only, never enumerate
            // windows, infer ownership by title or accept a shared PID alone.
            h = unsafe { GetWindow(h, 4) };
            if h == self.base.source {
                return owner(h) == Some(self.base.identity);
            }
        }
        false
    }

    /// Supply the single active popup after sync. A rejected or absent
    /// candidate immediately releases the previous DWM registration.
    pub fn sync_popup(&mut self, popup: Option<isize>) -> bool {
        let Some(hwnd) = popup.filter(|h| self.owns_popup(*h)) else {
            self.popup = None;
            return false;
        };
        if self.popup.as_ref().is_some_and(|p| p.source != hwnd) {
            self.popup = None;
        }
        let mut layer = match self.popup.take() {
            Some(p) => p,
            None => match Layer::new(self.base.dest, hwnd) {
                Ok(p) => p,
                Err(_) => return false,
            },
        };
        let Ok((full, crop)) = layer.measure() else {
            return false;
        };
        let Some((source, crop, dest)) = popup_view(self.source_rect(), self.rect(), full, crop)
        else {
            return false;
        };
        if !self.owns_popup(hwnd) || layer.place(source, crop, dest).is_err() {
            return false;
        }
        self.popup = Some(layer);
        true
    }

    pub fn rect(&self) -> Rect {
        self.base.rect
    }

    pub fn source_rect(&self) -> Rect {
        self.base.source_rect
    }

    pub fn map(&self, pt: Point) -> Option<Point> {
        if let Some(p) = &self.popup
            && let Some(mapped) = project(pt, p.rect, p.source_rect)
        {
            return Some(mapped);
        }
        project(pt, self.rect(), self.source_rect())
    }

    pub fn unmap(&self, pt: Point) -> Option<Point> {
        if let Some(p) = &self.popup
            && let Some(mapped) = project(pt, p.source_rect, p.rect)
        {
            return Some(mapped);
        }
        project(pt, self.source_rect(), self.rect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_is_centered_and_letterbox_is_not_interactive() {
        let dest = fit([18, 40, 818, 640], [1920, 1080]).unwrap();
        assert_eq!(dest, [18, 115, 818, 565]);
        let source = [-1920, -200, 0, 880];
        assert_eq!(project([18, 115], dest, source), Some([-1920, -200]));
        assert_eq!(project([817, 564], dest, source), Some([-1, 879]));
        for p in [[18, 114], [18, 565], [818, 400], [17, 400]] {
            assert_eq!(project(p, dest, source), None);
        }
    }

    #[test]
    fn scaling_round_trips_in_both_directions() {
        let src = [2500, -500, 3623, 1219];
        let dst = fit([20, 52, 820, 553], [1123, 1719]).unwrap();
        assert_eq!(dst, [256, 52, 583, 553]);
        for x in dst[0]..dst[2] {
            let p = [x, 163];
            assert_eq!(project(project(p, dst, src).unwrap(), src, dst), Some(p));
        }
        let tiny = [22, 13, 23, 14];
        assert_eq!(project([22, 13], tiny, src), Some([3061, 359]));
        assert_eq!(project([0, 0], [0; 4], src), None);
        assert_eq!(project([22, 13], tiny, [0; 4]), None);
        assert_eq!(fit([0, 0, 0, 10], [8, 9]), None);
    }

    #[test]
    fn source_insets_are_applied_exactly_once() {
        let outer = [-1700, 60, -700, 860];
        let visible = [-1692, 60, -708, 852];
        assert_eq!(
            geometry(outer, Some(visible), [1000, 800]),
            Some((visible, [8, 0, 992, 792]))
        );
        assert_eq!(
            geometry(outer, Some(visible), [984, 792]),
            Some((visible, [0, 0, 984, 792]))
        );
        assert_eq!(geometry(outer, Some(visible), [400, 200]), None);
    }

    #[test]
    fn popup_uses_its_own_crop_without_scaling_overflow() {
        let src = [-2000, 100, -1200, 700];
        let view = [30, 66, 430, 366];
        let popup = [-2100, 500, -1700, 800];
        assert_eq!(
            popup_view(src, view, popup, [8, 0, 408, 300]),
            Some((
                [-2000, 500, -1700, 700],
                [108, 0, 408, 200],
                [30, 266, 180, 366]
            ))
        );
        assert_eq!(popup_view(src, view, [0, 0, 50, 50], [0, 0, 50, 50]), None);
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: isize,
            menu: isize,
            inst: isize,
            p: *const c_void,
        ) -> isize;
        fn DestroyWindow(h: isize) -> i32;
        fn ShowWindow(h: isize, n: i32) -> i32;
        fn SetWindowPos(
            h: isize,
            after: isize,
            x: i32,
            y: i32,
            w: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn SetProcessDpiAwarenessContext(c: isize) -> i32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmFlush() -> i32;
    }

    struct Owned(isize);
    impl Owned {
        fn open(parent: isize, [x, y, w, h]: Rect, style: u32) -> Self {
            let name: Vec<_> = "STATIC\0".encode_utf16().collect();
            // SAFETY: a stock class, a test-owned parent or null, no focus.
            let h = unsafe {
                CreateWindowExW(
                    0x08000080,
                    name.as_ptr(),
                    std::ptr::null(),
                    style | 0x10000000,
                    x,
                    y,
                    w,
                    h,
                    parent,
                    0,
                    0,
                    std::ptr::null(),
                )
            };
            assert_ne!(h, 0);
            Self(h)
        }
    }
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: only handles created by this test.
            unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    #[ignore = "creates non-activating synthetic DWM windows on an unlocked desktop"]
    fn owned_windows_only() {
        // SAFETY: initialize the standalone smoke test before creating windows.
        unsafe { SetProcessDpiAwarenessContext(-4) };
        let src = Owned::open(0, [16, 48, 400, 236], 0x00cf0000);
        let dst = Owned::open(0, [16, 306, 420, 282], 0x00cf0000);
        unsafe { DwmFlush() };
        assert!(Mirror::new(dst.0, dst.0).is_err());
        let mut mirror = Mirror::new(dst.0, src.0).unwrap();
        let view = [10, 36, 354, 223];
        mirror.sync(view).unwrap();
        let mut query = [0; 2];
        assert_eq!(
            unsafe { DwmQueryThumbnailSourceSize(mirror.base.id, &mut query) },
            0
        );
        println!(
            "bounds {:?} DWM {query:?} image {:?}",
            bounds(src.0),
            mirror.rect()
        );
        assert_eq!(mirror.source_rect(), bounds(src.0).1.unwrap());
        let p = [160, 106];
        assert_eq!(mirror.unmap(mirror.map(p).unwrap()), Some(p));
        assert!(mirror.sync([0; 4]).is_err());
        assert_eq!(mirror.map(p), None);
        mirror.sync(view).unwrap();
        let popup = Owned::open(src.0, [360, 145, 110, 80], 0x80000000);
        let unrelated = Owned::open(0, [360, 145, 110, 80], 0x80000000);
        let away = Owned::open(src.0, [460, 145, 110, 80], 0x80000000);
        unsafe { DwmFlush() };
        assert!(mirror.sync_popup(Some(popup.0)));
        let layer = mirror.popup.as_ref().unwrap();
        assert_eq!(layer.source_rect[2], mirror.source_rect()[2]);
        assert_eq!(layer.rect[2], mirror.rect()[2]);
        let popup_id = layer.id;
        unsafe { DwmFlush() };
        assert!(mirror.sync_popup(Some(popup.0)));
        mirror.sync([5, 12, 334, 202]).unwrap();
        let layer = mirror.popup.as_ref().unwrap();
        assert_eq!(popup_id, layer.id);
        assert_eq!(layer.rect[2], mirror.rect()[2]);
        assert_eq!(
            mirror.map([layer.rect[0], layer.rect[1]]),
            Some([layer.source_rect[0], layer.source_rect[1]]),
        );
        assert!(!mirror.sync_popup(Some(unrelated.0)));
        assert!(unsafe { DwmQueryThumbnailSourceSize(popup_id, &mut query) } < 0);
        assert!(!mirror.sync_popup(Some(away.0)));
        assert!(mirror.sync_popup(Some(popup.0)));
        assert!(!mirror.sync_popup(None));
        assert!(mirror.popup.is_none());
        assert!(mirror.sync_popup(Some(popup.0)));
        unsafe { ShowWindow(popup.0, 0) };
        assert!(!mirror.sync_popup(Some(popup.0)));
        // SAFETY: change the synthetic source without activating it.
        assert_ne!(unsafe { SetWindowPos(src.0, 0, 40, 60, 316, 221, 0x14) }, 0);
        unsafe { DwmFlush() };
        mirror.sync(view).unwrap();
        assert_eq!(mirror.source_rect(), bounds(src.0).1.unwrap());
        // SAFETY: hide the synthetic source and ensure it loses input mapping.
        unsafe { ShowWindow(src.0, 0) };
        assert!(mirror.sync(view).is_err());
        assert_eq!(mirror.map(p), None);
        let id = mirror.base.id;
        drop(mirror);
        assert!(unsafe { DwmQueryThumbnailSourceSize(id, &mut query) } < 0);
    }
}
