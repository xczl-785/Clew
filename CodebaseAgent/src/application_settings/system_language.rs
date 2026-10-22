//! Platform UI language detection. No locale mutation, network, or repository I/O.

pub fn unix_candidates(mut read: impl FnMut(&'static str) -> Option<String>) -> Vec<String> {
    let base = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| read(key).filter(|value| !value.trim().is_empty()));
    let Some(base) = base else {
        return Vec::new();
    };
    let neutral = base.split('.').next().unwrap_or(&base);
    if neutral.eq_ignore_ascii_case("C") || neutral.eq_ignore_ascii_case("POSIX") {
        return vec!["en".into()];
    }
    let mut candidates = read("LANGUAGE")
        .unwrap_or_default()
        .split(':')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    candidates.push(base);
    candidates
}

pub fn detect() -> Vec<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
        let (mut count, mut length) = (0, 0);
        if unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                std::ptr::null_mut(),
                &mut length,
            )
        } == 0
            || length > 64 * 1024
            || length == 0
        {
            return Vec::new();
        }
        let mut buffer = vec![0u16; length as usize];
        if unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                buffer.as_mut_ptr(),
                &mut length,
            )
        } == 0
        {
            return Vec::new();
        }
        return buffer
            .split(|value| *value == 0)
            .take_while(|part| !part.is_empty())
            .filter_map(|part| String::from_utf16(part).ok())
            .collect();
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{CStr, c_char, c_void};
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFLocaleCopyPreferredLanguages() -> *const c_void;
            fn CFArrayGetCount(array: *const c_void) -> isize;
            fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
            fn CFStringGetCString(
                value: *const c_void,
                buffer: *mut c_char,
                size: isize,
                encoding: u32,
            ) -> bool;
            fn CFRelease(value: *const c_void);
        }
        let mut languages = Vec::new();
        unsafe {
            let array = CFLocaleCopyPreferredLanguages();
            if !array.is_null() {
                for index in 0..CFArrayGetCount(array).min(256) {
                    let value = CFArrayGetValueAtIndex(array, index);
                    let mut buffer = [0 as c_char; 1024];
                    if CFStringGetCString(
                        value,
                        buffer.as_mut_ptr(),
                        buffer.len() as isize,
                        0x08000100,
                    ) {
                        if let Ok(value) = CStr::from_ptr(buffer.as_ptr()).to_str() {
                            languages.push(value.to_owned());
                        }
                    }
                }
                CFRelease(array);
            }
        }
        if !languages.is_empty() {
            return languages;
        }
    }
    #[cfg(not(windows))]
    return unix_candidates(|key| std::env::var(key).ok());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unix_message_precedence_and_neutral_locales_are_explicit() {
        let read = |key| match key {
            "LC_ALL" => Some("C.UTF-8".into()),
            "LANGUAGE" => Some("zh_HK:en".into()),
            _ => None,
        };
        assert_eq!(unix_candidates(read), vec!["en"]);
        let read = |key| match key {
            "LC_MESSAGES" => Some("en_GB.UTF-8".into()),
            "LANGUAGE" => Some("fr:zh_HK".into()),
            "LANG" => Some("zh_CN.UTF-8".into()),
            _ => None,
        };
        assert_eq!(unix_candidates(read), vec!["fr", "zh_HK", "en_GB.UTF-8"]);
    }
}
