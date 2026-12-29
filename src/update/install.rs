//! Stage beside the current executable. Never unpack paths from an archive into the user's folder.
use super::{
    http,
    release::{Channel, Release},
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use windows::{
    Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, MoveFileW, VerQueryValueW,
    },
    core::PCWSTR,
};

type Result<T> = std::result::Result<T, &'static str>;
const ARCHIVE: &str = "无法读取更新包，请检查 Windows 解压工具。";
const INVALID: &str = "更新包中的程序或版本不匹配。";
const WRITE: &str = "请将程序移至可写目录后重试。";
const LOCKED: &str = "程序被占用，无法替换。原版已保留。";
const RECOVER: &str = "无法还原程序，原版保留在同目录更新文件夹的 previous.exe 中。";
const PARENT: &str = "MONIHOP_UPDATE_PARENT";
const ENTRY: &str = "MoniHop/MoniHop.exe";
const MAX_EXE: usize = 48 * 1024 * 1024;

use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

fn system_tar() -> Result<PathBuf> {
    let mut dir = [0u16; 512];
    // SAFETY: size matches the writable UTF-16 buffer, the returned count excludes NUL.
    let n = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
    if n == 0 || n >= dir.len() {
        return Err(ARCHIVE);
    }
    Ok(PathBuf::from(String::from_utf16(&dir[..n]).map_err(|_| ARCHIVE)?).join("tar.exe"))
}

fn tar(zip: &Path, list: bool) -> Result<Vec<u8>> {
    let mut job = Command::new(system_tar()?);
    if list {
        job.arg("-tf").arg(zip);
    } else {
        job.arg("-xOf").arg(zip).arg(ENTRY);
    }
    let mut child = job
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ARCHIVE)?;
    let output = child.stdout.take().ok_or(ARCHIVE)?;
    let limit = if list { 128 * 1024 } else { MAX_EXE };
    let mut bytes = Vec::new();
    let read = output.take((limit + 1) as u64).read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > limit {
        let _ = child.kill();
    }
    if !child.wait().is_ok_and(|s| s.success()) || read.is_err() || bytes.len() > limit {
        return Err(ARCHIVE);
    }
    Ok(bytes)
}

// Keep this handle alive across extraction or process creation. Other readers
// can open the file, but writes and renames are denied after verification.
fn hold_verified(path: &Path, checksum: [u8; 32], limit: usize) -> Result<File> {
    if !fs::symlink_metadata(path).map_err(|_| INVALID)?.is_file() {
        return Err(INVALID);
    }
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| INVALID)?;
    let len = file.metadata().map_err(|_| INVALID)?.len();
    if len > limit as u64 {
        return Err(INVALID);
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.read_to_end(&mut bytes).map_err(|_| INVALID)?;
    if http::sha256(&bytes)? != checksum {
        return Err(INVALID);
    }
    Ok(file)
}

// Windows tar needs a seekable archive. Store it under its actual release
// name, and only stream the selected entry out of tar, never filesystem paths.
fn extract(zip: &[u8], path: &Path, digest: [u8; 32]) -> Result<Vec<u8>> {
    if !zip.starts_with(b"PK\x03\x04") {
        return Err(ARCHIVE);
    }
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| WRITE)?;
    let written = file.write_all(zip).and_then(|_| file.sync_all());
    drop(file);
    let result = written.map_err(|_| WRITE).and_then(|_| {
        let _guard = hold_verified(path, digest, zip.len())?;
        read_archive(path)
    });
    let _ = fs::remove_file(path);
    result
}

fn read_archive(zip: &Path) -> Result<Vec<u8>> {
    let entries = tar(zip, true)?;
    let names = std::str::from_utf8(&entries).map_err(|_| ARCHIVE)?;
    if names
        .lines()
        .filter(|s| s.eq_ignore_ascii_case(ENTRY))
        .count()
        != 1
        || !names.lines().any(|s| s == ENTRY)
    {
        return Err(INVALID);
    }
    let image = tar(zip, false)?;
    if !is_x64(&image) {
        return Err(INVALID);
    }
    Ok(image)
}

