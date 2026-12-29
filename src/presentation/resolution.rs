//! Temporary, per-device display mode for whole-window sharing.
//! Never write a registry mode, clone displays or change the primary.
use crate::{
    app::physically_separate,
    platform::{
        desktop::{self, Screen},
        win::R,
    },
};
use std::{
    io::{BufRead, Read, Write},
    mem::size_of,
    process::{Child, Command, Stdio},
    ptr::null_mut,
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Mode {
    area: R,
    hz: u32,
    bpp: u32,
    orientation: u32,
    flags: u32,
}

// Read the active path rather than the registry or the largest virtual
// desktop mode. In particular, a screen currently set to 16:10 may have
// a 16:9 panel. Keep the GDI name local to this one device lookup.
mod preferred {
    use std::{mem::size_of, ptr::null_mut};
    const ACTIVE: u32 = 2; // QDC_ONLY_ACTIVE_PATHS
    const RETRY: i32 = 122; // ERROR_INSUFFICIENT_BUFFER

    // DISPLAYCONFIG_* layouts from wingdi.h. Unused members are kept
    // opaque; MODE_INFO and TARGET_MODE contain 64-bit aligned fields.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Endpoint {
        adapter: [u32; 2],
        id: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Path {
        source: Endpoint,
        source_mode_and_status: [u32; 2],
        target: Endpoint,
        target_mode: u32,
        output: u32,
        rotation: u32,
        scaling_and_status: [u32; 6],
        flags: u32,
    }
    #[repr(C)]
    struct Header {
        kind: u32,
        size: u32,
        endpoint: Endpoint,
    }
    #[repr(C)]
    struct Source {
        header: Header,
        name: [u16; 32],
    }
    #[repr(C)]
    struct Preferred {
        header: Header,
        width: u32,
        height: u32,
        signal: [u64; 6],
    }
    type ModeInfo = [u64; 8];
    const _: () = {
        assert!(size_of::<Path>() == 72);
        assert!(size_of::<Source>() == 84);
        assert!(size_of::<Preferred>() == 80);
        assert!(size_of::<ModeInfo>() == 64);
    };
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDisplayConfigBufferSizes(flags: u32, paths: *mut u32, modes: *mut u32) -> i32;
        fn QueryDisplayConfig(
            flags: u32,
            count: *mut u32,
            paths: *mut Path,
            n: *mut u32,
            modes: *mut ModeInfo,
            topology: *mut u32,
        ) -> i32;
        fn DisplayConfigGetDeviceInfo(info: *mut Header) -> i32;
    }

    fn paths() -> Option<Vec<Path>> {
        for _ in 0..3 {
            let (mut count, mut n) = (0, 0);
            // SAFETY: both counters are writable for this synchronous query.
            if unsafe { GetDisplayConfigBufferSizes(ACTIVE, &mut count, &mut n) } != 0
                || !(1..=1024).contains(&count)
                || !(1..=4096).contains(&n)
            {
                return None;
            }
            let mut paths = vec![Path::default(); count as usize];
            let mut modes = vec![[0_u64; 8]; n as usize];
            // SAFETY: both buffers are aligned and contain exactly the
            // advertised number of entries. ACTIVE requires null topology.
            match unsafe {
                QueryDisplayConfig(
                    ACTIVE,
                    &mut count,
                    paths.as_mut_ptr(),
                    &mut n,
                    modes.as_mut_ptr(),
                    null_mut(),
                )
            } {
                0 => {
                    paths.truncate(count as usize);
                    return Some(paths);
                }
                RETRY => continue,
                _ => return None,
            }
        }
        None
    }

    pub(crate) fn size(name: &[u16; 32]) -> Option<(i32, i32)> {
        let mut result = None;
        for path in paths()? {
            let mut source = Source {
                header: Header {
                    kind: 1,
                    size: size_of::<Source>() as u32,
                    endpoint: path.source,
                },
                name: [0; 32],
            };
            // SAFETY: GET_SOURCE_NAME, writable packet starts at header.
            if unsafe { DisplayConfigGetDeviceInfo((&raw mut source).cast()) } != 0 {
                return None;
            }
            if source.name != *name {
                continue;
            }
            if result.is_some() {
                return None;
            } // cloned/ambiguous GDI source
            let mut mode = Preferred {
                header: Header {
                    kind: 3,
                    size: size_of::<Preferred>() as u32,
                    endpoint: path.target,
                },
                width: 0,
                height: 0,
                signal: [0; 6],
            };
            // SAFETY: GET_TARGET_PREFERRED_MODE on the matching target.
            if unsafe { DisplayConfigGetDeviceInfo((&raw mut mode).cast()) } != 0 {
                return None;
            }
            let (w, h) = (
                i32::try_from(mode.width).ok()?,
                i32::try_from(mode.height).ok()?,
            );
            result = Some(match path.rotation {
                1 | 3 => (w, h),
                2 | 4 => (h, w),
                _ => return None,
            });
        }
        result
    }
}

