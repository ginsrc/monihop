//! Synchronous, anonymous GitHub requests. Call only from the updater worker.
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Networking::WinHttp::*,
        Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
    },
    core::{PCWSTR, w},
};

type Outcome<T> = Result<T, &'static str>;
const API: &str = "api.github.com";
const ZIP_LIMIT: usize = 96 * 1024 * 1024;
const JSON_LIMIT: usize = 1024 * 1024;
const NETWORK: &str = "无法连接 GitHub，请检查网络后重试。";
const INVALID: &str = "GitHub 返回的数据异常，请稍后重试。";
const REDIRECT: &str = "下载地址未通过检查，已停止下载。";
const WRONG_SIZE: &str = "更新包大小不符，请重新下载。";
const TIMEOUT: &str = "连接超时，请稍后重试。";

struct Handle(*mut c_void);

impl Handle {
    fn checked(value: *mut c_void) -> Outcome<Self> {
        if value.is_null() {
            Err(NETWORK)
        } else {
            Ok(Self(value))
        }
    }

    fn session() -> Outcome<Self> {
        // SAFETY: synchronous mode, no callbacks, no application proxy credentials.
        unsafe {
            let session = Self::checked(WinHttpOpen(
                w!("MoniHop Windows Updater"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 5000, 8000, 8000, 15000).map_err(|_| NETWORK)?;
            Ok(session)
        }
    }

    fn status(&self) -> Outcome<u32> {
        let mut status = 0u32;
        let mut bytes = size_of::<u32>() as u32;
        // SAFETY: the numeric query writes one DWORD to a live DWORD.
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut bytes,
                null_mut(),
            )
        }
        .map_err(|_| INVALID)?;
        Ok(status)
    }

    fn location(&self) -> Outcome<String> {
        let mut buffer = [0u16; 8192];
        let mut bytes = size_of_val(&buffer) as u32;
        // SAFETY: WinHTTP reports the UTF-16 byte count without the terminator.
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(buffer.as_mut_ptr().cast()),
                &mut bytes,
                null_mut(),
            )
        }
        .map_err(|_| REDIRECT)?;
        String::from_utf16(&buffer[..bytes as usize / 2]).map_err(|_| REDIRECT)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: every non-null handle has one owner. Children drop before parents.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn asset_location(url: &str) -> Outcome<(&'static str, &str)> {
    // Split only the exact scheme and authority. Keep the signed query unchanged.
    let rest = url.strip_prefix("https://").ok_or(REDIRECT)?;
    let (host, path) = rest.split_at(rest.find('/').ok_or(REDIRECT)?);
    let host = [
        "github.com",
        "release-assets.githubusercontent.com",
        "objects.githubusercontent.com",
    ]
    .into_iter()
    .find(|&allowed| allowed == host)
    .ok_or(REDIRECT)?;
    if !path
        .bytes()
        .all(|c| c.is_ascii_graphic() && !matches!(c, b'\\' | b'#'))
    {
        return Err(REDIRECT);
    }
    Ok((host, path))
}

