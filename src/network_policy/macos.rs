use super::*;
use system_configuration::{
    core_foundation::{
        array::CFArray,
        base::{CFType, TCFType},
        dictionary::CFDictionary,
        number::CFNumber,
        string::CFString,
    },
    dynamic_store::SCDynamicStoreBuilder,
};
pub(super) fn read() -> Result<Policy, RouteError> {
    let store = SCDynamicStoreBuilder::new("Clew")
        .build()
        .ok_or(RouteError::Discovery)?;
    let Some(values) = store.get_proxies() else {
        return Ok(Policy {
            settings: Settings::default(),
            environment: false,
            automatic: None,
            scope: "current-network",
        });
    };
    parse(&values)
}
fn parse(values: &CFDictionary<CFString, CFType>) -> Result<Policy, RouteError> {
    let number = |name: &str| -> Result<i32, RouteError> {
        match values.find(CFString::new(name)) {
            None => Ok(0),
            Some(v) => v
                .downcast::<CFNumber>()
                .and_then(|n| n.to_i32())
                .ok_or(RouteError::Discovery),
        }
    };
    let flag = |name: &str| -> Result<bool, RouteError> {
        match number(name)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(RouteError::Discovery),
        }
    };
    let automatic = (tolerant(flag("ProxyAutoConfigEnable"), "macOS PAC").unwrap_or(false)
        || tolerant(flag("ProxyAutoDiscoveryEnable"), "macOS WPAD").unwrap_or(false))
    .then(|| "system".to_owned());
    let endpoint = |prefix: &str, scheme: &str| -> Result<Option<Url>, RouteError> {
        if !flag(&format!("{prefix}Enable"))? {
            return Ok(None);
        }
        let h = values
            .find(CFString::new(&format!("{prefix}Proxy")))
            .and_then(|v| v.downcast::<CFString>())
            .ok_or(RouteError::Discovery)?
            .to_string();
        let port = number(&format!("{prefix}Port"))?;
        if !(1..=65535).contains(&port) || h.contains(['@', '/', '?', '#']) {
            return Err(RouteError::Discovery);
        }
        let h = if h.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{h}]")
        } else {
            h
        };
        proxy_url(&format!("{scheme}://{h}:{port}")).map(Some)
    };
    let bypass = values
        .find(CFString::new("ExceptionsList"))
        .and_then(|v| v.downcast::<CFArray>())
        .map(|array| {
            array
                .iter()
                .filter_map(|v| {
                    let parsed = unsafe { CFType::wrap_under_get_rule(*v) }
                        .downcast::<CFString>()
                        .ok_or(RouteError::Discovery)
                        .and_then(|s| Rule::parse(&s.to_string(), false));
                    tolerant(parsed, "macOS bypass")
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Policy {
        settings: Settings {
            http: tolerant(endpoint("HTTP", "http"), "macOS HTTP proxy").flatten(),
            https: tolerant(endpoint("HTTPS", "http"), "macOS HTTPS proxy").flatten(),
            all: tolerant(endpoint("SOCKS", "socks5h"), "macOS SOCKS proxy").flatten(),
            bypass,
            simple: tolerant(flag("ExcludeSimpleHostnames"), "macOS simple bypass")
                .unwrap_or(false),
        },
        environment: false,
        automatic,
        scope: "current-network",
    })
}

#[link(name = "CFNetwork", kind = "framework")]
unsafe extern "C" {
    static kCFProxyTypeKey: system_configuration::core_foundation::string::CFStringRef;
    static kCFProxyTypeNone: system_configuration::core_foundation::string::CFStringRef;
    static kCFProxyTypeHTTP: system_configuration::core_foundation::string::CFStringRef;
    static kCFProxyTypeHTTPS: system_configuration::core_foundation::string::CFStringRef;
    static kCFProxyTypeSOCKS: system_configuration::core_foundation::string::CFStringRef;
    static kCFProxyHostNameKey: system_configuration::core_foundation::string::CFStringRef;
    static kCFProxyPortNumberKey: system_configuration::core_foundation::string::CFStringRef;
}
fn proxy_dictionary(value: &CFType) -> Option<CFDictionary<CFString, CFType>> {
    // Core Foundation's runtime type ID covers only the dictionary, not
    // its generic parameters. CFNetwork documents every proxy entry as a
    // CFDictionary with CFString keys and CFType values. Check the runtime
    // dictionary type, then retain it under that documented signature.
    let dict = value.downcast::<CFDictionary>()?;
    Some(unsafe { CFDictionary::wrap_under_get_rule(dict.as_concrete_TypeRef()) })
}
fn parse_proxies(proxies: &CFArray<CFType>) -> Result<Option<Url>, RouteError> {
    for value in proxies.iter() {
        let Some(dict) = proxy_dictionary(&value) else {
            continue;
        };
        let key = |raw| unsafe { CFString::wrap_under_get_rule(raw) };
        let kind = dict
            .find(key(unsafe { kCFProxyTypeKey }))
            .and_then(|v| v.downcast::<CFString>());
        if kind.as_ref() == Some(&key(unsafe { kCFProxyTypeNone })) {
            return Ok(None);
        }
        let scheme = if kind.as_ref() == Some(&key(unsafe { kCFProxyTypeSOCKS })) {
            "socks5h"
        } else if kind.as_ref() == Some(&key(unsafe { kCFProxyTypeHTTP }))
            || kind.as_ref() == Some(&key(unsafe { kCFProxyTypeHTTPS }))
        {
            "http"
        } else {
            continue;
        };
        let Some(h) = dict
            .find(key(unsafe { kCFProxyHostNameKey }))
            .and_then(|v| v.downcast::<CFString>())
        else {
            continue;
        };
        let h = h.to_string();
        let Some(port) = dict
            .find(key(unsafe { kCFProxyPortNumberKey }))
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|v| v.to_i32())
        else {
            continue;
        };
        let host = if h.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{h}]")
        } else {
            h
        };
        return proxy_url(&format!("{scheme}://{host}:{port}")).map(Some);
    }

    Err(RouteError::Discovery)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_array_skips_missing_host_or_port_and_keeps_later_routes() {
        let key = |raw| unsafe { CFString::wrap_under_get_rule(raw) };
        let http = (
            key(unsafe { kCFProxyTypeKey }),
            key(unsafe { kCFProxyTypeHTTP }).as_CFType(),
        );
        let host = (
            key(unsafe { kCFProxyHostNameKey }),
            CFString::new("fixture.invalid").as_CFType(),
        );
        let port = (
            key(unsafe { kCFProxyPortNumberKey }),
            CFNumber::from(8765).as_CFType(),
        );
        let missing_host = CFDictionary::from_CFType_pairs(&[http.clone(), port.clone()]);
        let missing_port = CFDictionary::from_CFType_pairs(&[http.clone(), host.clone()]);
        let valid = CFDictionary::from_CFType_pairs(&[http, host, port]);
        let proxies = CFArray::from_CFTypes(&[
            missing_host.as_CFType(),
            missing_port.as_CFType(),
            valid.as_CFType(),
        ]);
        let route = parse_proxies(&proxies).unwrap().unwrap();
        assert_eq!(route.host_str(), Some("fixture.invalid"));
        assert_eq!(route.port(), Some(8765));
        let direct = CFDictionary::from_CFType_pairs(&[(
            key(unsafe { kCFProxyTypeKey }),
            key(unsafe { kCFProxyTypeNone }).as_CFType(),
        )]);
        assert!(
            parse_proxies(&CFArray::from_CFTypes(&[
                missing_port.as_CFType(),
                direct.as_CFType()
            ]))
            .unwrap()
            .is_none()
        );
        assert!(parse_proxies(&CFArray::from_CFTypes(&[missing_host.as_CFType()])).is_err());
    }

    #[test]
    fn native_dictionary_reads_socks_bypass_and_ignores_unrelated_keys() {
        let exceptions =
            CFArray::from_CFTypes(&[CFString::new("*.internal"), CFString::new("169.254/16")]);
        let values = CFDictionary::from_CFType_pairs(&[
            (CFString::new("SOCKSEnable"), CFNumber::from(1).as_CFType()),
            (
                CFString::new("SOCKSProxy"),
                CFString::new("proxy.test").as_CFType(),
            ),
            (CFString::new("SOCKSPort"), CFNumber::from(1080).as_CFType()),
            (CFString::new("ExceptionsList"), exceptions.as_CFType()),
            (
                CFString::new("ExcludeSimpleHostnames"),
                CFNumber::from(1).as_CFType(),
            ),
            (
                CFString::new("UnrelatedFutureSetting"),
                CFString::new("ignored").as_CFType(),
            ),
        ]);
        let policy = parse(&values).unwrap();
        assert_eq!(policy.settings.all.as_ref().unwrap().scheme(), "socks5h");
        for url in [
            "https://api.internal/",
            "http://169.254.3.4/",
            "http://intranet/",
        ] {
            assert!(policy.bypass(&Url::parse(url).unwrap()))
        }
        assert_eq!(
            policy
                .static_route(&Url::parse("https://public.test/").unwrap())
                .unwrap()
                .host_str(),
            Some("proxy.test")
        );
    }
    #[test]
    fn automatic_configuration_is_deferred_to_system_resolver() {
        let empty = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
        assert!(parse(&empty).unwrap().settings.all.is_none());
        let automatic = CFDictionary::from_CFType_pairs(&[(
            CFString::new("ProxyAutoConfigEnable"),
            CFNumber::from(1).as_CFType(),
        )]);
        assert!(parse(&automatic).unwrap().automatic.is_some());
    }
}