fn fit_mode(
    work: R,
    (pw, ph): (i32, i32),
    modes: impl IntoIterator<Item = (i32, i32)>,
) -> Option<(i32, i32)> {
    let width = (work[2] - work[0]).min(pw);
    let height = (work[3] - work[1]).min(ph);
    modes
        .into_iter()
        .filter(|&(w, h)| {
            w > 0
                && h > 0
                && w <= width
                && h <= height
                && i64::from(w) * i64::from(ph) == i64::from(h) * i64::from(pw)
        })
        .max()
}

fn target_and_primary(list: &[Screen], target: usize) -> Result<(&Screen, &Screen), String> {
    let to = list.get(target).ok_or("请重新选择会议屏。")?;
    let mut primary = list.iter().filter(|s| s.primary);
    let main = primary.next().ok_or("找不到主屏。")?;
    if primary.next().is_some()
        || to.primary
        || to.id.is_empty()
        || to.id.contains('|')
        || list.iter().filter(|s| s.id == to.id).count() != 1
    {
        return Err("请选择能单独识别的扩展屏。".into());
    }
    Ok((to, main))
}

pub(crate) fn smart_size(list: &[Screen], target: usize) -> Result<(i32, i32), String> {
    let (to, main) = target_and_primary(list, target)?;
    let (name, current) = device(&to.id)
        .filter(|(_, m)| m.area == to.area)
        .ok_or("扩展屏信息已变化，请刷新。")?;
    let native = preferred::size(&name).ok_or("未能确认大屏原生比例，请刷新或取消智能匹配。")?;
    let modes = (0..4096)
        .map_while(|i| query(&name, i))
        .filter(|m| m.compatible(current))
        .map(|m| (m.width as i32, m.height as i32));
    let size = fit_mode(main.work, native, modes)
        .ok_or("没有适合主屏工作区的同比例显示模式，请取消智能匹配。")?;
    if device(&to.id) != Some((name, current)) {
        return Err("扩展屏已变化，请刷新。".into());
    }
    Ok(size)
}

fn placement(list: &[Screen], target: usize, (w, h): (i32, i32)) -> Result<Option<R>, String> {
    let (to, _) = target_and_primary(list, target)?;
    let [l, t, r, b] = to.area;
    if (r - l, b - t) == (w, h) {
        return Ok(None);
    }
    // Keep the seam with the adjacent desktop when the target is on its
    // left or above it, including negative origins and staggered heights.
    let others = || list.iter().filter(|s| s.id != to.id);
    let x = if r <= 0 && others().any(|s| s.area[0] == r && t < s.area[3] && s.area[1] < b) {
        r - w
    } else {
        l
    };
    let y = if b <= 0 && others().any(|s| s.area[1] == b && l < s.area[2] && s.area[0] < r) {
        b - h
    } else {
        t
    };
    let area = [x, y, x + w, y + h];
    if w <= 0 || h <= 0 || others().any(|s| !physically_separate(area, s.area)) {
        return Err("匹配后屏幕会重叠，请取消勾选或调整显示器排列。".into());
    }
    Ok(Some(area))
}

fn owns(wanted: Mode, now: Mode, primary: bool) -> bool {
    !primary && now == wanted
}

// DEVMODEW with the display (not printer) union selected. Driver-private
// bytes are never requested or retained.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DevMode {
    name: [u16; 32],
    spec: u16,
    driver: u16,
    size: u16,
    extra: u16,
    fields: u32,
    x: i32,
    y: i32,
    orientation: u32,
    fixed_output: u32,
    printer: [u16; 5],
    form: [u16; 32],
    pixels: u16,
    bpp: u32,
    width: u32,
    height: u32,
    flags: u32,
    hz: u32,
    unused: [u32; 8],
}
const _: () = assert!(size_of::<DevMode>() == 220);
const CURRENT: u32 = u32::MAX;
const TEST: u32 = 2;
const TEMPORARY: u32 = 4; // CDS_FULLSCREEN, no CDS_UPDATEREGISTRY
#[link(name = "user32")]
unsafe extern "system" {
    fn EnumDisplaySettingsExW(name: *const u16, index: u32, mode: *mut DevMode, flags: u32) -> i32;
    fn ChangeDisplaySettingsExW(
        name: *const u16,
        mode: *mut DevMode,
        window: isize,
        flags: u32,
        params: *mut std::ffi::c_void,
    ) -> i32;
}