fn fetch(
    mut host: &str,
    path: &str,
    expected: Option<usize>,
    progress: impl Fn(u8),
) -> Outcome<Vec<u8>> {
    let limit = expected.unwrap_or(JSON_LIMIT);
    let timeout = if expected.is_some() { 300 } else { 30 };
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let session = Handle::session()?;
    let headers: Vec<u16> = if expected.is_some() {
        "Accept: application/octet-stream\r\n"
    } else {
        "Accept: application/vnd.github+json\r\n"
    }
    .encode_utf16()
    .collect();
    let mut target = path.to_owned();
    for hop in 0..=4 {
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        let server: Vec<u16> = host.encode_utf16().chain([0]).collect();
        let object: Vec<u16> = target.encode_utf16().chain([0]).collect();
        // SAFETY: all strings remain valid through synchronous completion. Each hop
        // uses HTTPS with the system trust store and default certificate checks.
        let connection =
            Handle::checked(unsafe { WinHttpConnect(session.0, PCWSTR(server.as_ptr()), 443, 0) })?;
        let request = Handle::checked(unsafe {
            WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                PCWSTR(object.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        })?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;
        unsafe {
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disabled.to_ne_bytes()),
            )
            .map_err(|_| NETWORK)?;
            WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).map_err(|_| NETWORK)?;
            WinHttpReceiveResponse(request.0, null_mut()).map_err(|_| NETWORK)?;
        }
        match request.status()? {
            200 => {}
            301 | 302 | 303 | 307 | 308 if expected.is_some() && hop < 4 => {
                let location = request.location()?;
                let (next, path) = asset_location(&location)?;
                host = next;
                target = path.to_owned();
                continue;
            }
            301 | 302 | 303 | 307 | 308 => return Err(REDIRECT),
            404 if expected.is_none() => return Err("未找到公开的正式版本。"),
            404 => return Err("未找到更新包，请重新检查更新。"),
            403 | 429 => return Err("GitHub 暂时限制访问，请稍后重试。"),
            _ => return Err("GitHub 暂不可用，请稍后重试。"),
        }
        let mut data = Vec::new();
        data.try_reserve_exact(limit)
            .map_err(|_| "内存不足，请稍后重试。")?;
        let mut buffer = [0u8; 32768];
        let mut last = 0;
        loop {
            if Instant::now() >= deadline {
                return Err(TIMEOUT);
            }
            let mut count = 0;
            // SAFETY: synchronous read into a live buffer of precisely this size.
            unsafe {
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut count,
                )
            }
            .map_err(|_| NETWORK)?;
            let n = count as usize;
            if n == 0 {
                if expected.is_some_and(|size| data.len() != size) {
                    return Err(WRONG_SIZE);
                }
                return Ok(data);
            }
            if n > limit - data.len() {
                return Err(if expected.is_some() {
                    WRONG_SIZE
                } else {
                    INVALID
                });
            }
            data.extend_from_slice(&buffer[..n]);
            if let Some(size) = expected {
                let percent = (data.len() as u64 * 100 / size as u64) as u8;
                if percent > last {
                    progress(percent);
                    last = percent;
                }
            }
        }
    }
    Err(REDIRECT)
}

pub(super) fn latest() -> Outcome<String> {
    let bytes = fetch(API, "/repos/ginsrc/monihop/releases/latest", None, |_| {})?;
    String::from_utf8(bytes).map_err(|_| INVALID)
}

pub(super) fn download(path: &str, expected: usize, progress: impl Fn(u8)) -> Outcome<Vec<u8>> {
    if !(1..=ZIP_LIMIT).contains(&expected) {
        return Err(WRONG_SIZE);
    }
    if !path.starts_with("/ginsrc/monihop/releases/download/")
        || path.contains("..")
        || !path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
    {
        return Err(REDIRECT);
    }
    fetch("github.com", path, Some(expected), progress)
}

pub(super) fn sha256(bytes: &[u8]) -> Outcome<[u8; 32]> {
    let mut digest = [0u8; 32];
    if bytes.len() > u32::MAX as usize {
        return Err(WRONG_SIZE);
    }
    // SAFETY: Windows 11 provides a SHA-256 pseudo-handle; no resource is acquired.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    if status.0 != 0 {
        return Err("无法校验更新包，请稍后重试。");
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires GitHub access; reads public release metadata only"]
    fn github_release_metadata() {
        let json = latest().expect("GitHub release metadata");
        assert!(json.contains("\"tag_name\"") && json.contains("\"assets\""));
    }

    #[test]
    fn only_https_release_hosts_keep_the_signed_query() {
        let url = "https://release-assets.githubusercontent.com/a.zip?sig=a%2Fb%3D";
        assert_eq!(asset_location(url).unwrap().1, "/a.zip?sig=a%2Fb%3D");
        for bad in [
            "http://github.com/a",
            "https://github.com.example.org/a",
            "https://github.com@other.site/a",
            "https://github.com:8080/a",
            "https://github.com/a\r\nb",
            "https://github.com/a\\b",
        ] {
            assert!(asset_location(bad).is_err());
        }
    }

    #[test]
    fn invalid_asset_requests_are_rejected_before_network_access() {
        let path =
            "/ginsrc/monihop/releases/download/v2.0.1/MoniHop-2.0.1-Windows-x64-Portable.zip";
        assert_eq!(download(path, 0, |_| {}), Err(WRONG_SIZE));
        assert_eq!(download(path, ZIP_LIMIT + 1, |_| {}), Err(WRONG_SIZE));
        assert_eq!(download("/another/repo/file.zip", 1, |_| {}), Err(REDIRECT));
    }

    #[test]
    fn system_sha256_matches_known_input() {
        let digest = sha256(b"abc").unwrap();
        assert_eq!(
            digest,
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad,
            ]
        );
    }
}
