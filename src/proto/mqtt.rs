//! Codec MQTT
//! Protocolo MQTT para comunicación con broker

use super::ProtocolCodec;
use super::RelayStatus;
use heapless::{String, Vec};

pub struct MqttCodec;

#[derive(Debug, Clone, PartialEq)]
pub struct MqttMessage {
    pub topic: String<64>,
    pub payload: Vec<u8, 256>,
    pub qos: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MqttError {
    InvalidPacket,
    UnsupportedVersion,
    BufferFull,
}

impl ProtocolCodec for MqttCodec {
    type Message = MqttMessage;
    type Error = MqttError;

    fn encode(&self, message: &Self::Message) -> Result<Vec<u8, 1024>, Self::Error> {
        let mut packet = Vec::new();
        let topic_bytes = message.topic.as_bytes();
        let topic_len = topic_bytes.len();
        if topic_len > 255 {
            return Err(MqttError::BufferFull);
        }
        packet
            .push(topic_len as u8)
            .map_err(|_| MqttError::BufferFull)?;
        packet
            .extend_from_slice(topic_bytes)
            .map_err(|_| MqttError::BufferFull)?;
        packet
            .extend_from_slice(&message.payload)
            .map_err(|_| MqttError::BufferFull)?;
        Ok(packet)
    }

    fn decode(&self, data: &[u8]) -> Result<Self::Message, Self::Error> {
        if data.len() < 2 {
            return Err(MqttError::InvalidPacket);
        }
        let topic_len = data[0] as usize;
        if data.len() < 1 + topic_len {
            return Err(MqttError::InvalidPacket);
        }
        // Copiar el topic a un heapless::Vec<u8, 64>
        let mut topic_vec = Vec::<u8, 64>::new();
        topic_vec
            .extend_from_slice(&data[1..1 + topic_len])
            .map_err(|_| MqttError::BufferFull)?;
        let topic =
            heapless::String::<64>::from_utf8(topic_vec).map_err(|_| MqttError::InvalidPacket)?;
        let mut payload = Vec::new();
        payload
            .extend_from_slice(&data[1 + topic_len..])
            .map_err(|_| MqttError::BufferFull)?;
        // Ejemplo de log en firmware (esto se verá en picocom)
        #[cfg(feature = "firmware")]
        esp_println::println!(
            "MQTT decode: topic='{}', payload_len={}",
            topic,
            payload.len()
        );
        Ok(MqttMessage {
            topic,
            payload,
            qos: 0,
        })
    }
}

// Placeholder para futuras implementaciones
pub async fn send_mqtt_status(_status: RelayStatus) -> Result<(), &'static str> {
    // TODO: Implementar envío MQTT
    Ok(())
}
