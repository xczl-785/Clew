use super::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree},
    Networking::WinHttp::*,
};
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
unsafe fn take(ptr: *mut u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1
    }
    let result = String::from_utf16(unsafe { std::slice::from_raw_parts(ptr, len) }).ok();
    unsafe {
        GlobalFree(ptr.cast());
    }
    result.filter(|s| !s.is_empty())
}
pub(super) fn read() -> Result<Policy, RouteError> {
    read_inner(true)
}
/// A child process only receives accurately representable fixed system routes.
/// Never evaluate WPAD, or substitute manual routes for an automatic policy.
pub(super) fn read_stdio() -> Result<Policy, RouteError> {
    read_inner(false)
}
fn read_inner(resolve_automatic: bool) -> Result<Policy, RouteError> {
    unsafe {
        let mut info = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut info) == 0 {
            return Err(RouteError::Discovery);
        }
        // Release all Windows allocations before parsing anything that can fail.
        let pac = take(info.lpszAutoConfigUrl);
        let proxy = take(info.lpszProxy);
        let bypass = take(info.lpszProxyBypass);
        let automatic = if !resolve_automatic {
            if pac.is_some() && proxy.is_none() {
                return Err(RouteError::UnsupportedAutomatic);
            }
            None
        } else if pac.is_some() {
            pac
        } else if info.fAutoDetect != 0 {
            let mut ptr = null_mut();
            if WinHttpDetectAutoProxyConfigUrl(3, &mut ptr) == 0 {
                tracing::warn!(
                    os_error = GetLastError(),
                    "WPAD discovery unavailable; using static proxy or direct route"
                );
                None
            } else {
                Some(take(ptr).ok_or(RouteError::Discovery)?)
            }
        } else {
            None
        };
        let settings = parse_settings(
            proxy.as_deref().unwrap_or_default(),
            bypass.as_deref().unwrap_or_default(),
        )?;
        Ok(Policy {
            settings,
            environment: false,
            automatic,
            scope: "current-user-lan",
        })
    }
}
struct Session(*mut std::ffi::c_void);
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
pub(super) fn resolve(pac: &str, target: &str) -> Result<Option<Url>, RouteError> {
    unsafe {
        let session = Session(WinHttpOpen(
            wide("Clew").as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err(RouteError::Discovery);
        }
        if WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000) == 0 {
            return Err(RouteError::Discovery);
        }
        let pac = wide(pac);
        let target = wide(target);
        let mut options = WINHTTP_AUTOPROXY_OPTIONS {
            dwFlags: WINHTTP_AUTOPROXY_CONFIG_URL,
            lpszAutoConfigUrl: pac.as_ptr(),
            ..Default::default()
        };
        let mut info = WINHTTP_PROXY_INFO::default();
        if WinHttpGetProxyForUrl(session.0, target.as_ptr(), &mut options, &mut info) == 0 {
            return Err(if GetLastError() == 12002 {
                RouteError::Timeout
            } else {
                RouteError::Discovery
            });
        }
        let proxy = take(info.lpszProxy);
        let _bypass = take(info.lpszProxyBypass);
        match info.dwAccessType {
            WINHTTP_ACCESS_TYPE_NO_PROXY => Ok(None),
            WINHTTP_ACCESS_TYPE_NAMED_PROXY => super::pac_route(
                proxy.as_deref().ok_or(RouteError::Discovery)?,
                &String::from_utf16_lossy(&target[..target.len() - 1]),
            ),
            _ => Err(RouteError::Discovery),
        }
    }
}
