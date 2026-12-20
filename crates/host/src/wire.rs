//! The browser and bearer-token adapters share the same authenticated session.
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
use cormac_link::{BINARY, Reader, TEXT};
use serde::Serialize;

pub(super) enum Socket {
    Local(Box<WebSocket>),
    Peer(iroh::endpoint::SendStream, Reader),
}
impl From<WebSocket> for Socket {
    fn from(ws: WebSocket) -> Self {
        Self::Local(Box::new(ws))
    }
}
impl Socket {
    pub async fn send(&mut self, msg: Message) -> Result<(), ()> {
        match self {
            Self::Local(ws) => ws.send(msg).await.map_err(|_| ()),
            Self::Peer(tx, _) => match msg {
                Message::Text(s) => cormac_link::send(tx, TEXT, s.as_bytes())
                    .await
                    .map_err(|_| ()),
                Message::Binary(b) => cormac_link::send(tx, BINARY, &b).await.map_err(|_| ()),
                _ => Err(()),
            },
        }
    }
    pub async fn recv(&mut self) -> Option<Result<Message, ()>> {
        match self {
            Self::Local(ws) => ws.recv().await.map(|r| r.map_err(|_| ())),
            Self::Peer(_, rx) => match rx.read().await.ok()? {
                (TEXT, b) => Some(
                    String::from_utf8(b)
                        .map(|s| Message::Text(s.into()))
                        .map_err(|_| ()),
                ),
                (BINARY, b) => Some(Ok(Message::Binary(b.into()))),
                _ => None,
            },
        }
    }
}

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
        .on_upgrade(move |socket| peer(socket.into(), endpoint.service, client)))
}
#[derive(Serialize)]
enum Packet<'a> {
    Snapshot(u32, &'a Snapshot),
    Reply(&'a Reply),
}
async fn send(socket: &mut Socket, p: Packet<'_>) -> bool {
    let Ok(data) = serde_json::to_string(&p) else {
        return false;
    };
    // Allow a large initial snapshot or preview to cross a slower relay.
    let budget = match socket {
        Socket::Peer(..) => Duration::from_secs(60),
        Socket::Local(..) => Duration::from_secs(3),
    };
    matches!(
        tokio::time::timeout(budget, socket.send(Message::Text(data.into()))).await,
        Ok(Ok(()))
    )
}
pub(super) async fn peer(mut socket: Socket, mut service: Service, client: String) {
    let (replay, mut frames) = service.frames.subscribe();
    let mut input = HashMap::<Id, u64>::new();
    let state = service.states.borrow_and_update().clone();
    if !send(&mut socket, Packet::Snapshot(VERSION, &state)).await {
        return;
    }
    for frame in replay {
        if state.workspace.parent(frame.pane).is_some() && !binary(&mut socket, &frame).await {
            return;
        }
    }
    drop(state);
    // A slow image decode or search must not hold up PTY traffic.
    let mut replies: tokio::task::JoinSet<Result<Reply, oneshot::error::RecvError>> =
        tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            changed=service.states.changed()=>{
                if changed.is_err(){break}
                let state=service.states.borrow_and_update().clone();
                if !send(&mut socket,Packet::Snapshot(VERSION,&state)).await{break}
            }
            frame=frames.recv()=>{
                let Ok(frame)=frame else{break};
                if !binary(&mut socket,&frame).await{break}
            }
            reply=replies.join_next(),if !replies.is_empty()=>{
                let Some(Ok(Ok(reply)))=reply else {break};
                // An edit can complete in the same tick as its snapshot. The
                // client can only focus a pane it already knows about.
                if reply.focus.is_some() && service.states.has_changed().unwrap_or(false){
                    let state=service.states.borrow_and_update().clone();
                    if !send(&mut socket,Packet::Snapshot(VERSION,&state)).await{break}
                }
                if !send(&mut socket,Packet::Reply(&reply)).await{break}
            }
            msg=socket.recv()=>match msg{
                Some(Ok(Message::Text(text)))=>{
                    let Ok(req)=serde_json::from_str::<Request>(&text) else{break};
                    if replies.len()>=128 {break}
                    let (tx,rx)=oneshot::channel();
                    if service.tx.send(Signal::Call(client.clone(),req,tx)).is_err(){break}
                    replies.spawn(rx);
                }
                Some(Ok(Message::Binary(bytes)))=>{
                    let Some(frame)=TerminalFrame::decode(&bytes)else{break};
                    let next=input.entry(frame.pane).or_insert(1);
                    if *next!=frame.sequence{break}
                    let op=match frame.op{
                        TerminalOp::Input(data)=>ShellRequest::Input(data),
                        TerminalOp::Resize(w,h)=>ShellRequest::Resize((w.clamp(2,512),h.clamp(1,256)).into()),
                        TerminalOp::Output(_)=>break,
                    };
                    let (tx,rx)=oneshot::channel();
                    if service.tx.send(Signal::Input(frame.pane,op,tx)).is_err()||rx.await!=Ok(true){break}
                    *next+=1;
                }
                Some(Ok(Message::Ping(_)|Message::Pong(_)))=>{}
                _=>break
            }
        }
    }
}

async fn binary(socket: &mut Socket, frame: &TerminalFrame) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_secs(3),
            socket.send(Message::Binary(frame.encode().into()))
        )
        .await,
        Ok(Ok(()))
    )
}