fn is_x64(b: &[u8]) -> bool {
    let Some(e) = b.get(60..64) else {
        return false;
    };
    let off = u32::from_le_bytes(e.try_into().unwrap()) as usize;
    b.starts_with(b"MZ")
        && b.get(off..off + 6) == Some(b"PE\0\0\x64\x86")
        && b.get(off + 24..off + 26) == Some(b"\x0b\x02")
}

fn wide_path(file: &Path) -> Vec<u16> {
    file.as_os_str().encode_wide().chain(Some(0)).collect()
}

// Inno Setup reserves fixed-width version resources and fills the unused
// characters with spaces before the NUL. All other characters must match.
fn resource_matches(value: &[u16], expected: &str) -> bool {
    let Some(mut text) = value.strip_suffix(&[0]) else {
        return false;
    };
    while let Some(shorter) = text.strip_suffix(&[0x20]) {
        text = shorter;
    }
    text.iter().copied().eq(expected.encode_utf16())
}

fn verify_version(file: &Path, expected: &str) -> Result<()> {
    let path = wide_path(file);
    let name = PCWSTR(path.as_ptr());
    // SAFETY: GetFileVersionInfo allocates nothing; all query results point into
    // our live backing buffer. Use strings embedded by this project's build.rs.
    unsafe {
        let size = GetFileVersionInfoSizeW(name, None);
        if size == 0 || size > 1024 * 1024 {
            return Err(INVALID);
        }
        let mut block = vec![0u32; (size as usize).div_ceil(4)];
        GetFileVersionInfoW(name, None, size, block.as_mut_ptr().cast()).map_err(|_| INVALID)?;
        let query = |key: &str, strings: bool| -> Option<&[u16]> {
            let key: Vec<_> = key.encode_utf16().chain(Some(0)).collect();
            let mut ptr = std::ptr::null_mut();
            let mut len = 0;
            if !VerQueryValueW(
                block.as_ptr().cast(),
                PCWSTR(key.as_ptr()),
                &mut ptr,
                &mut len,
            )
            .as_bool()
                || ptr.is_null()
                || len == 0
                || (!strings && len % 4 != 0)
            {
                return None;
            }
            // Translation reports bytes; version strings report UTF-16 characters.
            let count = if strings { len } else { len / 2 } as usize;
            let start = ptr as usize;
            let range = block.as_ptr_range();
            if !start.is_multiple_of(2)
                || start < range.start as usize
                || start.saturating_add(count * 2) > range.end as usize
            {
                return None;
            }
            Some(std::slice::from_raw_parts(ptr.cast::<u16>(), count))
        };
        let translations = query(r"\VarFileInfo\Translation", false).unwrap_or(&[0x0409, 0x04b0]);
        for [lang, cp] in translations.as_chunks::<2>().0 {
            let field = |name: &str, expected: &str| {
                let key = format!(r"\StringFileInfo\{lang:04X}{cp:04X}\{name}");
                query(&key, true).is_some_and(|v| resource_matches(v, expected))
            };
            if field("ProductName", "MoniHop") && field("ProductVersion", expected) {
                return Ok(());
            }
        }
    }
    Err(INVALID)
}

fn folder(exe: &Path, pid: u32) -> PathBuf {
    exe.with_file_name(format!(".monihop-update-{pid}"))
}

pub(crate) struct Pending {
    pub(super) version: String,
    pub(super) channel: Channel,
    target: PathBuf,
    incoming: PathBuf,
    checksum: [u8; 32],
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.channel == Channel::Setup {
            return;
        }
        // Only our own staging file. Never remove a rollback copy here.
        let _ = fs::remove_file(&self.incoming);
        if let Some(dir) = self.incoming.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
}

