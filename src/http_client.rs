//! Shared HTTP transport setup; keep platform proxy discovery out of model and auth logic.
use base64::Engine;
use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use reqwest::ClientBuilder;

/// A frozen copy of Clew's effective proxy selection, also used by guarded
/// transports that validate the destination separately from the proxy hop.
pub(crate) enum ProxySelection {
    OS(Matcher),
    #[cfg(any(windows, test))]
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
        if loopback_host(uri.host()?) {
            return None;
        }
        match self {
            Self::OS(matcher) => matcher.intercept(uri),
            #[cfg(any(windows, test))]
            Self::Windows(settings) => {
                let url = reqwest::Url::parse(&uri.to_string()).ok()?;
                let address = settings.address(&url)?;
                Matcher::builder().all(address).build().intercept(uri)
            }
        }
    }
}

fn loopback_host(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| match ip {
                std::net::IpAddr::V4(ip) => ip.is_loopback(),
                std::net::IpAddr::V6(ip) => {
                    ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
                }
            })
}

impl ProxySelection {
    fn into_reqwest_proxy(self, remote_dns: bool) -> reqwest::Proxy {
        reqwest::Proxy::custom(move |url| {
            let uri = url.as_str().parse().ok()?;
            let mut hop = reqwest_hop(&self.match_url(&uri)?)?;
            if remote_dns && hop.scheme() == "socks5" {
                // MCP/plugin requests delegate hostname resolution to the user's
                // selected proxy, including a proxy spelled SOCKS5.
                hop.set_scheme("socks5h").ok()?;
            }
            Some(hop)
        })
    }
}

fn reqwest_hop(selected: &Intercept) -> Option<reqwest::Url> {
    // A proxy URI parsed by Matcher isn't necessarily a valid reqwest URL.
    let mut hop = reqwest::Url::parse(&selected.uri().to_string()).ok()?;
    hop.host()?;
    // Matcher strips userinfo and percent-decodes credentials. Restore them
    // in memory without letting reqwest decode any literal %HH a second time.
    let basic;
    let credentials = if let Some(header) = selected.basic_auth() {
        let encoded = header.to_str().ok()?.strip_prefix("Basic ")?;
        basic = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .ok()?,
        )
        .ok()?;
        Some(basic.split_once(':')?)
    } else {
        selected.raw_auth()
    };
    if let Some((user, pass)) = credentials {
        hop.set_username(&user.replace('%', "%25")).ok()?;
        hop.set_password(Some(&pass.replace('%', "%25"))).ok()?;
    }
    Some(hop)
}

pub fn http_client_builder() -> ClientBuilder {
    // Explicit selection disables reqwest's automatic fallback, so a bypass
    // remains direct and a failed configured proxy never falls back to direct.
    http_client_builder_for(ProxySelection::current())
}

pub(crate) fn http_client_builder_for(selection: ProxySelection) -> ClientBuilder {
    reqwest::Client::builder().proxy(selection.into_reqwest_proxy(false))
}

pub(crate) fn plugin_http_client_builder_for(selection: ProxySelection) -> ClientBuilder {
    reqwest::Client::builder().proxy(selection.into_reqwest_proxy(true))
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
fn normalize_proxy_address(address: &str, scheme: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty() {
        None
    } else if address.contains("://") {
        Some(address.to_owned())
    } else {
        Some(format!("{scheme}://{address}"))
    }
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
        let address = normalize_proxy_address(server, "http");
        return ProxyRoutes {
            http: address.clone(),
            https: address,
            ..ProxyRoutes::default()
        };
    }
    let mut routes = ProxyRoutes::default();
    let mut socks = None;
    for part in server.split(';') {
        if let Some((scheme, address)) = part.split_once('=') {
            match scheme.trim().to_ascii_lowercase().as_str() {
                "http" => routes.http = normalize_proxy_address(address, "http"),
                "https" => routes.https = normalize_proxy_address(address, "http"),
                "socks" => socks = normalize_proxy_address(address, "socks5h"),
                _ => {}
            }
        }
    }
    routes.http = routes.http.or_else(|| socks.clone());
    routes.https = routes.https.or(socks);
    routes
}

