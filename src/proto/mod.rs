//! Protocolos de comunicación (MQTT, HTTP, WebSocket, Modbus)

use crate::relay::{RelayId, RelayState};
use serde::{Deserialize, Serialize};

// Submódulos
pub mod http;
pub mod mqtt;

// Trait común para codecs de protocolo
pub trait ProtocolCodec {
    type Message;
    type Error;

    fn encode(&self, message: &Self::Message) -> Result<heapless::Vec<u8, 1024>, Self::Error>;
    fn decode(&self, data: &[u8]) -> Result<Self::Message, Self::Error>;
}

// Estructuras de datos comunes para todos los protocolos
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct RelayCommand {
    pub relay_id: RelayId,
    pub state: RelayState,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct RelayStatus {
    pub relay_id: RelayId,
    pub state: RelayState,
    pub timestamp: u64,
}

// Re-exportar funciones principales de los submódulos
pub use http::HttpRequest;
pub use mqtt::send_mqtt_status;
