//! Offline, certificate-verified proxy fixture; no production trust changes.
use super::*;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::io::{Read, Write};
use std::sync::Arc;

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
    let client = WireClient::from(
        Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(format!("{scheme}://{address}")).unwrap())
            .use_preconfigured_tls(tls)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .unwrap(),
    );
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

/// Several real CONNECT + TLS exchanges, including redirects between hosts.
/// The timeout prevents a failed client assertion from stranding a fixture thread.
pub(in crate::mcp) fn tls_redirects(
    responses: Vec<String>,
) -> (Url, std::thread::JoinHandle<Vec<String>>) {
    let cert = CertificateDer::from(
        include_bytes!("../../tests/fixtures/mcp-proxy-tls/server.der").to_vec(),
    );
    let key = PrivatePkcs8KeyDer::from(
        include_bytes!("../../tests/fixtures/mcp-proxy-tls/server-key.der").to_vec(),
    );
    let server = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .unwrap(),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let worker = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for response in responses {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut tcp = loop {
                match listener.accept() {
                    Ok((tcp, _)) => break tcp,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() >= deadline {
                            return requests;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("fixture accept: {error}"),
                }
            };
            tcp.set_nonblocking(false).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            tcp.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            let connect = head(&mut tcp);
            assert!(connect.starts_with("CONNECT "));
            assert!(!connect.to_ascii_lowercase().contains("authorization:"));
            tcp.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
            let mut origin = rustls::StreamOwned::new(
                rustls::ServerConnection::new(server.clone()).unwrap(),
                tcp,
            );
            requests.push(head(&mut origin));
            origin.write_all(response.as_bytes()).unwrap();
            origin.flush().unwrap();
        }
        requests
    });
    (address, worker)
}
