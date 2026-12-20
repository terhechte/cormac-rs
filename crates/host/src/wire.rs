//! Testable WebSocket adapter. Production native startup never binds a socket.
use super::*;
use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
    routing::get,
};
use serde::Serialize;

#[derive(Clone)]
struct Endpoint {
    service: Service,
    token: String,
}
impl Service {
    /// For explicit, trusted loopback integrations only. No listener is started here.
    pub fn router(&self, token: String) -> Router {
        assert!(!token.is_empty());
        Router::new()
            .route("/v1/ws", get(upgrade))
            .with_state(Endpoint {
                service: self.clone(),
                token,
            })
    }
}
async fn upgrade(
    State(endpoint): State<Endpoint>,
    headers: axum::http::HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, axum::http::StatusCode> {
    if headers.contains_key("origin")
        || headers.get("authorization").and_then(|v| v.to_str().ok())
            != Some(&format!("Bearer {}", endpoint.token))
    {
        return Err(axum::http::StatusCode::UNAUTHORIZED);
    }
    // A reconnecting peer can reuse its client ID for command deduplication.
    let id = headers
        .get("x-cormac-client")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("default");
    if id.len() > 64 {
        return Err(axum::http::StatusCode::BAD_REQUEST);
    }
    let client = format!("ws/{id}");
    Ok(ws
        .max_message_size(1024 * 1024)
        .on_upgrade(move |socket| peer(socket, endpoint.service, client)))
}
#[derive(Serialize)]
enum Packet<'a> {
    Snapshot(u32, &'a Snapshot),
    Reply(&'a Reply),
}
async fn send(socket: &mut WebSocket, p: Packet<'_>) -> bool {
    let Ok(data) = serde_json::to_string(&p) else {
        return false;
    };
    matches!(
        tokio::time::timeout(
            Duration::from_secs(3),
            socket.send(Message::Text(data.into()))
        )
        .await,
        Ok(Ok(()))
    )
}
async fn peer(mut socket: WebSocket, mut service: Service, client: String) {
    let mut frames = service.frames.subscribe();
    let mut input = HashMap::<Id, u64>::new();
    let state = service.states.borrow_and_update().clone();
    if !send(&mut socket, Packet::Snapshot(VERSION, &state)).await {
        return;
    }
    loop {
        tokio::select! {
            changed=service.states.changed()=>{
                if changed.is_err(){break}
                let state=service.states.borrow_and_update().clone();
                if !send(&mut socket,Packet::Snapshot(VERSION,&state)).await{break}
            }
            frame=frames.recv()=>{
                let Ok(frame)=frame else{break};
                if !matches!(tokio::time::timeout(Duration::from_secs(3),socket.send(Message::Binary(frame.encode().into()))).await,Ok(Ok(()))){break}
            }
            msg=socket.recv()=>match msg{
                Some(Ok(Message::Text(text)))=>{
                    let Ok(req)=serde_json::from_str::<Request>(&text) else{break};
                    let (tx,rx)=oneshot::channel();
                    if service.tx.send(Signal::Call(client.clone(),req,tx)).is_err(){break}
                    let Ok(reply)=rx.await else{break};
                    if !send(&mut socket,Packet::Reply(&reply)).await{break}
                }
                Some(Ok(Message::Binary(bytes)))=>{
                    let Some((id,seq,op))=terminal::Frame::request(&bytes)else{break};
                    let next=input.entry(id).or_insert(1);
                    if *next!=seq{break}
                    let (tx,rx)=oneshot::channel();
                    if service.tx.send(Signal::Input(id,op,tx)).is_err()||rx.await!=Ok(true){break}
                    *next+=1;
                }
                Some(Ok(Message::Ping(_)|Message::Pong(_)))=>{}
                _=>break
            }
        }
    }
}