fn query(name: &[u16; 32], index: u32) -> Option<DevMode> {
    // SAFETY: the enumerated device name is NUL terminated. DEVMODEW is
    // entirely integer data with a checked layout and initialized size.
    let mut mode = DevMode {
        size: size_of::<DevMode>() as u16,
        ..DevMode::default()
    };
    (unsafe { EnumDisplaySettingsExW(name.as_ptr(), index, &mut mode, 0) } != 0).then_some(mode)
}
impl DevMode {
    fn compatible(&self, current: Mode) -> bool {
        self.hz == current.hz
            && self.bpp == current.bpp
            && self.orientation == current.orientation
            && self.flags & 2 == current.flags
    }

    fn snapshot(&self) -> Mode {
        Mode {
            area: [
                self.x,
                self.y,
                self.x + self.width as i32,
                self.y + self.height as i32,
            ],
            hz: self.hz,
            bpp: self.bpp,
            orientation: self.orientation,
            flags: self.flags & 2,
        }
    }
}

fn device(id: &str) -> Option<([u16; 32], Mode)> {
    let mut found = desktop::screen_devices()
        .into_iter()
        .filter(|(s, _)| s.id == id);
    let (screen, name) = found.next()?;
    if screen.primary || found.next().is_some() || name[0] == 0 || !name.contains(&0) {
        return None;
    }
    let mode = query(&name, CURRENT)?.snapshot();
    (mode.area == screen.area).then_some((name, mode))
}

