//! Offline, certificate-verified proxy fixture; no production trust changes.
use super::*;
use hyper_util::client::proxy::matcher::Matcher;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::io::{Read, Write};

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

fn head(stream: &mut impl Read) -> String {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        assert!(bytes.len() < 8192);
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    String::from_utf8(bytes).unwrap()
}

pub(in crate::mcp) fn tls_proxy(
    scheme: &str,
    response: &'static [u8],
) -> (WireClient, std::thread::JoinHandle<(String, String)>) {
    let ca =
        CertificateDer::from(include_bytes!("../../tests/fixtures/mcp-proxy-tls/ca.der").to_vec());
    let cert = CertificateDer::from(
        include_bytes!("../../tests/fixtures/mcp-proxy-tls/server.der").to_vec(),
    );
    let key = PrivatePkcs8KeyDer::from(
        include_bytes!("../../tests/fixtures/mcp-proxy-tls/server-key.der").to_vec(),
    );
    let mut roots = rustls::RootCertStore::empty();
    roots.add(ca).unwrap();
    let tls = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let server = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .unwrap(),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let proxy = Arc::new(ProxySelection::OS(
        Matcher::builder()
            .https(format!("{scheme}://{address}"))
            .build(),
    ));
    let upstream = HttpsConnectorBuilder::new()
        .with_tls_config(tls.clone())
        .https_or_http()
        .enable_http1()
        .build();
    let connector = HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_only()
        .enable_http1()
        .wrap_connector(ProxyConnector {
            proxy: proxy.clone(),
            upstream,
        });
    let client = WireClient::Public(Arc::new(PublicClient {
        direct: Client::builder().no_proxy().build().unwrap(),
        scoped: None,
        proxy,
        proxied: HyperClient::builder(TokioExecutor::new())
            .retry_canceled_requests(false)
            .build(connector),
    }));
    let secure_proxy = scheme == "https";
    let worker = std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut hop: Box<dyn Stream> = if secure_proxy {
            Box::new(rustls::StreamOwned::new(
                rustls::ServerConnection::new(server.clone()).unwrap(),
                tcp,
            ))
        } else {
            Box::new(tcp)
        };
        let connect = head(&mut hop);
        hop.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .unwrap();
        hop.flush().unwrap();
        let mut origin =
            rustls::StreamOwned::new(rustls::ServerConnection::new(server).unwrap(), hop);
        let request = head(&mut origin);
        origin.write_all(response).unwrap();
        origin.flush().unwrap();
        (connect, request)
    });
    (client, worker)
}
