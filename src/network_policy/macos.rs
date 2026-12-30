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
    if flag("ProxyAutoConfigEnable")? || flag("ProxyAutoDiscoveryEnable")? {
        return Err(RouteError::UnsupportedAutomatic);
    }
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
    let bypass = match values.find(CFString::new("ExceptionsList")) {
        None => Vec::new(),
        Some(v) => {
            let array = v.downcast::<CFArray>().ok_or(RouteError::Discovery)?;
            array
                .iter()
                .map(|v| {
                    unsafe { CFType::wrap_under_get_rule(*v) }
                        .downcast::<CFString>()
                        .ok_or(RouteError::Discovery)
                        .and_then(|s| Rule::parse(&s.to_string(), false))
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    Ok(Policy {
        settings: Settings {
            http: endpoint("HTTP", "http")?,
            https: endpoint("HTTPS", "http")?,
            all: endpoint("SOCKS", "socks5h")?,
            bypass,
            simple: flag("ExcludeSimpleHostnames")?,
        },
        environment: false,
        automatic: None,
        scope: "current-network",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn unsupported_automatic_is_distinct_from_no_proxy() {
        let empty = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
        assert!(parse(&empty).unwrap().settings.all.is_none());
        let automatic = CFDictionary::from_CFType_pairs(&[(
            CFString::new("ProxyAutoConfigEnable"),
            CFNumber::from(1).as_CFType(),
        )]);
        assert!(matches!(
            parse(&automatic),
            Err(RouteError::UnsupportedAutomatic)
        ));
    }
}
