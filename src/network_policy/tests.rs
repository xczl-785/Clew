use super::*;
fn config(pairs: &[(&str, &str)]) -> Result<Configuration, RouteError> {
    Configuration::read(|key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    })
}
#[tokio::test]
async fn explicit_environment_is_exclusive_and_https_uses_http_fallback() {
    let policy = discover(config(&[("HTTP_PROXY", "http://fixture.invalid:7890")]).unwrap())
        .await
        .unwrap();
    assert_eq!(
        policy
            .static_route(&Url::parse("https://origin.test/path").unwrap())
            .unwrap()
            .as_str(),
        "http://fixture.invalid:7890/"
    );
    assert_eq!(policy.scope, "environment");
    let policy = discover(config(&[("HTTPS_PROXY", "http://fixture.invalid:7890")]).unwrap())
        .await
        .unwrap();
    assert!(
        policy
            .static_route(&Url::parse("http://origin.test/").unwrap())
            .is_none()
    );
}
#[test]
fn blank_uppercase_uses_lowercase_and_invalid_direct_settings_are_ignored() {
    assert_eq!(
        config(&[
            ("HTTP_PROXY", "  "),
            ("http_proxy", " http://proxy.test:80 ")
        ])
        .unwrap()
        .settings
        .http
        .unwrap()
        .host_str(),
        Some("proxy.test")
    );
    assert!(
        config(&[
            ("CLEW_PROXY_MODE", "direct"),
            ("HTTP_PROXY", "broken"),
            ("NO_PROXY", "bad@rule")
        ])
        .unwrap()
        .direct
    );
    assert!(config(&[("CLEW_PROXY_MODE", "secret")]).is_err());
    assert!(
        config(&[("HTTP_PROXY", "http://proxy.test/path")])
            .unwrap()
            .settings
            .http
            .is_none()
    );
}
#[test]
fn bypass_rules_cover_ports_networks_idn_and_system_exactness() {
    for (rule, host, port, expected) in [
        ("169.254/16", "169.254.1.3", 80, true),
        ("[::1]:443", "::1", 443, true),
        ("[::1]:443", "::1", 80, false),
        ("*.internal", "api.internal", 443, true),
        ("<local>", "intranet", 80, true),
        ("<local>", "::1", 80, false),
        ("specific.test:8443", "specific.test", 8443, true),
    ] {
        assert_eq!(
            Rule::parse(rule, false).unwrap().matches(host, port),
            expected,
            "{rule}"
        )
    }
    assert!(
        !Rule::parse("example.test", false)
            .unwrap()
            .matches("api.example.test", 80)
    );
    assert!(
        Rule::parse("example.test", true)
            .unwrap()
            .matches("api.example.test", 80)
    );
    assert!(
        Rule::parse("例子.测试", false)
            .unwrap()
            .matches("xn--fsqu00a.xn--0zwm56d", 443)
    );
}
#[tokio::test]
async fn loopback_never_needs_discovery_and_close_rejects_late_use() {
    let owner = PolicyOwner::new(Err(RouteError::Discovery));
    for address in [
        "http://localhost/",
        "http://127.0.0.2/",
        "https://[::1]/",
        "http://[::ffff:127.0.0.1]/",
    ] {
        assert!(
            owner
                .route(&Url::parse(address).unwrap())
                .await
                .unwrap()
                .is_none()
        )
    }
    assert_eq!(
        owner
            .route(&Url::parse("https://origin.test/").unwrap())
            .await,
        Err(RouteError::Discovery)
    );
    owner.close().await;
    assert_eq!(
        owner.route(&Url::parse("http://localhost/").unwrap()).await,
        Err(RouteError::Closed)
    );
}
#[test]
fn windows_static_and_first_pac_decision_preserve_route() {
    let settings = parse_settings(
        "http=proxy.test:80;socks=proxy.test:1080",
        "<local>;*.internal",
    )
    .unwrap();
    assert_eq!(settings.all.unwrap().scheme(), "socks5h");
    assert_eq!(
        pac_route(
            "PROXY first.test:80; PROXY second.test:80; DIRECT",
            "https://origin.test/a"
        )
        .unwrap()
        .unwrap()
        .host_str(),
        Some("first.test")
    );
    assert!(
        pac_route("DIRECT; PROXY first.test:80", "https://origin.test/a")
            .unwrap()
            .is_none()
    );
    assert!(pac_route("bad proxy input", "https://origin.test/").is_err());
    assert_eq!(
        pac_route("http=one.test:80;https=two.test:80", "https://origin.test/")
            .unwrap()
            .unwrap()
            .host_str(),
        Some("two.test")
    );
}
#[test]
fn cgi_does_not_adopt_http_proxy_and_socks5h_remains_supported() {
    assert!(
        config(&[
            ("REQUEST_METHOD", "GET"),
            ("HTTP_PROXY", "http://attacker.test:80")
        ])
        .unwrap()
        .settings
        .http
        .is_none()
    );
    assert_eq!(
        proxy_url("socks5h://proxy.test:1080").unwrap().scheme(),
        "socks5h"
    );
}