// CFNetwork owns PAC/WPAD discovery and script execution. A private native
// worker runloop is cancelled on timeout; it never sends the business request.
pub(super) fn resolve(target: &str) -> Result<Option<Url>, RouteError> {
    resolve_with_pac(target, None)
}
fn resolve_with_pac(target: &str, override_pac: Option<&str>) -> Result<Option<Url>, RouteError> {
    use std::ffi::c_void;
    use system_configuration::core_foundation::{
        array::CFArrayRef,
        base::{CFRelease, CFTypeRef},
        dictionary::CFDictionaryRef,
        error::CFErrorRef,
        runloop::*,
        string::CFStringRef,
        url::{CFURL, CFURLCreateWithString, CFURLRef},
    };
    #[repr(C)]
    struct Context {
        version: isize,
        info: *mut c_void,
        retain: Option<unsafe extern "C" fn(*const c_void) -> *const c_void>,
        release: Option<unsafe extern "C" fn(*const c_void)>,
        description: Option<unsafe extern "C" fn(*const c_void) -> CFStringRef>,
    }
    #[link(name = "CFNetwork", kind = "framework")]
    unsafe extern "C" {
        static kCFProxyAutoConfigurationURLKey: CFStringRef;
        fn CFNetworkCopySystemProxySettings() -> CFDictionaryRef;
        fn CFNetworkCopyProxiesForURL(url: CFURLRef, settings: CFDictionaryRef) -> CFArrayRef;
        fn CFNetworkExecuteProxyAutoConfigurationURL(
            pac: CFURLRef,
            target: CFURLRef,
            callback: extern "C" fn(*mut c_void, CFArrayRef, CFErrorRef),
            context: *mut Context,
        ) -> CFRunLoopSourceRef;
    }
    extern "C" fn done(info: *mut c_void, proxies: CFArrayRef, error: CFErrorRef) {
        let output = unsafe { &mut *(info as *mut Option<Result<Option<Url>, RouteError>>) };
        *output = Some(if !error.is_null() || proxies.is_null() {
            Err(RouteError::Discovery)
        } else {
            parse_proxies(&unsafe { CFArray::<CFType>::wrap_under_get_rule(proxies) })
        });
    }
    let raw = unsafe {
        CFURLCreateWithString(
            std::ptr::null(),
            CFString::new(target).as_concrete_TypeRef(),
            std::ptr::null(),
        )
    };
    if raw.is_null() {
        return Err(RouteError::Discovery);
    }
    let target = unsafe { CFURL::wrap_under_create_rule(raw) };
    unsafe {
        let proxies = if let Some(pac) = override_pac {
            let raw = CFURLCreateWithString(
                std::ptr::null(),
                CFString::new(pac).as_concrete_TypeRef(),
                std::ptr::null(),
            );
            if raw.is_null() {
                return Err(RouteError::Discovery);
            }
            let pac = CFURL::wrap_under_create_rule(raw);
            CFArray::from_CFTypes(&[CFDictionary::from_CFType_pairs(&[(
                CFString::wrap_under_get_rule(kCFProxyAutoConfigurationURLKey),
                pac.as_CFType(),
            )])
            .as_CFType()])
        } else {
            let raw = CFNetworkCopySystemProxySettings();
            if raw.is_null() {
                return Err(RouteError::Discovery);
            }
            let settings = CFDictionary::<CFString, CFType>::wrap_under_create_rule(raw);
            let raw = CFNetworkCopyProxiesForURL(
                target.as_concrete_TypeRef(),
                settings.as_concrete_TypeRef(),
            );
            if raw.is_null() {
                return Err(RouteError::Discovery);
            }
            CFArray::<CFType>::wrap_under_create_rule(raw)
        };
        for value in proxies.iter() {
            let Some(dict) = proxy_dictionary(&value) else {
                continue;
            };
            let Some(pac) = dict
                .find(CFString::wrap_under_get_rule(
                    kCFProxyAutoConfigurationURLKey,
                ))
                .and_then(|v| v.downcast::<CFURL>())
            else {
                continue;
            };
            let mut result: Option<Result<Option<Url>, RouteError>> = None;
            let mut context = Context {
                version: 0,
                info: (&mut result as *mut Option<Result<Option<Url>, RouteError>>).cast(),
                retain: None,
                release: None,
                description: None,
            };
            let source = CFNetworkExecuteProxyAutoConfigurationURL(
                pac.as_concrete_TypeRef(),
                target.as_concrete_TypeRef(),
                done,
                &mut context,
            );
            if source.is_null() {
                return Err(RouteError::Discovery);
            }
            let runloop = CFRunLoopGetCurrent();
            CFRunLoopAddSource(runloop, source, kCFRunLoopDefaultMode);
            let until = Instant::now() + Duration::from_secs(5);
            while result.is_none() && Instant::now() < until {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 1);
            }
            CFRunLoopSourceInvalidate(source);
            CFRunLoopRemoveSource(runloop, source, kCFRunLoopDefaultMode);
            CFRelease(source as CFTypeRef);
            return result.unwrap_or(Err(RouteError::Timeout));
        }
        parse_proxies(&proxies)
    }
}

