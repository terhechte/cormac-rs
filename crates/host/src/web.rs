//! Explicit, loopback-only browser access. Dropping the owner revokes the link
//! and shuts down the dedicated HTTP runtime, including all upgraded sockets.
use super::*;
use axum::{
    Router,
    extract::{
        Request, State,
        ws::{CloseFrame, Message, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use tower_http::services::ServeFile;

pub struct WebServer {
    link: String,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for WebServer {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Local {
    pub fn set_web_assets(&mut self, dir: PathBuf) {
        self.web_assets = Some(dir);
    }
    pub fn start_web(&mut self, port: u16) -> Result<String, String> {
        if self.web.is_none() {
            let dir = self
                .web_assets
                .as_deref()
                .ok_or("Web assets are unavailable")?;
            self.web = Some(
                self.service
                    .serve_web(dir, port)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(self.web.as_ref().unwrap().link.clone())
    }
}
impl WebAccess for Local {
    fn running(&self) -> bool {
        self.web.is_some() || self.devices.is_some()
    }
    fn link(&mut self) -> Result<String, String> {
        self.start_web(0)
    }
    fn stop(&mut self) {
        self.web = None;
        self.devices = None;
    }
    fn devices(&self) -> Devices {
        self.devices
            .as_ref()
            .map(|s| s.view())
            .unwrap_or_else(|| devices::offline_view(&self.profile))
    }
    fn device_action(&mut self, action: DeviceAction) -> Result<(), String> {
        match action {
            DeviceAction::Enable => {
                if self.devices.is_none() {
                    self.devices = Some(
                        devices::Server::start(self.service.clone(), &self.profile)
                            .map_err(|e| e.to_string())?,
                    );
                }
            }
            DeviceAction::Disable => self.devices = None,
            action => match &self.devices {
                Some(server) => {
                    let revoke = matches!(action, DeviceAction::Revoke(_));
                    if let Err(error) = server.act(action) {
                        if revoke {
                            // A failed write leaves the old key on disk. Do not let
                            // the disconnected peer immediately reconnect with it.
                            self.devices = None;
                            return Err(format!(
                                "Remote stopped. Retry revocation before enabling it again. {error}"
                            ));
                        }
                        return Err(error);
                    }
                }
                None => devices::offline_action(&self.profile, action)?,
            },
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Browser {
    service: Service,
    authority: String,
    key: String,
}
impl Service {
    pub fn serve_web(&self, dir: &Path, port: u16) -> std::io::Result<WebServer> {
        use std::{
            io::Error,
            net::{Ipv4Addr, TcpListener},
        };
        let js = dir.join("cormac.js");
        let wasm = dir.join("cormac_bg.wasm");
        if !js.is_file() || !wasm.is_file() {
            return Err(Error::other(
                "Web client missing. Rebuild with ./scripts/make-app-bundle.sh dev --web.",
            ));
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let authority = listener.local_addr()?.to_string();
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)
            .map_err(|_| Error::other("Could not generate private link"))?;
        let key = URL_SAFE_NO_PAD.encode(secret);
        let link = format!("http://{authority}/#{key}");
        let state = Browser {
            service: self.clone(),
            authority,
            key,
        };
        // Only publish these assets. The workspace and the app's profile are never a static root.
        let router = Router::new()
            .route(
                "/",
                get(|| async { Html(include_str!("../../web/static/index.html")) }),
            )
            .route(
                "/icon.png",
                get(|| async {
                    (
                        [("content-type", "image/png")],
                        include_bytes!("../../web/static/icon.png").as_slice(),
                    )
                }),
            )
            .route(
                "/boot.js",
                get(|| async {
                    (
                        [("content-type", "text/javascript")],
                        include_str!("../../web/static/boot.js"),
                    )
                }),
            )
            .route(
                "/mobile.js",
                get(|| async {
                    (
                        [("content-type", "text/javascript")],
                        include_str!("../../web/static/mobile.js"),
                    )
                }),
            )
            .route(
                "/browser.js",
                get(|| async {
                    (
                        [("content-type", "text/javascript")],
                        include_str!("../../web/static/browser.js"),
                    )
                }),
            )
            .route(
                "/browser.css",
                get(|| async {
                    (
                        [("content-type", "text/css")],
                        include_str!("../../web/static/browser.css"),
                    )
                }),
            )
            .route(
                "/pair.js",
                get(|| async {
                    (
                        [("content-type", "text/javascript")],
                        include_str!("../../web/static/pair.js"),
                    )
                }),
            )
            .route_service("/link.js", ServeFile::new(dir.join("link.js")))
            .route_service(
                "/link_bg.wasm",
                ServeFile::new(dir.join("link_bg.wasm")).precompressed_gzip(),
            )
            .route("/v1/browser/{pane}", get(browser_upgrade))
            .route_service("/cormac.js", ServeFile::new(js))
            .route_service("/cormac_bg.wasm", ServeFile::new(wasm).precompressed_gzip())
            .route("/v1/ws", get(upgrade))
            .layer(middleware::from_fn_with_state(state.clone(), secure))
            .with_state(state);
        let (stop, rx) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let thread = std::thread::Builder::new()
            .name("Cormac web".into())
            .spawn(move || {
                runtime.block_on(async move {
                    tokio::select! {
                        _ = rx => {}
                        result = axum::serve(listener,router).into_future() => {
                            if let Err(e) = result { eprintln!("Web server stopped: {e}") }
                        }
                    }
                });
                runtime.shutdown_timeout(Duration::from_millis(300));
            })?;
        Ok(WebServer {
            link,
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}
impl WebServer {
    pub fn link(&self) -> &str {
        &self.link
    }
}

async fn secure(State(state): State<Browser>, req: Request, next: Next) -> Response {
    if req.headers().get("host").and_then(|v| v.to_str().ok()) != Some(state.authority.as_str()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    let policy = include_str!("../../web/static/policy.txt").trim().replace(
        "connect-src 'self'",
        &format!("connect-src 'self' ws://{}", state.authority),
    );
    res.headers_mut()
        .insert("content-security-policy", policy.parse().unwrap());
    for (name, value) in [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        (
            "permissions-policy",
            "camera=(self), microphone=(), geolocation=()",
        ),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        res.headers_mut()
            .insert(name, axum::http::HeaderValue::from_static(value));
    }
    res
}
async fn upgrade(
    State(state): State<Browser>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    authenticated(state, headers, ws, None)
}

async fn browser_upgrade(
    State(state): State<Browser>,
    axum::extract::Path(pane): axum::extract::Path<Id>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    authenticated(state, headers, ws, Some(pane))
}

fn authenticated(
    state: Browser,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    pane: Option<Id>,
) -> Result<Response, StatusCode> {
    let origin = format!("http://{}", state.authority);
    if headers.get("origin").and_then(|v| v.to_str().ok()) != Some(&origin) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(ws
        .max_message_size(if pane.is_some() { 65536 } else { 1024 * 1024 })
        .on_upgrade(move |mut socket| async move {
            // The fragment never enters HTTP requests, logs, cookies or referrers.
            let auth = tokio::time::timeout(Duration::from_secs(5), socket.recv()).await;
            if !matches!(auth, Ok(Some(Ok(Message::Text(ref t)))) if t.as_str() == state.key) {
                let _ = socket
                    .send(Message::Close(Some(CloseFrame {
                        code: 1008,
                        reason: "Invalid link".into(),
                    })))
                    .await;
                return;
            }
            if let Some(pane) = pane {
                remote::serve(socket.into(), state.service, pane).await;
                return;
            }
            static NEXT_CONNECTION: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(1);
            let id = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
            wire::peer(
                socket.into(),
                state.service,
                format!("web/{id}/{}", state.authority),
            )
            .await
        }))
}