#[tokio::test]
async fn automatic_resolution_is_full_url_shared_and_close_stops_late_routes() {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    fn resolve(_: String, target: String) -> BoxFuture<'static, Result<Option<Url>, RouteError>> {
        async move {
            CALLS.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
            if target.ends_with("/error") {
                return Err(RouteError::Discovery);
            }
            let port = if target.ends_with("/one") { 8001 } else { 8002 };
            Ok(Some(
                Url::parse(&format!("http://proxy.test:{port}")).unwrap(),
            ))
        }
        .boxed()
    }
    let mut owner = PolicyOwner::new(config(&[]));
    owner.resolver = Some(resolve);
    owner.state.lock().unwrap().policy = Some(
        futures::future::ready((
            Instant::now(),
            Ok(Arc::new(Policy {
                settings: Settings::default(),
                environment: false,
                automatic: Some("fixture".into()),
                scope: "test",
            })),
        ))
        .boxed()
        .shared(),
    );
    let one = Url::parse("https://origin.test/one").unwrap();
    let two = Url::parse("https://origin.test/two").unwrap();
    let (a, b, c) = tokio::join!(owner.route(&one), owner.route(&one), owner.route(&two));
    assert_eq!(a, b);
    assert_eq!(a.unwrap().unwrap().port(), Some(8001));
    assert_eq!(c.unwrap().unwrap().port(), Some(8002));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    let error = Url::parse("https://origin.test/error").unwrap();
    assert_eq!(owner.route(&error).await, Ok(None));
    assert_eq!(owner.route(&error).await, Ok(None));
    assert_eq!(CALLS.load(Ordering::SeqCst), 3);
    let late = Url::parse("https://origin.test/late").unwrap();
    let (result, _) = tokio::join!(owner.route(&late), async {
        tokio::time::sleep(Duration::from_millis(2)).await;
        owner.close().await
    });
    assert_eq!(result, Err(RouteError::Closed));
}

#[tokio::test]
async fn diagnostics_never_contain_proxy_credentials() {
    let owner = PolicyOwner::new(config(&[(
        "HTTP_PROXY",
        "http://user:password@proxy.test:8888",
    )]));
    owner
        .route(&Url::parse("http://origin.test/").unwrap())
        .await
        .unwrap();
    let d = owner.diagnostics().unwrap();
    assert_eq!(d.http.as_deref(), Some("http://proxy.test:8888"));
    assert!(!format!("{d:?}").contains("password"));
}

#[tokio::test]
async fn cancelled_callers_do_not_leave_cache_permanently_in_flight() {
    fn resolve(_: String, _: String) -> BoxFuture<'static, Result<Option<Url>, RouteError>> {
        async {
            tokio::task::yield_now().await;
            Ok(None)
        }
        .boxed()
    }
    let mut owner = PolicyOwner::new(config(&[]));
    owner.resolver = Some(resolve);
    owner.state.lock().unwrap().policy = Some(
        futures::future::ready((
            Instant::now(),
            Ok(Arc::new(Policy {
                settings: Settings::default(),
                environment: false,
                automatic: Some("fixture".into()),
                scope: "test",
            })),
        ))
        .boxed()
        .shared(),
    );
    // Each caller abandons the pending request; no caller polls these URLs again.
    for index in 0..256 {
        let url = Url::parse(&format!("https://origin.test/{index}")).unwrap();
        assert!(futures::poll!(owner.route(&url).boxed()).is_pending());
    }
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if owner
                .state
                .lock()
                .unwrap()
                .routes
                .values()
                .all(|f| f.peek().is_some())
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        owner
            .route(&Url::parse("https://origin.test/new").unwrap())
            .await,
        Ok(None)
    );
    let late = Url::parse("https://origin.test/cancel-and-close").unwrap();
    assert!(futures::poll!(owner.route(&late).boxed()).is_pending());
    owner.close().await;
    assert!(owner.state.lock().unwrap().routes.is_empty());
    assert_eq!(owner.route(&late).await, Err(RouteError::Closed));
}

