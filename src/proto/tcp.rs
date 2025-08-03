#![cfg_attr(feature = "firmware", no_std)]

use embedded_io_async::{Write, Read};

#[cfg(feature = "std")]
use tokio::net::{TcpListener, TcpStream};
#[cfg(feature = "std")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "std")]
use crate::relay::{RelayController, RelayState, SimulatedRelay};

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

/// Servidor TCP que implementa el protocolo Dingtian
#[cfg(feature = "std")]
pub struct DingtianTcpServer {
    controller: Arc<Mutex<SimulatedRelay>>,
    listener: Option<TcpListener>,
}

#[cfg(feature = "std")]
impl DingtianTcpServer {
    pub fn new(controller: Arc<Mutex<SimulatedRelay>>) -> Self {
        Self {
            controller,
            listener: None,
        }
    }
    
    pub async fn start(&mut self, port: u16) -> Result<(), Box<dyn std::error::Error>> {
        let addr = format!("127.0.0.1:{}", port);
        let listener = TcpListener::bind(&addr).await?;
        println!("🔌 Servidor TCP Dingtian iniciado en {}", addr);
        
        self.listener = Some(listener);
        Ok(())
    }
    
    pub async fn accept_connections(&self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(listener) = &self.listener {
            loop {
                let (stream, addr) = listener.accept().await?;
                println!("📡 Nueva conexión TCP desde {}", addr);
                
                let controller = Arc::clone(&self.controller);
                tokio::spawn(async move {
                    if let Err(e) = Self::handle_client(stream, controller).await {
                        eprintln!("❌ Error manejando cliente: {}", e);
                    }
                });
            }
        }
        Ok(())
    }
    
    async fn handle_client(
        mut stream: TcpStream, 
        controller: Arc<Mutex<SimulatedRelay>>
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut buffer = [0u8; 1024];
        
        loop {
            // Leer comando del cliente
            let n = match tokio::io::AsyncReadExt::read(&mut stream, &mut buffer).await {
                Ok(0) => break, // Cliente se desconectó
                Ok(n) => n,
                Err(e) => {
                    eprintln!("Error leyendo del cliente: {}", e);
                    break;
                }
            };
            
            // Parsear y ejecutar comando
            if let Some(command) = DingtianProtocol::parse_command(&buffer[..n]) {
                match command {
                    DingtianCommand::GetStatus => {
                        let states = {
                            let ctrl = controller.lock().unwrap();
                            let all_states = ctrl.get_all_states();
                            let mut states = Vec::new();
                            for id in 1..=8 {
                                let state = all_states.get(&id).copied().unwrap_or(RelayState::Off);
                                states.push((id, state));
                            }
                            states
                        };
                        
                        let response = DingtianProtocol::encode_status(&states);
                        tokio::io::AsyncWriteExt::write_all(&mut stream, &response).await?;
                        println!("📤 Enviado status: {:?}", std::str::from_utf8(&response).unwrap_or("???"));
                    }
                    
                    DingtianCommand::SetRelay { id, state } => {
                        let result = {
                            let mut ctrl = controller.lock().unwrap();
                            ctrl.set_relay(id, state)
                        };
                        
                        match result {
                            Ok(()) => {
                                println!("🔌 Relé {} -> {}", id, state);
                                // Opcionalmente enviar confirmación
                            }
                            Err(e) => {
                                eprintln!("❌ Error controlando relé {}: {}", id, e);
                            }
                        }
                    }
                }
            } else {
                println!("⚠️ Comando no reconocido: {:?}", &buffer[..n]);
            }
        }
        
        println!("🔌 Cliente desconectado");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::{RelayState, SimulatedRelay, RelayController, RelayConfig};
    use heapless::String as HeaplessString;
    
    struct MockSocket {
        buffer: Vec<u8>,
    }
    
    impl Write for MockSocket {
        async fn write(&mut self, buf: &[u8]) -> Result<usize, embedded_io_async::WriteError> {
            self.buffer.extend_from_slice(buf);
            Ok(buf.len())
        }
    }
    
    #[tokio::test]
    async fn test_ascii_commands() {
        let mut socket = MockSocket { buffer: Vec::new() };
        
        send_ascii_command(1, true, &mut socket).await.unwrap();
        assert_eq!(socket.buffer, vec![b'1', b'1']);
        
        socket.buffer.clear();
        send_ascii_command(3, false, &mut socket).await.unwrap();
        assert_eq!(socket.buffer, vec![b'2', b'3']);
    }
    
    #[test]
    fn test_dingtian_protocol_parsing() {
        // Test comando de status
        assert_eq!(
            DingtianProtocol::parse_command(b"00"),
            Some(DingtianCommand::GetStatus)
        );
        
        // Test comandos de relé
        assert_eq!(
            DingtianProtocol::parse_command(b"11"),
            Some(DingtianCommand::SetRelay { id: 1, state: RelayState::On })
        );
        
        assert_eq!(
            DingtianProtocol::parse_command(b"28"),
            Some(DingtianCommand::SetRelay { id: 8, state: RelayState::Off })
        );
        
        // Test comandos inválidos
        assert_eq!(DingtianProtocol::parse_command(b"19"), None); // Relé 9 no existe
        assert_eq!(DingtianProtocol::parse_command(b"X1"), None); // Comando inválido
        assert_eq!(DingtianProtocol::parse_command(b"1"), None);  // Muy corto
    }
    
    #[test]
    fn test_status_encoding() {
        let states = vec![
            (1, RelayState::On),
            (2, RelayState::Off),
            (3, RelayState::On),
            (4, RelayState::Off),
            (5, RelayState::On),
            (6, RelayState::Off),
            (7, RelayState::On),
            (8, RelayState::Off),
        ];
        
        let encoded = DingtianProtocol::encode_status(&states);
        assert_eq!(encoded, [b'1', b'0', b'1', b'0', b'1', b'0', b'1', b'0']);
    }
    
    #[tokio::test]
    async fn test_simulated_relay_integration() {
        let mut relay = SimulatedRelay::new();
        
        // Agregar algunos relés
        for i in 1..=4 {
            let config = RelayConfig {
                id: i,
                name: HeaplessString::from_str(&format!("Test Relay {}", i)).unwrap_or_default(),
                inverted: false,
            };
            relay.add_relay(config).unwrap();
        }
        
        // Test control via protocolo
        relay.set_relay(1, RelayState::On).unwrap();
        relay.set_relay(3, RelayState::On).unwrap();
        
        let all_states = relay.get_all_states();
        let mut states = Vec::new();
        for id in 1..=8 {
            let state = all_states.get(&id).copied().unwrap_or(RelayState::Off);
            states.push((id, state));
        }
        
        let encoded = DingtianProtocol::encode_status(&states);
        // Relés 1 y 3 encendidos, resto apagados
        assert_eq!(encoded, [b'1', b'0', b'1', b'0', b'0', b'0', b'0', b'0']);
    }
}