pub(super) fn prepare(release: Release, progress: &dyn Fn(u8)) -> Result<Pending> {
    let bytes = http::download(&release.path, release.bytes, progress)?;
    if http::sha256(&bytes)? != release.digest {
        return Err("更新包校验失败，已停止更新。");
    }
    let target = std::env::current_exe().map_err(|_| WRITE)?;
    match release.channel {
        Channel::Portable => {
            let name = Channel::Portable.filename(&release.version);
            stage(target, release.version, |work| {
                extract(&bytes, &work.join(name), release.digest)
            })
        }
        Channel::Setup => {
            let updates = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .ok_or(WRITE)?
                .join("MoniHop")
                .join("updates");
            cache_installer(target, &updates, release, &bytes)
        }
    }
}

// Keep the installer under its real release name. Never overwrite a file
// with different contents or execute files selected by a URL or a command line.
fn cache_installer(target: PathBuf, dir: &Path, release: Release, image: &[u8]) -> Result<Pending> {
    if !is_x64(image) {
        return Err(INVALID);
    }
    fs::create_dir_all(dir).map_err(|_| WRITE)?;
    let incoming = dir.join(Channel::Setup.filename(&release.version));
    let pending = Pending {
        target,
        incoming,
        version: release.version,
        checksum: release.digest,
        channel: Channel::Setup,
    };
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pending.incoming)
    {
        Ok(mut file) => {
            let written = file.write_all(image).and_then(|_| file.sync_all());
            drop(file);
            if written.is_err() || pending.verify_installer().is_err() {
                let _ = fs::remove_file(&pending.incoming);
                return Err(if written.is_err() { WRITE } else { INVALID });
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            pending
                .verify_installer()
                .map_err(|_| "本机已有同名文件，校验失败。")?;
        }
        Err(_) => return Err(WRITE),
    }
    Ok(pending)
}

fn stage(
    target: PathBuf,
    version: String,
    unpack: impl FnOnce(&Path) -> Result<Vec<u8>>,
) -> Result<Pending> {
    let work = folder(&target, std::process::id());
    fs::create_dir(&work).map_err(|_| WRITE)?;
    let image = unpack(&work).inspect_err(|_| {
        let _ = fs::remove_dir(&work);
    })?;
    let pending = Pending {
        channel: Channel::Portable,
        version,
        target,
        incoming: work.join("incoming.exe"),
        checksum: http::sha256(&image)?,
    };
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pending.incoming)
        .map_err(|_| WRITE)?;
    f.write_all(&image)
        .and_then(|_| f.sync_all())
        .map_err(|_| WRITE)?;
    drop(f);
    verify_version(&pending.incoming, &pending.version)?;
    Ok(pending)
}

// MoveFileW fails if the destination already exists. Never overwrite a bystander's file.
fn move_to(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (wide_path(from), wide_path(to));
    // SAFETY: both paths are live NUL-terminated UTF-16 strings.
    unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) }.map_err(|_| LOCKED)
}

impl Pending {
    fn verify_installer(&self) -> Result<File> {
        let guard = hold_verified(&self.incoming, self.checksum, 96 * 1024 * 1024)?;
        verify_version(&self.incoming, &self.version)?;
        Ok(guard)
    }

    fn launch_installer(&self) -> Result<()> {
        let _guard = self.verify_installer()?;
        Command::new(&self.incoming)
            .current_dir(self.incoming.parent().ok_or(INVALID)?)
            .spawn()
            .map_err(|_| "安装向导启动失败，原程序已保留。")?;
        Ok(())
    }

    fn replace(&self, launch: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        let backup = self.incoming.with_file_name("previous.exe");
        drop(hold_verified(&self.incoming, self.checksum, MAX_EXE)?);
        move_to(&self.target, &backup)?;
        let result = move_to(&self.incoming, &self.target);
        if result.is_err() {
            move_to(&backup, &self.target).map_err(|_| RECOVER)?;
            return Err(LOCKED);
        }
        if let Err(e) = hold_verified(&self.target, self.checksum, MAX_EXE)
            .and_then(|_guard| launch(&self.target))
        {
            move_to(&self.target, &self.incoming).map_err(|_| RECOVER)?;
            move_to(&backup, &self.target).map_err(|_| RECOVER)?;
            return Err(e);
        }
        Ok(())
    }

