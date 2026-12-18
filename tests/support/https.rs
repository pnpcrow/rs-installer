//! In-process loopback HTTPS endpoint with an ephemeral key scoped to the test.
use anyhow::Result;
use rcgen::{Certificate, CertificateParams, KeyPair};
use rustls::{ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer};
use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::Duration,
};

pub const HOST: &str = "127.0.0.1";

pub fn leaf() -> Result<CertificateParams> {
    Ok(CertificateParams::new(vec![HOST.into()])?)
}

pub struct Server {
    pub addr: SocketAddr,
    pub connections: Arc<AtomicUsize>,
    pub requests: Arc<AtomicUsize>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Server {
    pub fn start(cert: &Certificate, key: &KeyPair, body: &[u8]) -> Result<Self> {
        Self::serve(cert, key, body, false)
    }

    pub fn start_with_retry(cert: &Certificate, key: &KeyPair, body: &[u8]) -> Result<Self> {
        Self::serve(cert, key, body, true)
    }

    fn serve(cert: &Certificate, key: &KeyPair, body: &[u8], retry: bool) -> Result<Self> {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let config = Arc::new(
            ServerConfig::builder_with_provider(Arc::new(provider))
                .with_safe_default_protocol_versions()?
                .with_no_client_auth()
                .with_single_cert(
                    vec![cert.der().clone()],
                    PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
                )?,
        );
        let listener = TcpListener::bind((HOST, 0))?;
        let addr = listener.local_addr()?;
        let connections = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(AtomicUsize::new(0));
        let accepted = connections.clone();
        let received = requests.clone();
        let body = body.to_vec();
        let worker = thread::spawn(move || {
            while let Ok((socket, _)) = listener.accept() {
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                if matches!(socket.peek(&mut [0]), Ok(0)) {
                    break; // Drop wakes the listener with an empty connection.
                }
                accepted.fetch_add(1, SeqCst);
                let session = ServerConnection::new(config.clone()).unwrap();
                let mut tls = StreamOwned::new(session, socket);
                let mut lines = BufReader::new(&mut tls).lines();
                // Clients rejecting this certificate abort before the first HTTP request.
                let Some(Ok(request)) = lines.next() else {
                    continue;
                };
                for line in lines {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let attempt = received.fetch_add(1, SeqCst);
                let path = request.split_whitespace().nth(1).unwrap();
                if retry && attempt == 0 {
                    tls.write_all(
                        b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                } else if let Some(target) = path.strip_prefix("/redirect/") {
                    write!(tls, "HTTP/1.1 302 Found\r\nLocation: https://{target}/ota\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    write!(
                        tls,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    tls.write_all(&body).unwrap();
                }
                tls.flush().unwrap();
            }
        });
        Ok(Self {
            addr,
            connections,
            requests,
            worker: Some(worker),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(TcpStream::connect(self.addr));
        self.worker
            .take()
            .unwrap()
            .join()
            .expect("HTTPS server crashed");
    }
}
