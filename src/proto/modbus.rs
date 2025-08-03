//! Codec Modbus

use super::ProtocolCodec;
use heapless::Vec;

pub struct ModbusCodec;

#[derive(Debug, Clone, PartialEq)]
pub struct ModbusMessage {
    pub slave_id: u8,
    pub function_code: u8,
    pub data: Vec<u8, 252>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModbusError {
    InvalidFrame,
    CrcError,
    BufferFull,
}

impl ProtocolCodec for ModbusCodec {
    type Message = ModbusMessage;
    type Error = ModbusError;
    
    fn encode(&self, message: &Self::Message) -> Result<Vec<u8, 1024>, Self::Error> {
        let mut frame = Vec::new();
        frame.push(message.slave_id).map_err(|_| ModbusError::BufferFull)?;
        frame.push(message.function_code).map_err(|_| ModbusError::BufferFull)?;
        frame.extend_from_slice(&message.data).map_err(|_| ModbusError::BufferFull)?;
        
        // TODO: Calcular y agregar CRC
        frame.extend_from_slice(&[0x00, 0x00]).map_err(|_| ModbusError::BufferFull)?;
        
        Ok(frame)
    }
    
    fn decode(&self, data: &[u8]) -> Result<Self::Message, Self::Error> {
        if data.len() < 4 {
            return Err(ModbusError::InvalidFrame);
        }
        
        let mut msg_data = Vec::new();
        if data.len() > 4 {
            msg_data.extend_from_slice(&data[2..data.len()-2]).map_err(|_| ModbusError::BufferFull)?;
        }
        
        Ok(ModbusMessage {
            slave_id: data[0],
            function_code: data[1],
            data: msg_data,
        })
    }
}