    // Called after the normal shutdown path has released the tray, hotkeys and mutex.
    pub(crate) fn finish(self) {
        let result = match self.channel {
            Channel::Setup => self.launch_installer(),
            Channel::Portable => self.replace(launch_and_wait),
        };
        if let Err(reason) = result {
            crate::platform::win::error(reason);
            if reason != RECOVER && Command::new(&self.target).spawn().is_err() {
                crate::platform::win::error("原程序已保留，请手动重新打开。");
            }
        }
    }
}

fn launch_and_wait(path: &Path) -> Result<()> {
    const FAILED: &str = "新版未能正常启动，已恢复原版。";
    let mut child = Command::new(path)
        .env(PARENT, std::process::id().to_string())
        .stdout(Stdio::piped())
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| FAILED)?;
    let mut output = child.stdout.take().ok_or(FAILED)?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut ack = [0; 5];
        let _ = tx.send(output.read_exact(&mut ack).is_ok() && &ack == b"READY");
    });
    if rx.recv_timeout(Duration::from_secs(18)) == Ok(true)
        && child.try_wait().is_ok_and(|s| s.is_none())
    {
        // Only this replacement instance can authorize cleanup of the old image.
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(b"OK");
        }
        return Ok(());
    }
    // The only process we can stop is the just-launched, unconfirmed child.
    let _ = child.kill();
    let _ = child.wait();
    Err(FAILED)
}

