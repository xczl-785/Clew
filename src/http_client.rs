//! Shared HTTP transport setup; keep platform proxy discovery out of model and auth logic.
use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use reqwest::ClientBuilder;

/// A frozen copy of Clew's effective proxy selection, also used by guarded
/// transports that must supply a separate validated CONNECT authority.
pub(crate) enum ProxySelection {
    OS(Matcher),
    #[cfg(windows)]
    Windows(WindowsProxy),
}

impl ProxySelection {
    pub(crate) fn current() -> Self {
        #[cfg(windows)]
        if let Some(settings) = windows_proxy_settings() {
            return Self::Windows(settings);
        }
        Self::OS(Matcher::from_system())
    }

    pub(crate) fn match_url(&self, uri: &http::Uri) -> Option<Intercept> {
        match self {
            Self::OS(matcher) => matcher.intercept(uri),
            #[cfg(windows)]
            Self::Windows(settings) => {
                let url = reqwest::Url::parse(&uri.to_string()).ok()?;
                let address = settings.address(&url)?;
                Matcher::builder().all(address).build().intercept(uri)
            }
        }
    }
}

pub fn http_client_builder() -> ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(windows)]
    if let Some(settings) = windows_proxy_settings() {
        return builder.proxy(reqwest::Proxy::custom(move |url| settings.address(url)));
    }
    builder
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Default)]
enum RouteOrigin {
    #[default]
    System,
    Environment,
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct ProxyRoutes {
    http: Option<String>,
    https: Option<String>,
    http_origin: RouteOrigin,
    https_origin: RouteOrigin,
}
#[cfg(any(windows, test))]
fn parse_windows_routes(server: &str) -> ProxyRoutes {
    let per_protocol = server.split(';').any(|part| {
        part.split_once('=').is_some_and(|(key, _)| {
            matches!(
                key.trim().to_ascii_lowercase().as_str(),
                "http" | "https" | "ftp" | "socks"
            )
        })
    });
    if !per_protocol {
        let address = (!server.trim().is_empty()).then(|| server.trim().to_owned());
        return ProxyRoutes {
            http: address.clone(),
            https: address,
            ..ProxyRoutes::default()
        };
    }
    let mut routes = ProxyRoutes::default();
    for part in server.split(';') {
        if let Some((scheme, address)) = part.split_once('=') {
            let address = (!address.trim().is_empty()).then(|| address.trim().to_owned());
            match scheme.trim().to_ascii_lowercase().as_str() {
                "http" => routes.http = address,
                "https" => routes.https = address,
                _ => {}
            }
        }
    }
    routes
}

#[cfg(any(windows, test))]
fn overlay_environment(
    system: ProxyRoutes,
    environment: ProxyRoutes,
    all: Option<String>,
) -> ProxyRoutes {
    let http = environment.http.or_else(|| all.clone());
    let https = environment.https.or(all);
    ProxyRoutes {
        http_origin: if http.is_some() {
            RouteOrigin::Environment
        } else {
            RouteOrigin::System
        },
        https_origin: if https.is_some() {
            RouteOrigin::Environment
        } else {
            RouteOrigin::System
        },
        http: http.or(system.http),
        https: https.or(system.https),
    }
}

#[cfg(windows)]
fn windows_proxy_settings() -> Option<WindowsProxy> {
    // Keep CGI's HTTP_PROXY protection under reqwest's ownership.
    if std::env::var_os("REQUEST_METHOD").is_some() {
        return None;
    }
    let settings = windows_registry::CURRENT_USER
        .open("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .ok()?;
    if settings.get_u32("ProxyEnable").unwrap_or(0) == 0 {
        return None;
    }
    let server = settings.get_string("ProxyServer").ok()?;
    let env = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            std::env::var(key)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
    };
    let routes = overlay_environment(
        parse_windows_routes(&server),
        ProxyRoutes {
            http: env(&["HTTP_PROXY", "http_proxy"]),
            https: env(&["HTTPS_PROXY", "https_proxy"]),
            ..ProxyRoutes::default()
        },
        env(&["ALL_PROXY", "all_proxy"]),
    );
    let no_proxy = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .ok();
    let bypass = if no_proxy.is_some() {
        String::new()
    } else {
        settings.get_string("ProxyOverride").unwrap_or_default()
    };
    Some(WindowsProxy::new(routes, bypass, no_proxy))
}

#[cfg(any(windows, test))]
pub(crate) struct WindowsProxy {
    routes: ProxyRoutes,
    bypass: String,
    bypass_matcher: Option<Matcher>,
}

#[cfg(any(windows, test))]
impl WindowsProxy {
    fn new(routes: ProxyRoutes, bypass: String, no_proxy: Option<String>) -> Self {
        // reqwest's custom proxy matcher doesn't apply NoProxy itself.
        let bypass_matcher = no_proxy.map(|rules| {
            Matcher::builder()
                .all("http://unused-proxy.invalid:1")
                .no(rules)
                .build()
        });
        Self {
            routes,
            bypass,
            bypass_matcher,
        }
    }

