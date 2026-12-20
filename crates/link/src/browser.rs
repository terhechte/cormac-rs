use super::*;
use iroh::{
    Endpoint, EndpointId, RelayMode, SecretKey,
    address_lookup::PkarrResolver,
    endpoint::{Connection, presets},
};
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Peer {
    endpoint: Endpoint,
    connection: Connection,
}

#[wasm_bindgen]
pub struct Writer(SendStream);

#[wasm_bindgen]
pub struct Receiver(Reader);

#[wasm_bindgen]
pub struct Channel {
    writer: Option<Writer>,
    reader: Option<Receiver>,
}

fn error(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
pub async fn dial(host: String, seed: Vec<u8>) -> std::result::Result<Peer, JsValue> {
    let host: EndpointId = host.parse().map_err(error)?;
    let bytes: [u8; 32] = seed
        .try_into()
        .map_err(|_| error("Invalid device identity"))?;
    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::from_bytes(&bytes))
        .relay_mode(RelayMode::Default)
        .address_lookup(PkarrResolver::n0_dns())
        .bind()
        .await
        .map_err(error)?;
    let connection = endpoint.connect(host, ALPN).await.map_err(error)?;
    Ok(Peer {
        endpoint,
        connection,
    })
}

#[wasm_bindgen]
impl Peer {
    pub fn id(&self) -> String {
        self.endpoint.id().to_string()
    }
    pub fn denied(&self) -> bool {
        matches!(self.connection.close_reason(),Some(iroh::endpoint::ConnectionError::ApplicationClosed(e)) if e.error_code == 1u32.into())
    }

    pub async fn open(
        &self,
        pane: Option<String>,
        invite: Option<String>,
        name: String,
    ) -> std::result::Result<Channel, JsValue> {
        let hello = Hello {
            pane: pane.map(|id| id.parse()).transpose().map_err(error)?,
            invite,
            name,
        };
        let (mut tx, rx) = self.connection.open_bi().await.map_err(error)?;
        send(&mut tx, TEXT, &serde_json::to_vec(&hello).map_err(error)?)
            .await
            .map_err(error)?;
        Ok(Channel {
            writer: Some(Writer(tx)),
            reader: Some(Receiver(Reader::new(rx, MAX_REPLY))),
        })
    }

    pub fn close(&self) {
        self.connection.close(0u32.into(), b"bye");
    }
}

#[wasm_bindgen]
impl Channel {
    pub fn take_writer(&mut self) -> Writer {
        self.writer.take().unwrap()
    }
    pub fn take_reader(&mut self) -> Receiver {
        self.reader.take().unwrap()
    }
}

#[wasm_bindgen]
impl Writer {
    pub async fn write(&mut self, data: JsValue) -> std::result::Result<(), JsValue> {
        if let Some(text) = data.as_string() {
            send(&mut self.0, TEXT, text.as_bytes())
                .await
                .map_err(error)
        } else {
            send(&mut self.0, BINARY, &Uint8Array::new(&data).to_vec())
                .await
                .map_err(error)
        }
    }
}

#[wasm_bindgen]
impl Receiver {
    pub async fn read(&mut self) -> std::result::Result<JsValue, JsValue> {
        let (kind, body) = self.0.read().await.map_err(error)?;
        if kind == TEXT {
            Ok(JsValue::from_str(&String::from_utf8(body).map_err(error)?))
        } else {
            Ok(Uint8Array::from(body.as_slice()).buffer().into())
        }
    }
}

/// Decode a camera frame locally. Never send image data to the host.
#[wasm_bindgen]
pub fn scan(width: usize, height: usize, gray: &[u8]) -> Option<String> {
    if width == 0 || height == 0 || width > 1024 || height > 1024 || gray.len() != width * height {
        return None;
    }
    let mut decoder = quircs::Quirc::default();
    decoder
        .identify(width, height, gray)
        .flatten()
        .find_map(|code| {
            let data = code.decode().ok()?.payload;
            let s = String::from_utf8(data).ok()?;
            s.contains("#pair=").then_some(s)
        })
}
