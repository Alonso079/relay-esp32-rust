#![cfg_attr(feature = "firmware", no_std)]

use embedded_io_async::Write;
use crate::relay::RelayState;

/// Protocolo Dingtian para control de relés via TCP
pub struct DingtianProtocol;

impl DingtianProtocol {
    /// Puerto TCP estándar para protocolo Dingtian
    pub const PORT: u16 = 60001;
    
    /// Parsea comando recibido y devuelve la acción a realizar
    pub fn parse_command(data: &[u8]) -> Option<DingtianCommand> {
        if data.len() < 2 {
            return None;
        }
        
        match data {
            // Comando de status "00"
            [b'0', b'0'] => Some(DingtianCommand::GetStatus),
            // Comandos de relé "1X" = ON, "2X" = OFF
            [cmd, relay_id] if *cmd == b'1' || *cmd == b'2' => {
                if *relay_id >= b'1' && *relay_id <= b'8' {
                    let id = relay_id - b'0';
                    let state = if *cmd == b'1' { RelayState::On } else { RelayState::Off };
                    Some(DingtianCommand::SetRelay { id, state })
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    
    /// Codifica estado de relés a formato Dingtian (8 bits)
    pub fn encode_status(states: &[(u8, RelayState)]) -> [u8; 8] {
        let mut result = [b'0'; 8];
        for (id, state) in states {
            if *id >= 1 && *id <= 8 {
                let idx = (*id - 1) as usize;
                result[idx] = match state {
                    RelayState::On => b'1',
                    RelayState::Off => b'0',
                };
            }
        }
        result
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DingtianCommand {
    GetStatus,
    SetRelay { id: u8, state: RelayState },
}

/// Envía comando ASCII "1X" para encender relé X, "2X" para apagar
pub async fn send_ascii_command(
    id: u8, 
    on: bool, 
    socket: &mut impl Write
) -> Result<(), embedded_io_async::WriteError> {
    let mut buf = [0u8; 2];
    buf[0] = if on { b'1' } else { b'2' };
    buf[1] = b'0' + id;
    
    socket.write_all(&buf).await?;
    Ok(())
}

/// Envía comando binario 0xFF para estado general
pub async fn send_binary_status(
    socket: &mut impl Write
) -> Result<(), embedded_io_async::WriteError> {
    socket.write_all(&[0xFF]).await?;
    Ok(())
}