#[cfg(test)]
mod pac_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn native_cfnetwork_executes_private_pac_without_changing_system_proxy() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("fixture.pac");
        std::fs::write(
            &path,
            "function FindProxyForURL(url, host) { return host == 'direct.invalid' ? 'DIRECT' : 'PROXY fixture.invalid:8765'; }",
        )
        .unwrap();
        // CFNetwork's URL executor on current macOS rejects file:// PAC
        // with -1002 (unsupported URL). Serve the private fixture over
        // loopback HTTP, as for a normal system PAC URL. The target URLs
        // are synthetic inputs to evaluation, not business HTTP requests.
        let script = std::fs::read(&path).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let pac = format!("http://{}/fixture.pac", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0; 4096];
                if stream.read(&mut request).await.unwrap_or(0) == 0 {
                    continue;
                }
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    script.len()
                );
                if stream.write_all(header.as_bytes()).await.is_ok() {
                    let _ = stream.write_all(&script).await;
                }
            }
        });
        let proxy = {
            let pac = pac.clone();
            tokio::task::spawn_blocking(move || {
                resolve_with_pac("https://proxy.invalid/", Some(&pac))
            })
            .await
            .unwrap()
            .unwrap()
            .unwrap()
        };
        assert_eq!(proxy.host_str(), Some("fixture.invalid"));
        assert_eq!(proxy.port(), Some(8765));
        assert!(
            tokio::task::spawn_blocking(move || {
                resolve_with_pac("https://direct.invalid/", Some(&pac))
            })
            .await
            .unwrap()
            .unwrap()
            .is_none()
        );
        server.abort();
    }
}