#[test]
fn child_environment_does_not_broaden_system_bypass_rules() {
    let settings = || Settings {
        http: Some(proxy_url("http://proxy.test:80").unwrap()),
        ..Settings::default()
    };
    let mut fixed = settings();
    fixed.bypass = vec![
        Rule::parse("10.1.2.3", false).unwrap(),
        Rule::parse("10/8", false).unwrap(),
    ];
    assert_eq!(child_proxy_env(fixed, vec![]).len(), 2);
    for rule in ["exact.test", "*.internal", "<local>", "host:443"] {
        let mut fixed = settings();
        fixed.bypass = vec![Rule::parse(rule, false).unwrap()];
        assert_eq!(child_proxy_env(fixed, vec![]).len(), 1, "{rule}");
    }
    let inherited = vec![Rule::parse("example.test", true).unwrap()];
    assert_eq!(child_proxy_env(settings(), inherited)[1].1, "example.test");
}

#[test]
fn system_single_character_wildcards_preserve_existing_behavior() {
    let rule = Rule::parse("api?.corp.example", false).unwrap();
    assert!(rule.matches("api1.corp.example", 443));
    assert!(!rule.matches("api12.corp.example", 443));
    assert!(!rule.matches("api.corp.example", 443));
    assert!(Rule::parse("api?.corp.example", true).is_err());
    assert!(
        child_proxy_env(
            Settings {
                http: Some(proxy_url("http://proxy.test:80").unwrap()),
                bypass: vec![rule],
                ..Settings::default()
            },
            vec![]
        )
        .len()
            == 1
    );
}

#[test]
fn timed_out_native_work_remains_bounded_and_does_not_hold_runtime_exit() {
    let workers = Arc::new(NativeWorkers::new(1));
    let (release, wait) = std::sync::mpsc::channel();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    assert_eq!(
        runtime.block_on(workers.run(Duration::from_millis(10), move || {
            wait.recv().unwrap();
            Ok(())
        })),
        Err(RouteError::Timeout)
    );
    // A timed-out OS operation still owns its slot. Repeated retries cannot spawn.
    for _ in 0..300 {
        assert_eq!(
            runtime.block_on(workers.run(Duration::from_millis(1), || Ok(()))),
            Err(RouteError::Timeout)
        );
    }
    let dropping = Instant::now();
    drop(runtime);
    assert!(dropping.elapsed() < Duration::from_secs(1));
    release.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(1);
    while workers.slots.available_permits() != 1 {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    assert_eq!(
        runtime.block_on(workers.run(Duration::from_secs(1), || Ok(()))),
        Ok(())
    );
}

#[tokio::test]
async fn ordinary_native_burst_queues_without_rejecting_ninth_request() {
    let workers = NativeWorkers::new(8);
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls = (0..9).map(|_| {
        let active = active.clone();
        let peak = peak.clone();
        workers.run(Duration::from_secs(1), move || {
            let count = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(count, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(10));
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
    });
    assert!(
        futures::future::join_all(calls)
            .await
            .into_iter()
            .all(|r| r == Ok(()))
    );
    assert!(peak.load(Ordering::SeqCst) <= 8);
}

#[test]
fn short_caller_runtime_drop_cannot_strand_host_route() {
    fn resolve(_: String, _: String) -> BoxFuture<'static, Result<Option<Url>, RouteError>> {
        async {
            tokio::time::sleep(Duration::from_millis(40)).await;
            Ok(None)
        }
        .boxed()
    }
    let host = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_time()
        .build()
        .unwrap();
    let mut owner = PolicyOwner::new(config(&[]));
    owner.host = Some(host.handle().clone());
    owner.resolver = Some(resolve);
    owner.state.lock().unwrap().policy = Some(
        futures::future::ready((
            Instant::now(),
            Ok(Arc::new(Policy {
                settings: Settings::default(),
                environment: false,
                automatic: Some("fixture".into()),
                scope: "test",
            })),
        ))
        .boxed()
        .shared(),
    );
    let url = Url::parse("https://origin.test/short-caller").unwrap();
    {
        let caller = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        caller.block_on(async {
            assert!(
                tokio::time::timeout(Duration::from_millis(5), owner.route(&url))
                    .await
                    .is_err()
            );
        });
    }
    // Never poll this result before checking it; the stable host must settle it.
    host.block_on(async {
        tokio::time::timeout(Duration::from_millis(250), async {
            while owner
                .state
                .lock()
                .unwrap()
                .routes
                .get(url.as_str())
                .unwrap()
                .peek()
                .is_none()
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("abandoned caller stranded host route");
        assert_eq!(owner.route(&url).await, Ok(None));
    });
    // A second caller abandons a different pending route. A third runtime can
    // close the owner without taking over the host timer or re-dispatching.
    let late = Url::parse("https://origin.test/late").unwrap();
    let caller = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    caller.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(5), owner.route(&late))
                .await
                .is_err()
        );
    });
    drop(caller);
    let closer = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    closer.block_on(async {
        tokio::time::timeout(Duration::from_millis(250), owner.close())
            .await
            .unwrap();
        assert_eq!(owner.route(&late).await, Err(RouteError::Closed));
        assert!(owner.state.lock().unwrap().routes.is_empty());
    });
}

