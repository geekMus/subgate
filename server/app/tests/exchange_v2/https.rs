//! Loopback TLS front end for B. Inspect the actual exchange, including the receipt,
//! rather than inferring the wire contract from what B passes to its converter.
use super::*;
use axum::http::Uri;
use bytes::Bytes;
use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, rustls, server::TlsStream};

pub(super) struct TlsListener(TcpListener, TlsAcceptor);

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (stream, addr) = self.0.accept().await.unwrap();
        (self.1.accept(stream).await.unwrap(), addr)
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.0.local_addr()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    V2(&'static str),
    Missing,
    BadReceipt,
    V1Only,
}

impl Mode {
    pub(super) fn target(self) -> &'static str {
        match self {
            Self::V2(target) => target,
            Self::Missing | Self::V1Only | Self::BadReceipt => "clash",
        }
    }
}

#[derive(Clone)]
struct Relay {
    mode: Mode,
    public: String,
    client: Client,
    seen: Share<Vec<String>>,
}

async fn relay(
    State(peer): State<Relay>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if peer.mode == Mode::Missing {
        if uri.query().is_some()
            || !matches!(
                uri.path(),
                "/api/exchange/v2/capabilities" | "/api/exchange/v1/capabilities"
            )
        {
            peer.seen.lock().unwrap().push("unexpected forward".into());
        }
        return StatusCode::NOT_FOUND.into_response();
    }
    assert!(uri.query().is_none());
    for value in headers.values() {
        assert_anonymous(value.to_str().unwrap());
    }
    let path = uri.path();
    if peer.mode == Mode::V1Only && path == "/api/exchange/v2/capabilities" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let version = if peer.mode == Mode::V1Only { 1 } else { 2 };
    let base = format!("/api/exchange/v{version}");
    let url = format!("{}{path}", peer.public);
    if method == Method::GET {
        assert_eq!(path, format!("{base}/capabilities"));
        assert!(body.is_empty());
        return Json(ok_json(peer.client.get(url)).await).into_response();
    }
    assert_eq!(method, Method::POST);
    assert_eq!(path, format!("{base}/convert"));
    assert_anonymous(std::str::from_utf8(&body).unwrap());
    let task: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(task["version"], version);
    let target = peer.mode.target();
    assert_eq!(task["target"], target);
    assert_eq!(task["sources"].as_array().unwrap().len(), 1);
    let source = task["sources"][0].as_str().unwrap();
    assert!(crate::node_mask::validate_snapshot_body(source.as_bytes()));
    let res = send(
        peer.client
            .post(url)
            .header(header::CONTENT_TYPE, &headers[header::CONTENT_TYPE])
            .body(body),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    assert!(
        peer.seen
            .lock()
            .unwrap()
            .last()
            .is_some_and(|read| read == source)
    );
    if version == 1 {
        return res.bytes().await.unwrap().into_response();
    }
    assert_eq!(task["cascade"]["via"].as_array().unwrap().len(), 1);
    assert!(task["cascade"]["budgetMs"].as_u64().unwrap() > 0);
    let target_version = (target == "surge").then_some("5");
    assert!(
        task == json!({
            "version": 2, "requestId": task["requestId"], "target": target,
            "targetVersion": target_version, "sources": [source], "cascade":task["cascade"]
        })
    );
    let doc: Value = serde_yaml::from_str(source).unwrap();
    let order: Vec<_> = doc["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(|n| &n["name"])
        .collect();
    let mut receipt: Value = res.json().await.unwrap();
    assert!(
        receipt == json!({"version":2,"requestId":task["requestId"],"target":target,"order":order})
    );
    if peer.mode == Mode::BadReceipt {
        receipt["order"][1] = receipt["order"][0].clone();
    }
    Json(receipt).into_response()
}

pub(super) async fn start(
    public: String,
    mode: Mode,
    seen: Share<Vec<String>>,
) -> (String, Client) {
    let (base, http, listener) = bind().await;
    let app = Router::new().fallback(relay).with_state(Relay {
        public,
        mode,
        seen,
        client: client().build().unwrap(),
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, http)
}

pub(super) async fn bind() -> (String, Client, TlsListener) {
    const HOST: &str = "exchange.test";
    let mut issuer = CertificateParams::new(Vec::<String>::new()).unwrap();
    issuer.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let root_key = KeyPair::generate().unwrap();
    let root = issuer.self_signed(&root_key).unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(vec![HOST.to_owned()])
        .unwrap()
        .signed_by(&key, &root, &root_key)
        .unwrap();
    // The isolated loopback fixture uses the same ring-only dependency as reqwest.
    // rustls 0.23.49 deprecates this provider for lacking post-quantum key exchange.
    #[expect(
        deprecated,
        reason = "test-only ring provider; no production TLS settings changed"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let server = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    let listener = TlsListener(socket, TlsAcceptor::from(Arc::new(server)));
    let http = client()
        .tls_built_in_root_certs(false)
        .add_root_certificate(reqwest::Certificate::from_der(root.der()).unwrap())
        .resolve(HOST, addr)
        .build()
        .unwrap();
    (format!("https://{HOST}:{}", addr.port()), http, listener)
}