fn request(id: &str, from: Mode, to: Mode, apply: bool) -> Result<(), String> {
    let (name, live) = device(id).ok_or("无法确认扩展屏身份或状态。")?;
    if live != from {
        return Err("扩展屏设置已改变，未覆盖当前设置。".into());
    }
    let [x, y, r, b] = to.area;
    let mut dm = (0..4096)
        .map_while(|i| query(&name, i))
        .find(|m| m.width == (r - x) as u32 && m.height == (b - y) as u32 && m.compatible(to))
        .ok_or_else(|| {
            format!(
                "扩展屏不支持 {} × {} / {} Hz，请取消匹配。",
                r - x,
                b - y,
                to.hz
            )
        })?;
    dm.x = x;
    dm.y = y;
    // DM_POSITION, BITSPERPEL, PELSWIDTH, PELSHEIGHT, DISPLAYFLAGS, DISPLAYFREQUENCY.
    dm.fields = 0x20 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x400000;
    for flags in [TEST, TEMPORARY] {
        if flags == TEMPORARY {
            if !apply {
                break;
            }
            if device(id) != Some((name, from)) {
                return Err("显示连接变化，已停止切换。".into());
            }
        }
        // SAFETY: synchronous call with a driver-enumerated mode, on one
        // revalidated secondary display. Never persist or change topology.
        let code =
            unsafe { ChangeDisplaySettingsExW(name.as_ptr(), &mut dm, 0, flags, null_mut()) };
        if code != 0 {
            return Err(format!("系统未允许切换扩展屏分辨率（{code}）。"));
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Plan {
    id: String,
    original: Mode,
    temporary: Mode,
}
impl Plan {
    fn new(screens: &[Screen], target: usize) -> Result<Option<Self>, String> {
        let size = smart_size(screens, target)?;
        let Some(area) = placement(screens, target, size)? else {
            return Ok(None);
        };
        let s = &screens[target];
        let (_, original) = device(&s.id)
            .filter(|(_, m)| m.area == s.area)
            .ok_or("扩展屏信息已变化，请刷新。")?;
        let temporary = Mode { area, ..original };
        // Do not enter a mode we cannot return from, e.g. when the
        // driver no longer enumerates a custom original refresh rate.
        request(&s.id, original, original, false)?;
        request(&s.id, original, temporary, false)?;
        Ok(Some(Self {
            id: s.id.clone(),
            original,
            temporary,
        }))
    }
    fn wait_for(&self, expected: Mode) -> bool {
        for _ in 0..32 {
            if device(&self.id).is_some_and(|(_, mode)| mode == expected) {
                return true;
            }
            thread::sleep(Duration::from_millis(35));
        }
        false
    }
    fn restore(&self) -> Result<Outcome, String> {
        let Some((_, current)) = device(&self.id) else {
            // A disconnected, reidentified or newly primary device is
            // never a valid restore target.
            if desktop::screens()
                .iter()
                .any(|s| s.id == self.id && !s.primary)
            {
                return Err("会议屏状态未稳定，请再次点结束重试恢复。".into());
            }
            return Ok(Outcome::External);
        };
        if current == self.original {
            return Ok(Outcome::Restored);
        }
        if !owns(self.temporary, current, false) {
            return Ok(Outcome::External);
        }
        if desktop::screens()
            .iter()
            .any(|s| s.id != self.id && !physically_separate(s.area, self.original.area))
        {
            return Ok(Outcome::External);
        }
        request(&self.id, current, self.original, true)?;
        if self.wait_for(self.original) {
            Ok(Outcome::Restored)
        } else {
            Err("未确认分辨率恢复，请再次点结束重试。".into())
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Restored,
    External,
}

// A second copy of this executable watches a private pipe only during a
// temporary mode. It takes its own snapshot *before* the switch and never
// accepts arbitrary display settings from another process or a file.
pub(crate) const WATCH: &str = "--watch-mirror-resolution";
pub(crate) fn watch() {
    // SAFETY: standalone helper, no windows or other threads initialized.
    unsafe {
        crate::platform::win::SetProcessDpiAwarenessContext(-4);
    }
    let mut input = std::io::stdin().lock();
    let mut line = String::new();
    if (&mut input).take(8192).read_line(&mut line).is_err() || !line.ends_with('\n') {
        return;
    }
    let screens = desktop::screens();
    let Some((id, signature)) = line.trim_end().split_once('\t') else {
        return;
    };
    let Some(index) = screens.iter().position(|s| s.id == id) else {
        return;
    };
    let Ok(Some(plan)) = Plan::new(&screens, index) else {
        return;
    };
    if signature != format!("{plan:?}") {
        return;
    }
    let mut output = std::io::stdout().lock();
    if output.write_all(b"+").and_then(|_| output.flush()).is_err() {
        return;
    }
    let mut done = [0];
    if input.read_exact(&mut done).is_ok() && done == *b"!" {
        return;
    }
    // Broken pipe: the owner died or dropped an unresolved lease. Allow
    // the display driver to finish a pending mode transition first.
    for _ in 0..3 {
        thread::sleep(Duration::from_millis(350));
        if matches!(plan.restore(), Ok(Outcome::Restored)) {
            break;
        }
    }
}

fn arm(plan: &Plan) -> Result<Child, String> {
    arm_helper(WATCH, &format!("{}\t{plan:?}", plan.id))
}

pub(crate) fn arm_helper(flag: &str, request: &str) -> Result<Child, String> {
    const FAIL: &str = "自动恢复保护未就绪，未切换。";
    let mut child = Command::new(std::env::current_exe().map_err(|_| FAIL)?)
        .arg(flag)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAIL)?;
    writeln!(child.stdin.as_mut().ok_or(FAIL)?, "{request}").map_err(|_| FAIL)?;
    let mut out = child.stdout.take().ok_or(FAIL)?;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut ack = [0];
        let _ = tx.send(out.read_exact(&mut ack).is_ok() && ack == *b"+");
    });
    if rx.recv_timeout(Duration::from_secs(3)) != Ok(true) {
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(b"!");
        }
        return Err(FAIL.into());
    }
    Ok(child)
}

pub(crate) struct Lease {
    plan: Plan,
    helper: Child,
}
impl Lease {
    pub(crate) fn prepare(screens: &[Screen], target: usize) -> Result<Option<Self>, String> {
        let Some(plan) = Plan::new(screens, target)? else {
            return Ok(None);
        };
        let helper = arm(&plan)?;
        Ok(Some(Self { plan, helper }))
    }

    pub(crate) fn apply(&mut self) -> Result<(), String> {
        if !matches!(self.helper.try_wait(), Ok(None)) {
            return Err("恢复保护已退出，未切换分辨率。".into());
        }
        let p = &self.plan;
        request(&p.id, p.original, p.temporary, true)?;
        if !p.wait_for(p.temporary) {
            return Err("未确认大屏切换成功。".into());
        }
        Ok(())
    }

    pub(crate) fn is_current(&self) -> bool {
        device(&self.plan.id).is_some_and(|(_, mode)| mode == self.plan.temporary)
    }
    pub(crate) fn restore(&mut self) -> Result<Outcome, String> {
        let outcome = self.plan.restore()?;
        if let Some(mut input) = self.helper.stdin.take() {
            let _ = input.write_all(b"!");
        }
        Ok(outcome)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn screen(id: &str, area: R, primary: bool) -> Screen {
        Screen {
            id: id.into(),
            area,
            work: area,
            primary,
        }
    }
    fn screens() -> Vec<Screen> {
        vec![
            screen("pc", [0, 0, 1920, 1200], true),
            screen("meeting", [-2560, -182, 0, 1258], false),
        ]
    }

    #[test]
    fn smart_matches_native_shape_inside_the_primary_workspace() {
        let mut list = screens();
        list[0].work = [0, 0, 1920, 1140];
        let panel = (2560, 1440);
        let candidates = [
            (1280, 720),
            (1920, 1200),
            (1920, 1080),
            (1600, 900),
            (2560, 1440),
        ];
        assert_eq!(
            fit_mode(list[0].work, panel, candidates),
            Some((1920, 1080))
        );
        // A vertical taskbar removes horizontal pixels.
        assert_eq!(
            fit_mode([64, 0, 1920, 1200], panel, candidates),
            Some((1600, 900))
        );
        // Do not upscale beyond the panel, even with a larger primary.
        assert_eq!(
            fit_mode([0, 0, 3840, 2160], (1280, 720), candidates),
            Some((1280, 720))
        );
        assert_eq!(
            fit_mode([0, 0, 1600, 900], panel, [(1366, 768), (1920, 1080)]),
            None
        );
        assert_eq!(fit_mode(list[0].work, (0, 0), candidates), None);
        assert_eq!(fit_mode(list[0].work, panel, []), None);
        assert_eq!(
            fit_mode(list[0].work, (1440, 2560), [(540, 960), (720, 1280)]),
            Some((540, 960))
        );
    }

    #[test]
    fn smart_mode_keeps_refresh_depth_rotation_and_scan_type() {
        let current = Mode {
            area: [0, 0, 2560, 1440],
            hz: 60,
            bpp: 32,
            orientation: 0,
            flags: 0,
        };
        let mut dm = DevMode {
            width: 1920,
            height: 1080,
            hz: 60,
            bpp: 32,
            ..DevMode::default()
        };
        assert!(dm.compatible(current));
        dm.hz = 75;
        assert!(!dm.compatible(current));
        dm.hz = 60;
        dm.bpp = 16;
        assert!(!dm.compatible(current));
        dm.bpp = 32;
        dm.orientation = 1;
        assert!(!dm.compatible(current));
        dm.orientation = 0;
        dm.flags = 2;
        assert!(!dm.compatible(current));
    }

    #[test]
    fn match_anchors_left_or_upper_screen_to_desktop() {
        let mut list = screens();
        assert_eq!(
            placement(&list, 1, (1920, 1080)).unwrap(),
            Some([-1920, -182, 0, 898])
        );
        list[1].area = [25, -1440, 2585, 0];
        assert_eq!(
            placement(&list, 1, (1920, 1080)).unwrap(),
            Some([25, -1080, 1945, 0])
        );
        list[1].area = [1920, 0, 3840, 1080];
        assert_eq!(placement(&list, 1, (1920, 1080)).unwrap(), None);
    }

    #[test]
    fn match_never_moves_primary_or_overlaps_others() {
        let mut list = screens();
        assert!(placement(&list, 0, (1920, 1080)).is_err());
        list[1].id.clear();
        assert!(placement(&list, 1, (1920, 1080)).is_err());
        let mut list = screens();
        list[1].area = [1920, 0, 3200, 720];
        list.push(screen("other", [3200, 0, 5000, 1200], false));
        assert!(placement(&list, 1, (1920, 1080)).is_err());
        list[2].area = [4000, 0, 5920, 1200];
        list[2].id = "meeting".into();
        assert!(placement(&list, 1, (1920, 1080)).is_err());
    }

    #[test]
    fn match_restore_only_our_unchanged_mode() {
        let applied = Mode {
            area: [-1920, -182, 0, 898],
            hz: 60,
            bpp: 32,
            orientation: 0,
            flags: 0,
        };
        assert!(owns(applied, applied, false));
        assert!(!owns(applied, applied, true));
        assert!(!owns(applied, Mode { hz: 75, ..applied }, false));
        assert!(!owns(
            applied,
            Mode {
                area: [-1920, 0, 0, 1200],
                ..applied
            },
            false
        ));
    }
}