#[test]
fn invalid_proxy_and_bypass_entries_do_not_poison_other_settings() {
    let settings_config = config(&[
        ("CLEW_PROXY_MODE", "AuTo"),
        ("HTTP_PROXY", "bad/path"),
        ("HTTPS_PROXY", "proxy.test:8080"),
        ("NO_PROXY", "bad@rule,good.test,10/8"),
    ])
    .unwrap();
    assert!(settings_config.settings.http.is_none());
    assert_eq!(settings_config.settings.https.unwrap().scheme(), "http");
    assert_eq!(settings_config.settings.bypass.len(), 2);
    assert!(config(&[("CLEW_PROXY_MODE", "DIRECT")]).unwrap().direct);
    let settings = parse_settings(
        "http=proxy.test:80;custom=anything;broken;https=bad/path;socks5h=proxy.test:1080",
        "bad@rule;*.internal",
    )
    .unwrap();
    assert!(settings.http.is_some());
    assert!(settings.https.is_none());
    assert_eq!(settings.all.unwrap().scheme(), "socks5h");
    assert_eq!(settings.bypass.len(), 1);
}
#[tokio::test]
async fn successful_policy_expires_and_clears_old_automatic_routes() {
    let owner = PolicyOwner::new(config(&[("HTTP_PROXY", "new.test:8080")]));
    let stale_policy = futures::future::ready((
        Instant::now() - Duration::from_secs(31),
        Ok(Arc::new(Policy {
            settings: Settings {
                http: Some(proxy_url("old.test:80").unwrap()),
                ..Settings::default()
            },
            environment: true,
            automatic: Some("old-pac".into()),
            scope: "old",
        })),
    ))
    .boxed()
    .shared();
    let stale_route =
        futures::future::ready((Instant::now(), Ok(Some(proxy_url("old.test:80").unwrap()))))
            .boxed()
            .shared();
    // Shared::peek() is populated only after the future is polled, just
    // as a production result is settled by the driver.
    let _ = stale_policy.clone().await;
    let _ = stale_route.clone().await;
    {
        let mut state = owner.state.lock().unwrap();
        state.policy = Some(stale_policy);
        state
            .routes
            .insert("http://origin.test/".into(), stale_route);
    }
    assert_eq!(
        owner
            .route(&Url::parse("http://origin.test/").unwrap())
            .await
            .unwrap()
            .unwrap()
            .host_str(),
        Some("new.test")
    );
    assert!(owner.state.lock().unwrap().routes.is_empty());
}