    fn address(&self, url: &reqwest::Url) -> Option<String> {
        let (address, origin) = match url.scheme() {
            "http" => (&self.routes.http, self.routes.http_origin),
            "https" => (&self.routes.https, self.routes.https_origin),
            _ => return None,
        };
        if matches!(origin, RouteOrigin::System) && system_bypasses(&self.bypass, url) {
            return None;
        }
        if let Some(matcher) = &self.bypass_matcher {
            let uri = url.as_str().parse().ok()?;
            matcher.intercept(&uri)?;
        }
        address.clone()
    }
}

#[cfg(test)]
fn proxy_for_routes(
    routes: ProxyRoutes,
    bypass: String,
    no_proxy: Option<String>,
) -> reqwest::Proxy {
    let settings = WindowsProxy::new(routes, bypass, no_proxy);
    reqwest::Proxy::custom(move |url| settings.address(url))
}

#[cfg(any(windows, test))]
fn system_bypasses(patterns: &str, url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    let host_port = format!("{host}:{}", url.port_or_known_default().unwrap_or(0));
    patterns
        .split(';')
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
        .any(|pattern| {
            if pattern.eq_ignore_ascii_case("<local>") {
                !host.contains('.')
            } else {
                let pattern = pattern.to_ascii_lowercase();
                wildcard_match(pattern.as_bytes(), host.as_bytes())
                    || wildcard_match(pattern.as_bytes(), host_port.as_bytes())
            }
        })
}

#[cfg(any(windows, test))]
fn wildcard_match(pattern: &[u8], value: &[u8]) -> bool {
    let (mut p, mut v, mut star, mut resume) = (0, 0, None, 0);
    while v < value.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == value[v]) {
            p += 1;
            v += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star = Some(p);
            p += 1;
            resume = v;
        } else if let Some(previous) = star {
            resume += 1;
            v = resume;
            p = previous + 1;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_per_protocol_proxy_selects_the_destination_scheme() {
        let routes = super::parse_windows_routes(
            "http=one.invalid:8080;https=two.invalid:7890;ftp=unused.invalid:1",
        );
        assert_eq!(routes.http.as_deref(), Some("one.invalid:8080"));
        assert_eq!(routes.https.as_deref(), Some("two.invalid:7890"));
    }

    #[test]
    fn environment_overrides_system_per_scheme_and_single_proxy_remains_valid() {
        let system = parse_windows_routes("http=one.invalid:1; HTTPS=two.invalid:2");
        let routes = overlay_environment(
            system,
            ProxyRoutes {
                http: None,
                https: Some("http://environment.invalid:3".to_owned()),
                ..ProxyRoutes::default()
            },
            Some("socks5h://all.invalid:4".to_owned()),
        );
        assert_eq!(routes.http.as_deref(), Some("socks5h://all.invalid:4"));
        assert_eq!(
            routes.https.as_deref(),
            Some("http://environment.invalid:3")
        );
        let single = parse_windows_routes(" http://proxy.invalid:8080 ");
        assert_eq!(single.http, single.https);
        assert_eq!(single.http.as_deref(), Some("http://proxy.invalid:8080"));
        assert!(parse_windows_routes("https=two.invalid:2").http.is_none());
    }

    #[test]
    fn windows_bypass_rules_support_local_names_wildcards_ports_and_no_false_matches() {
        let rules = "<local>;*.INTERNAL;10.*;specific.invalid:8443";
        for url in [
            "http://intranet/",
            "https://api.internal/",
            "http://10.2.3.4/",
            "https://specific.invalid:8443/",
        ] {
            assert!(system_bypasses(rules, &reqwest::Url::parse(url).unwrap()));
        }
        for url in [
            "https://notinternal.invalid/",
            "https://specific.invalid/",
            "https://auth.openai.com/",
        ] {
            assert!(!system_bypasses(rules, &reqwest::Url::parse(url).unwrap()));
        }
    }

    fn proxy_server(connect: bool) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let start = std::time::Instant::now();
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && start.elapsed() < std::time::Duration::from_secs(3) =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(5))
                    }
                    Err(error) => panic!("proxy was not reached: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                let mut buffer = [0; 1024];
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                request.extend_from_slice(&buffer[..count]);
            }
            stream
                .write_all(if connect {
                    b"HTTP/1.1 403 Denied\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                })
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        (address, worker)
    }

    #[tokio::test]
    async fn environment_proxy_is_not_overridden_by_windows_bypass_rules() {
        let (address, worker) = proxy_server(false);
        let routes = overlay_environment(
            parse_windows_routes("http=127.0.0.1:1;https=127.0.0.1:1"),
            ProxyRoutes {
                http: Some(address),
                ..ProxyRoutes::default()
            },
            None,
        );
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(2))
            .proxy(proxy_for_routes(routes, "*".to_owned(), None))
            .build()
            .unwrap();
        assert_eq!(
            client
                .get("http://fixture.invalid/environment-route")
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert!(
            worker
                .join()
                .unwrap()
                .starts_with("GET http://fixture.invalid/environment-route ")
        );
    }

    #[tokio::test]
    async fn actual_requests_choose_http_and_https_proxy_and_honor_bypass() {
        let (http, http_worker) = proxy_server(false);
        let (https, https_worker) = proxy_server(true);
        let routes = parse_windows_routes(&format!("http={http};https={https}"));
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(2))
            .proxy(proxy_for_routes(routes, String::new(), None))
            .build()
            .unwrap();
        assert_eq!(
            client
                .get("http://fixture.invalid/path")
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert!(
            client
                .get("https://fixture.invalid/path")
                .send()
                .await
                .is_err()
        );
        assert!(
            http_worker
                .join()
                .unwrap()
                .starts_with("GET http://fixture.invalid/path ")
        );
        assert!(
            https_worker
                .join()
                .unwrap()
                .starts_with("CONNECT fixture.invalid:443 ")
        );
        let (local, worker) = proxy_server(false);
        let routes = parse_windows_routes("http=127.0.0.1:1;https=127.0.0.1:1");
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(2))
            .proxy(proxy_for_routes(routes, "127.*".to_owned(), None))
            .build()
            .unwrap();
        assert_eq!(
            client
                .get(format!("{local}/local"))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert!(worker.join().unwrap().starts_with("GET /local "));
        let (local, worker) = proxy_server(false);
        let routes = parse_windows_routes("http=127.0.0.1:1;https=127.0.0.1:1");
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(2))
            .proxy(proxy_for_routes(
                routes,
                String::new(),
                Some("127.0.0.1".to_owned()),
            ))
            .build()
            .unwrap();
        assert_eq!(
            client
                .get(format!("{local}/environment-bypass"))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert!(
            worker
                .join()
                .unwrap()
                .starts_with("GET /environment-bypass ")
        );
    }
}
