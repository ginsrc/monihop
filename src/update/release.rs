//! Only a newer stable release of this repository may supply an update.
use super::http;
use windows::Data::Json::JsonObject;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::{HSTRING, h};

pub(super) const CURRENT: &str = env!("CARGO_PKG_VERSION");
const INVALID: &str = "无法识别 GitHub 的版本信息。";
const PACKAGE: &str = "新版缺少此渠道的可校验安装文件。";
const LIMIT: usize = 96 * 1024 * 1024;

#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Channel {
    Portable,
    Setup,
}

impl Channel {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Portable => "便携版",
            Self::Setup => "安装版",
        }
    }
    pub(super) fn filename(self, label: &str) -> String {
        let suffix = match self {
            Self::Portable => "Portable.zip",
            Self::Setup => "Installer.exe",
        };
        format!("MoniHop-{label}-Windows-x64-{suffix}")
    }
}

const UNKNOWN: &str = "无法确认安装方式，请检查安装目录。";

fn detect(exe: &std::path::Path) -> Result<Channel, &'static str> {
    let marker = exe.with_file_name("MoniHop.install");
    match std::fs::metadata(&marker) {
        Ok(m)
            if m.is_file()
                && m.len() <= 64
                && exe
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("MoniHop.exe"))
                && std::fs::read(marker).is_ok_and(|v| v == b"MoniHop Windows x64") =>
        {
            Ok(Channel::Setup)
        }
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && !exe
                    .with_file_name("unins000.exe")
                    .try_exists()
                    .map_err(|_| UNKNOWN)? =>
        {
            Ok(Channel::Portable)
        }
        _ => Err(UNKNOWN),
    }
}
pub(super) fn channel() -> Result<Channel, &'static str> {
    static MODE: std::sync::OnceLock<Result<Channel, &'static str>> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| detect(&std::env::current_exe().map_err(|_| UNKNOWN)?))
}

#[derive(Debug, PartialEq)]
pub(super) struct Release {
    pub channel: Channel,
    pub version: String,
    pub path: String,
    pub bytes: usize,
    pub digest: [u8; 32],
}

#[derive(Debug, PartialEq)]
pub(super) enum Latest {
    Current,
    LocalAhead(String),
    New(Release),
}

fn version(raw: &str) -> Result<[u16; 3], &'static str> {
    let mut parts = raw.split('.');
    let mut number = [0; 3];
    for n in &mut number {
        let part = parts.next().ok_or(INVALID)?;
        if part.is_empty()
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|c| c.is_ascii_digit())
        {
            return Err(INVALID);
        }
        *n = part.parse().map_err(|_| INVALID)?;
    }
    if parts.next().is_some() {
        return Err(INVALID);
    }
    Ok(number)
}

fn digest(s: &str) -> Option<[u8; 32]> {
    let value = s.strip_prefix("sha256:")?;
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut result = [0; 32];
    for (i, chunk) in value.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        result[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(result)
}

pub(super) fn check() -> Result<Latest, &'static str> {
    let mode = channel()?;
    parse(&http::latest()?, CURRENT, mode)
}

