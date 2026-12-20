use serde_json::Value;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, HSTRING, PCWSTR, w},
};

const MAX_JSON: usize = 256 * 1024;

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Error> {
        if raw.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn request(host: PCWSTR, path: &HSTRING) -> Result<(u32, Vec<u8>), Error> {
    // All handles are synchronous, remain on the worker thread and close in reverse order.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("MAC-Desktop/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 4000, 5000, 5000, 8000)?;
        let connection = Handle::new(WinHttpConnect(session.0, host, 443, 0))?;
        let req = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            path,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disable = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
        WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disable.to_ne_bytes()),
        )?;
        WinHttpSendRequest(req.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(req.0, null_mut())?;
        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut len,
            null_mut(),
        )?;
        let mut result = Vec::new();
        if status == 200 {
            let mut bytes = [0u8; 8192];
            loop {
                let mut n = 0;
                WinHttpReadData(req.0, bytes.as_mut_ptr().cast(), bytes.len() as u32, &mut n)?;
                if n == 0 {
                    break;
                }
                if result.len() + n as usize > MAX_JSON {
                    return Ok((status, Vec::new()));
                }
                result.extend_from_slice(&bytes[..n as usize]);
            }
        }
        Ok((status, result))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LyricService {
    Qq,
    QqSearch,
    NetEase,
    Lrclib,
}

impl LyricService {
    pub(crate) fn get(self, path: &str) -> Option<Value> {
        let host = match self {
            Self::Qq => w!("u.y.qq.com"),
            Self::QqSearch => w!("c.y.qq.com"),
            Self::NetEase => w!("music.163.com"),
            Self::Lrclib => w!("lrclib.net"),
        };
        let path = HSTRING::from(path);
        let result = request(host, &path);
        let transient = match &result {
            Ok((status, _)) => matches!(status, 502..=504),
            Err(error) => matches!(
                error.code().0 as u32 & 0xffff,
                ERROR_WINHTTP_CONNECTION_ERROR | ERROR_WINHTTP_RESEND_REQUEST
            ),
        };
        let (status, body) = if transient {
            request(host, &path).ok()?
        } else {
            result.ok()?
        };
        if status != 200 {
            return None;
        }
        serde_json::from_slice(body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&body)).ok()
    }
}

fn network_message(code: u32) -> String {
    match code {
        ERROR_WINHTTP_TIMEOUT => "请求超时，请重试".into(),
        ERROR_WINHTTP_SECURE_FAILURE | ERROR_WINHTTP_SECURE_FAILURE_PROXY => {
            "无法建立安全连接，请检查系统时间和网络代理".into()
        }
        ERROR_WINHTTP_NAME_NOT_RESOLVED | ERROR_WINHTTP_CANNOT_CONNECT => {
            "无法连接到天气服务，请检查网络连接".into()
        }
        _ => format!("天气服务连接失败，请重试（{code}）"),
    }
}
fn decode(status: u32, body: &[u8]) -> Result<Value, String> {
    match status {
        200 => serde_json::from_slice(body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body))
            .map_err(|_| "天气服务返回的数据异常，请稍后重试".to_owned()),
        429 => Err("查询次数过多，请稍后重试".into()),
        _ => Err(format!("天气服务暂时不可用（HTTP {status}）")),
    }
}
pub(super) enum Service {
    Cities,
    Forecast,
}
pub(super) fn get(path: &str, service: Service) -> Result<Value, String> {
    let host = match service {
        Service::Cities => w!("geocoding-api.open-meteo.com"),
        Service::Forecast => w!("api.open-meteo.com"),
    };
    let (status, body) = request(host, &HSTRING::from(path))
        .map_err(|e| network_message(e.code().0 as u32 & 0xffff))?;
    decode(status, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf8_data_and_failed_services_are_distinct() {
        let city = decode(200, "\u{feff}{\"name\":\"金华\"}".as_bytes()).unwrap();
        assert_eq!(city["name"], "金华");
        assert!(decode(200, b"<!DOCTYPE html>").is_err());
        assert!(decode(429, b"{}").unwrap_err().contains("次数"));
        assert!(decode(503, b"{}").unwrap_err().contains("503"));
        assert!(network_message(12175).contains("安全连接"));
        assert!(network_message(12002).contains("超时"));
    }
}