pub(crate) fn announce_start() {
    let Some(pid) = std::env::var(PARENT)
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    else {
        return;
    };
    if std::io::stdout()
        .write_all(b"READY")
        .and_then(|_| std::io::stdout().flush())
        .is_err()
    {
        return;
    }
    std::thread::spawn(move || {
        let mut ack = [0; 2];
        if std::io::stdin().read_exact(&mut ack).is_err() || &ack != b"OK" {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let work = folder(&exe, pid);
        if !fs::symlink_metadata(&work).is_ok_and(|dir| dir.is_dir()) {
            return;
        }
        let file = work.join("previous.exe");
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            if fs::remove_file(&file).is_ok() {
                let _ = fs::remove_dir(&work);
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "monihop-update-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn pending(&self) -> Pending {
            let target = self.0.join("MoniHop.exe");
            let incoming = self.0.join("incoming.exe");
            fs::write(&target, b"before").unwrap();
            fs::write(&incoming, b"replacement").unwrap();
            Pending {
                version: "2.0.1".to_owned(),
                channel: Channel::Portable,
                target,
                incoming,
                checksum: http::sha256(b"replacement").unwrap(),
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            for name in ["MoniHop.exe", "previous.exe", "incoming.exe"] {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }
    #[test]
    fn failed_restart_restores_original_and_preserves_path() {
        let dir = Fixture::new();
        let update = dir.pending();
        assert_eq!(
            update.replace(|path| {
                assert_eq!(fs::read(path).unwrap(), b"replacement");
                Err("failed")
            }),
            Err("failed")
        );
        assert_eq!(fs::read(&update.target).unwrap(), b"before");
        assert!(
            update
                .replace(|path| {
                    // The verified image must stay read-only until launch.
                    assert!(fs::write(path, b"changed").is_err());
                    Ok(())
                })
                .is_ok()
        );
        assert_eq!(fs::read(&update.target).unwrap(), b"replacement");
        assert_eq!(fs::read(dir.0.join("previous.exe")).unwrap(), b"before");
    }

    #[test]
    fn modified_file_and_existing_backup_block_install() {
        let dir = Fixture::new();
        let update = dir.pending();
        let backup = dir.0.join("previous.exe");
        fs::write(&backup, b"retained").unwrap();
        assert!(update.replace(|_| panic!("must not start")).is_err());
        assert_eq!(fs::read(&backup).unwrap(), b"retained");
        fs::write(&update.incoming, b"changed").unwrap();
        assert_eq!(update.replace(|_| panic!("must not start")), Err(INVALID));
        assert_eq!(fs::read(&update.target).unwrap(), b"before");
    }

    #[test]
    fn only_trailing_ascii_space_padding_is_allowed() {
        let matches =
            |value: &str| resource_matches(&value.encode_utf16().collect::<Vec<_>>(), "2.0.0");
        assert!(matches("2.0.0\0"));
        assert!(matches("2.0.0     \0"));
        for bad in [
            " 2.0.0\0",
            "2.0.0\t\0",
            "2.0.0",
            "2.0.0\0x\0",
            "2.0.0.1\0",
            "2.0.0-beta\0",
        ] {
            assert!(!matches(bad));
        }
    }

    #[test]
    #[ignore = "requires the release installer path in MONIHOP_TEST_INSTALLER"]
    fn packaged_installer_passes_update_checks() {
        let path = PathBuf::from(std::env::var_os("MONIHOP_TEST_INSTALLER").unwrap());
        let image = fs::read(&path).unwrap();
        assert!(is_x64(&image));
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            Channel::Setup.filename(version)
        );
        verify_version(&path, version).unwrap();
        assert_eq!(verify_version(&path, "0.0.0"), Err(INVALID));
    }

    #[test]
    fn matches_version_resources_before_trusting_either_channel() {
        let dir = Fixture::new();
        let target = dir.0.join("MoniHop.exe");
        let image = fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(is_x64(&image));
        let label = env!("CARGO_PKG_VERSION");
        assert!(stage(target.clone(), "0.0.0".into(), |_| Ok(image.clone())).is_err());
        let staged = stage(target.clone(), label.into(), |_| Ok(image.clone())).unwrap();
        assert!(staged.incoming.is_file());
        drop(staged);
        let version = Release {
            version: label.into(),
            channel: Channel::Setup,
            path: String::new(),
            bytes: image.len(),
            digest: http::sha256(&image).unwrap(),
        };
        let pending = cache_installer(target, &dir.0, version, &image).unwrap();
        assert_eq!(
            pending.incoming.file_name().unwrap().to_string_lossy(),
            format!("MoniHop-{label}-Windows-x64-Installer.exe")
        );
        fs::write(&pending.incoming, b"corrupted").unwrap();
        assert!(matches!(pending.verify_installer(), Err(INVALID)));
        fs::remove_file(&pending.incoming).unwrap();
    }

    #[test]
    fn portable_zip_extracts_only_the_expected_image() {
        let fixture = Fixture::new();
        let root = fixture.0.join("MoniHop");
        fs::create_dir(&root).unwrap();
        // An inert header is sufficient to exercise the Windows ZIP reader.
        let mut image = [0u8; 128];
        image[..2].copy_from_slice(b"MZ");
        image[60..64].copy_from_slice(&64u32.to_le_bytes());
        image[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        image[88..90].copy_from_slice(b"\x0b\x02");
        let path = fixture.0.join(ENTRY);
        fs::write(&path, image).unwrap();
        let zip = Command::new(system_tar().unwrap())
            .current_dir(&fixture.0)
            .args(["-c", "--format", "zip", "-f", "-", ENTRY])
            .output();
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
        let zip = zip.unwrap();
        assert!(zip.status.success());
        let archive = fixture.0.join(Channel::Portable.filename("2.0.1"));
        let digest = http::sha256(&zip.stdout).unwrap();
        assert_eq!(extract(&zip.stdout, &archive, [0; 32]), Err(INVALID));
        assert!(!archive.exists());
        assert_eq!(extract(&zip.stdout, &archive, digest).unwrap(), image);
        assert!(!archive.exists());
    }

    #[test]
    fn rejects_non_archives_and_invalid_executables() {
        assert_eq!(
            extract(b"<html>not a ZIP", Path::new(""), [0; 32]),
            Err(ARCHIVE)
        );
        assert!(!is_x64(b"not an executable"));
        let mut buf = [0u8; 256];
        buf[..2].copy_from_slice(b"MZ");
        buf[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!is_x64(&buf));
    }
}