fn parse(body: &str, local: &str, mode: Channel) -> Result<Latest, &'static str> {
    // JsonObject::Parse caches its activation factory. Keep the MTA alive
    // between short-lived update workers for as long as that cache can be used.
    static MTA: std::sync::OnceLock<Result<(), &'static str>> = std::sync::OnceLock::new();
    (*MTA.get_or_init(|| {
        // SAFETY: the process-wide factory cache and this usage have the same lifetime.
        unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }
            .map(|_process_cookie| ())
            .map_err(|_| INVALID)
    }))?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balances the successful RoInitialize on this worker.
            unsafe { RoUninitialize() };
        }
    }
    // SAFETY: called on a dedicated worker, never the UI thread.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| INVALID)?;
    let _apartment = Apartment;
    let json = JsonObject::Parse(&HSTRING::from(body)).map_err(|_| INVALID)?;
    if json.GetNamedBoolean(h!("draft")).map_err(|_| INVALID)?
        || json
            .GetNamedBoolean(h!("prerelease"))
            .map_err(|_| INVALID)?
    {
        return Err("未找到可用的正式版。");
    }
    let tag = json
        .GetNamedString(h!("tag_name"))
        .map_err(|_| INVALID)?
        .to_string_lossy();
    let label = tag.strip_prefix('v').unwrap_or(&tag);
    match version(label)?.cmp(&version(local)?) {
        std::cmp::Ordering::Less => return Ok(Latest::LocalAhead(label.into())),
        std::cmp::Ordering::Equal => return Ok(Latest::Current),
        std::cmp::Ordering::Greater => (),
    }
    let filename = mode.filename(label);
    let path = format!("/ginsrc/monihop/releases/download/{tag}/{filename}");
    let assets = json.GetNamedArray(h!("assets")).map_err(|_| PACKAGE)?;
    let mut package = None;
    for i in 0..assets.Size().map_err(|_| PACKAGE)? {
        let item = assets.GetObjectAt(i).map_err(|_| PACKAGE)?;
        let string = |name: &HSTRING| {
            item.GetNamedString(name)
                .map(|s| s.to_string_lossy())
                .map_err(|_| PACKAGE)
        };
        if string(h!("name"))? != filename {
            continue;
        }
        let bytes = item.GetNamedNumber(h!("size")).map_err(|_| PACKAGE)?;
        if package.is_some()
            || string(h!("state"))? != "uploaded"
            || string(h!("browser_download_url"))? != format!("https://github.com{path}")
            || !(1.0..=LIMIT as f64).contains(&bytes)
            || bytes.fract() != 0.0
        {
            return Err(PACKAGE);
        }
        package = Some(Release {
            channel: mode,
            version: label.to_owned(),
            path: path.clone(),
            bytes: bytes as usize,
            digest: digest(&string(h!("digest"))?).ok_or(PACKAGE)?,
        });
    }
    package.map(Latest::New).ok_or(PACKAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> String {
        r#"{"draft":false,"prerelease":false,"tag_name":"v2.0.10","assets":[
        {"name":"Source code.zip"},
        {"name":"MoniHop-2.0.10-Windows-x64-Portable.zip","state":"uploaded","size":123456,
        "browser_download_url":"https://github.com/ginsrc/monihop/releases/download/v2.0.10/MoniHop-2.0.10-Windows-x64-Portable.zip",
        "digest":"sha256:HEX"}]}"#.replace("HEX", &"ab".repeat(32))
    }
    #[test]
    fn stable_versions_are_compared_numerically() {
        let json = fixture();
        assert_eq!(
            parse(&json, "2.0.10", Channel::Portable),
            Ok(Latest::Current)
        );
        assert_eq!(
            parse(&json, "2.1.0", Channel::Portable),
            Ok(Latest::LocalAhead("2.0.10".into()))
        );
        let Latest::New(next) = parse(&json, "2.0.9", Channel::Portable).unwrap() else {
            panic!()
        };
        assert_eq!((next.digest, next.bytes), ([0xab; 32], 123456));
        for bad in ["", "2.0", "+2.0.0", "02.0.0", "2.0.1-rc1", "3.0.0/../../"] {
            assert!(version(bad).is_err());
        }
    }

    #[test]
    fn installer_and_portable_never_cross_channels() {
        let setup = fixture().replace("Portable.zip", "Installer.exe");
        assert_eq!(parse(&setup, "2.0.0", Channel::Portable), Err(PACKAGE));
        assert_eq!(parse(&fixture(), "2.0.0", Channel::Setup), Err(PACKAGE));
        let Latest::New(next) = parse(&setup, "2.0.0", Channel::Setup).unwrap() else {
            panic!()
        };
        assert!(
            next.path
                .ends_with("/MoniHop-2.0.10-Windows-x64-Installer.exe")
        );
        assert_eq!(next.channel, Channel::Setup);
    }
    #[test]
    fn detects_only_explicit_installations() {
        let dir = std::env::temp_dir().join(format!("monihop-channel-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let exe = dir.join("MoniHop.exe");
        assert_eq!(detect(&exe), Ok(Channel::Portable));
        let marker = dir.join("MoniHop.install");
        std::fs::write(&marker, b"bad").unwrap();
        assert!(detect(&exe).is_err());
        std::fs::write(&marker, b"MoniHop Windows x64").unwrap();
        assert_eq!(detect(&exe), Ok(Channel::Setup));
        std::fs::remove_file(marker).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn no_untrusted_or_ambiguous_artifact() {
        for (needle, replacement) in [
            ("false", "true"),
            ("github.com/", "github.com.other/"),
            ("uploaded", "incomplete"),
            ("sha256:", "sha1:"),
            ("123456", "104857600"),
            ("Windows-x64", "Windows-arm64"),
            ("v2.0.10", "v2.0.10-beta.1"),
            ("ginsrc", "other"),
        ] {
            assert!(
                parse(
                    &fixture().replace(needle, replacement),
                    "2.0.0",
                    Channel::Portable
                )
                .is_err(),
                "{needle}"
            );
        }
    }

    #[test]
    #[ignore = "uses the public GitHub Releases API; does not download an asset"]
    fn public_release_api() {
        println!("GitHub release check: {:?}", check().unwrap());
    }
}