#[cfg(any(windows, test))]
fn overlay_environment(
    system: ProxyRoutes,
    environment: ProxyRoutes,
    all: Option<String>,
) -> ProxyRoutes {
    let http = environment
        .http
        .or_else(|| all.clone())
        .and_then(|address| normalize_proxy_address(&address, "http"));
    let https = environment
        .https
        .or(all)
        .and_then(|address| normalize_proxy_address(&address, "http"));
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

// Children which only understand proxy environment variables can use the
// registry fallback when its bypass policy is representable. Do not silently
// lose WinINET-specific wildcard or <local> rules and proxy internal names.
#[cfg(windows)]
pub(crate) fn stdio_system_proxy_env() -> Vec<(String, String)> {
    let Some(settings) = windows_proxy_settings() else {
        return Vec::new();
    };
    let bypass = settings
        .bypass
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let part = part
                .strip_prefix("*.")
                .map(|domain| format!(".{domain}"))
                .unwrap_or_else(|| part.to_owned());
            (!part.contains(['*', '?', '<', '>', ',', ' '])).then_some(part)
        })
        .collect::<Option<Vec<_>>>();
    let Some(bypass) = bypass else {
        return Vec::new();
    };
    let mut variables = Vec::new();
    for (name, url, origin) in [
        (
            "HTTP_PROXY",
            settings.routes.http,
            settings.routes.http_origin,
        ),
        (
            "HTTPS_PROXY",
            settings.routes.https,
            settings.routes.https_origin,
        ),
    ] {
        if matches!(origin, RouteOrigin::System)
            && let Some(url) = url
        {
            variables.push((name.to_owned(), url));
        }
    }
    if !variables.is_empty() && !bypass.is_empty() {
        variables.push(("NO_PROXY".to_owned(), bypass.join(",")));
    }
    variables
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
        assert_eq!(routes.http.as_deref(), Some("http://one.invalid:8080"));
        assert_eq!(routes.https.as_deref(), Some("http://two.invalid:7890"));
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
        let routes = parse_windows_routes(&format!(
            "http={};https={}",
            http.strip_prefix("http://").unwrap(),
            https.strip_prefix("http://").unwrap(),
        ));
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
    #[tokio::test]
    async fn windows_socks_only_connects_with_proxy_dns() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let proxy = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; 3];
            stream.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 1, 0]);
            stream.write_all(&[5, 0]).await.unwrap();
            let mut connect = [0; 5];
            stream.read_exact(&mut connect).await.unwrap();
            assert_eq!(connect, [5, 1, 0, 3, 15]);
            let mut destination = [0; 17];
            stream.read_exact(&mut destination).await.unwrap();
            assert_eq!(&destination[..15], b"fixture.invalid");
            assert_eq!(&destination[15..], &[0, 80]);
            stream
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
                .await
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            assert!(request.starts_with(b"GET /registry-socks HTTP/1.1"));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await
                .unwrap();
        });
        let client = http_client_builder_for(ProxySelection::Windows(WindowsProxy::new(
            parse_windows_routes(&format!("socks={address}")),
            String::new(),
            None,
        )))
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .unwrap();
        let response = client
            .get("http://fixture.invalid/registry-socks")
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "ok");
        proxy.await.unwrap();
    }

    #[test]
    fn windows_socks_only_routes_honor_proxy_override() {
        for (server, expected) in [
            ("socks=127.0.0.1:1080", "socks5h://127.0.0.1:1080"),
            ("socks=socks5://127.0.0.1:1080", "socks5://127.0.0.1:1080"),
        ] {
            let selection = ProxySelection::Windows(WindowsProxy::new(
                parse_windows_routes(server),
                "<local>;*.intranet.test;specific.test:443".into(),
                None,
            ));
            for url in ["http://fixture.invalid/", "https://fixture.invalid/"] {
                assert_eq!(
                    selection.match_url(&url.parse().unwrap()).unwrap().uri(),
                    expected
                );
            }
            for url in [
                "http://localname/",
                "https://sub.intranet.test/",
                "https://specific.test/",
            ] {
                assert!(
                    selection.match_url(&url.parse().unwrap()).is_none(),
                    "{url}"
                );
            }
            assert!(
                selection
                    .match_url(&"http://specific.test/".parse().unwrap())
                    .is_some()
            );
        }
    }

    #[test]
    fn windows_bare_proxy_matches_and_socks_is_a_protocol_fallback() {
        let routes = parse_windows_routes("http=127.0.0.1:7890;socks=127.0.0.1:1080");
        assert_eq!(routes.http.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(routes.https.as_deref(), Some("socks5h://127.0.0.1:1080"));
        let selection = ProxySelection::Windows(WindowsProxy::new(
            parse_windows_routes("127.0.0.1:7890"),
            String::new(),
            None,
        ));
        for destination in ["http://fixture.invalid", "https://fixture.invalid"] {
            assert_eq!(
                selection
                    .match_url(&destination.parse().unwrap())
                    .unwrap()
                    .uri(),
                "http://127.0.0.1:7890"
            );
        }
    }

    #[test]
    fn all_proxy_selection_bypasses_loopback_without_dns_guessing() {
        let selection =
            ProxySelection::OS(Matcher::builder().all("http://proxy.invalid:7890").build());
        for url in [
            "http://localhost/",
            "https://LOCALHOST./",
            "http://127.0.0.2/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.2]/",
        ] {
            assert!(
                selection.match_url(&url.parse().unwrap()).is_none(),
                "{url}"
            );
        }
        for url in ["http://localhost.example/", "https://notlocalhost.example/"] {
            assert!(
                selection.match_url(&url.parse().unwrap()).is_some(),
                "{url}"
            );
        }
    }

    #[tokio::test]
    async fn bare_windows_routes_reach_proxy_and_preserve_basic_credentials() {
        let (address, worker) = proxy_server(false);
        let bare = address.strip_prefix("http://").unwrap();
        let selection = ProxySelection::Windows(WindowsProxy::new(
            parse_windows_routes(&format!("us%2540er:p%40ss%3A%2F%2540@{bare}")),
            String::new(),
            None,
        ));
        let client = http_client_builder_for(selection).build().unwrap();
        assert_eq!(
            client
                .get("http://fixture.invalid/bare")
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        let request = worker.join().unwrap();
        assert!(request.starts_with("GET http://fixture.invalid/bare "));
        let auth = request
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| {
                name.eq_ignore_ascii_case("proxy-authorization")
                    .then_some(value.trim())
            });
        let expected = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(b"us%40er:p@ss:/%40")
        );
        assert_eq!(auth, Some(expected.as_str()));
    }

    #[test]
    fn invalid_matcher_hop_is_ignored_without_panicking() {
        let matcher = Matcher::builder().all("http://:80").build();
        let dest = "https://fixture.invalid/".parse().unwrap();
        assert!(
            matcher
                .intercept(&dest)
                .and_then(|selected| reqwest_hop(&selected))
                .is_none()
        );
    }

    #[tokio::test]
    async fn shared_selection_keeps_loopback_direct_and_preserves_no_proxy() {
        let (local, worker) = proxy_server(false);
        let selection = ProxySelection::Windows(WindowsProxy::new(
            parse_windows_routes("127.0.0.1:1"),
            String::new(),
            None,
        ));
        let client = http_client_builder_for(selection).build().unwrap();
        assert_eq!(
            client
                .get(format!("{local}/loopback"))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert!(worker.join().unwrap().starts_with("GET /loopback "));
        let selection = ProxySelection::Windows(WindowsProxy::new(
            parse_windows_routes("127.0.0.1:1"),
            String::new(),
            Some("fixture.invalid".into()),
        ));
        assert!(
            selection
                .match_url(&"https://fixture.invalid/".parse().unwrap())
                .is_none()
        );
    }
    #[tokio::test]
    async fn failed_selected_proxy_never_falls_back_to_direct() {
        let destination = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_address = dead_proxy.local_addr().unwrap();
        drop(dead_proxy);
        let client = http_client_builder_for(ProxySelection::OS(
            Matcher::builder()
                .all(format!("http://{proxy_address}"))
                .build(),
        ))
        .resolve("fixture.invalid", destination.local_addr().unwrap())
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .unwrap();
        assert!(
            client
                .get(format!(
                    "http://fixture.invalid:{}/",
                    destination.local_addr().unwrap().port()
                ))
                .send()
                .await
                .is_err()
        );
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(30), destination.accept())
                .await
                .is_err()
        );
    }
}
