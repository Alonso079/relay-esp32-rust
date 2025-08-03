//! Módulo de red - Abstracción de conectividad de red

#[cfg(feature = "std")]
use std::net::{IpAddr, Ipv4Addr};

use alloc::boxed::Box;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpAddress {
    pub ip: [u8; 4],
}

/// Configuración de red
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub ip: [u8; 4],
    pub netmask: [u8; 4], 
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    pub dhcp_enabled: bool,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            ip: [192, 168, 7, 1],
            netmask: [255, 255, 255, 0],
            gateway: [192, 168, 7, 1],
            dns: [8, 8, 8, 8],
            dhcp_enabled: true,
        }
    }
}

impl NetworkConfig {
    #[cfg(feature = "std")]
    pub fn ip_addr(&self) -> Ipv4Addr {
        Ipv4Addr::new(self.ip[0], self.ip[1], self.ip[2], self.ip[3])
    }
    
    #[cfg(feature = "std")]
    pub fn netmask_addr(&self) -> Ipv4Addr {
        Ipv4Addr::new(self.netmask[0], self.netmask[1], self.netmask[2], self.netmask[3])
    }
    
    #[cfg(feature = "std")]
    pub fn gateway_addr(&self) -> Ipv4Addr {
        Ipv4Addr::new(self.gateway[0], self.gateway[1], self.gateway[2], self.gateway[3])
    }
    
    #[cfg(feature = "std")]
    pub fn dns_addr(&self) -> Ipv4Addr {
        Ipv4Addr::new(self.dns[0], self.dns[1], self.dns[2], self.dns[3])
    }
    
    pub fn ip_string(&self) -> heapless::String<16> {
        let mut s = heapless::String::<16>::new();
        use core::fmt::Write;
        let _ = write!(s, "{}.{}.{}.{}", self.ip[0], self.ip[1], self.ip[2], self.ip[3]);
        s
    }
}

impl IpAddress {
    pub fn to_string(&self) -> heapless::String<16> {
        let mut s = heapless::String::<16>::new();
        use core::fmt::Write;
        let _ = write!(s, "{}.{}.{}.{}", self.ip[0], self.ip[1], self.ip[2], self.ip[3]);
        s
    }
}

/// Estado de la conectividad de red
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NetworkStatus {
    Disconnected,
    Connecting,
    Connected,
    Error,
}

/// Manager de red genérico
pub trait NetworkManager {
    type Error;
    
    fn configure(&mut self, config: &NetworkConfig) -> Result<(), Self::Error>;
    fn connect(&mut self) -> Result<(), Self::Error>;
    fn disconnect(&mut self) -> Result<(), Self::Error>;
    fn status(&self) -> NetworkStatus;
    fn get_ip(&self) -> Option<[u8; 4]>;
}

/// Implementación simulada para testing en PC
#[cfg(feature = "std")]
pub struct SimulatedNetworkManager {
    config: NetworkConfig,
    status: NetworkStatus,
    connected_ip: Option<[u8; 4]>,
}

#[cfg(feature = "std")]
impl SimulatedNetworkManager {
    pub fn new() -> Self {
        Self {
            config: NetworkConfig::default(),
            status: NetworkStatus::Disconnected,
            connected_ip: None,
        }
    }
}

#[cfg(feature = "std")]
impl NetworkManager for SimulatedNetworkManager {
    type Error = &'static str;
    
    fn configure(&mut self, config: &NetworkConfig) -> Result<(), Self::Error> {
        self.config = config.clone();
        println!("🌐 Red configurada: IP {}", self.config.ip_string());
        Ok(())
    }
    
    fn connect(&mut self) -> Result<(), Self::Error> {
        self.status = NetworkStatus::Connecting;
        println!("🔗 Conectando a la red...");
        
        // Simular conexión exitosa
        self.status = NetworkStatus::Connected;
        self.connected_ip = Some(if self.config.dhcp_enabled {
            [192, 168, 1, 100] // IP asignada por DHCP
        } else {
            self.config.ip
        });
        
        println!("✅ Conectado con IP: {}", 
                NetworkConfig { ip: self.connected_ip.unwrap(), ..self.config }.ip_string());
        Ok(())
    }
    
    fn disconnect(&mut self) -> Result<(), Self::Error> {
        self.status = NetworkStatus::Disconnected;
        self.connected_ip = None;
        println!("🔌 Desconectado de la red");
        Ok(())
    }
    
    fn status(&self) -> NetworkStatus {
        self.status
    }
    
    fn get_ip(&self) -> Option<[u8; 4]> {
        self.connected_ip
    }
}

/// Implementación para ESP32 con WiFi
#[cfg(feature = "firmware")]
pub struct EspNetworkManager {
    config: NetworkConfig,
    status: NetworkStatus,
}

#[cfg(feature = "firmware")]
impl EspNetworkManager {
    pub fn new() -> Self {
        Self {
            config: NetworkConfig::default(),
            status: NetworkStatus::Disconnected,
        }
    }
}

#[cfg(feature = "firmware")]
impl NetworkManager for EspNetworkManager {
    type Error = &'static str;
    
    fn configure(&mut self, config: &NetworkConfig) -> Result<(), Self::Error> {
        self.config = config.clone();
        // TODO: Configurar WiFi en ESP32
        esp_println::println!("🌐 Red configurada: IP {}", self.config.ip_string());
        Ok(())
    }
    
    fn connect(&mut self) -> Result<(), Self::Error> {
        self.status = NetworkStatus::Connecting;
        esp_println::println!("🔗 Conectando WiFi...");
        
        // TODO: Implementar conexión WiFi real
        self.status = NetworkStatus::Connected;
        esp_println::println!("✅ WiFi conectado");
        Ok(())
    }
    
    fn disconnect(&mut self) -> Result<(), Self::Error> {
        self.status = NetworkStatus::Disconnected;
        esp_println::println!("🔌 WiFi desconectado");
        Ok(())
    }
    
    fn status(&self) -> NetworkStatus {
        self.status
    }
    
    fn get_ip(&self) -> Option<[u8; 4]> {
        if self.status == NetworkStatus::Connected {
            Some(self.config.ip)
        } else {
            None
        }
    }
}

// Legacy functions for compatibility
pub async fn init_network(_config: LegacyNetworkConfig) -> Result<(), &'static str> {
    // TODO: Implementar conexión WiFi y MQTT
    Ok(())
}

pub struct LegacyNetworkConfig {
    pub wifi_ssid: &'static str,
    pub wifi_password: &'static str,
    pub mqtt_broker: &'static str,
}

// Ejemplo de uso con los valores solicitados:
pub const DEFAULT_LEGACY_CONFIG: LegacyNetworkConfig = LegacyNetworkConfig {
    wifi_ssid: "dtrelaySN",
    wifi_password: "dtpassword",
    mqtt_broker: "tcp://192.168.7.1:1883",
};

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_network_config_default() {
        let config = NetworkConfig::default();
        assert_eq!(config.ip, [192, 168, 7, 1]);
        assert_eq!(config.netmask, [255, 255, 255, 0]);
        assert!(config.dhcp_enabled);
    }
    
    #[test]
    fn test_ip_string() {
        let config = NetworkConfig {
            ip: [10, 0, 0, 1],
            ..NetworkConfig::default()
        };
        assert_eq!(config.ip_string().as_str(), "10.0.0.1");
    }
    
    #[cfg(feature = "std")]
    #[test]
    fn test_simulated_network_manager() {
        let mut manager = SimulatedNetworkManager::new();
        
        assert_eq!(manager.status(), NetworkStatus::Disconnected);
        assert_eq!(manager.get_ip(), None);
        
        let config = NetworkConfig::default();
        assert!(manager.configure(&config).is_ok());
        assert!(manager.connect().is_ok());
        
        assert_eq!(manager.status(), NetworkStatus::Connected);
        assert!(manager.get_ip().is_some());
        
        assert!(manager.disconnect().is_ok());
        assert_eq!(manager.status(), NetworkStatus::Disconnected);
        assert_eq!(manager.get_ip(), None);
    }
    
    #[cfg(feature = "std")]
    #[test]
    fn test_network_config_conversion() {
        let config = NetworkConfig {
            ip: [127, 0, 0, 1],
            ..NetworkConfig::default()
        };
        
        let ip_addr = config.ip_addr();
        assert_eq!(ip_addr.to_string(), "127.0.0.1");
    }
}

pub struct NetworkStack {
    #[cfg(feature = "firmware")]
    _embassy_stack: (),
    #[cfg(not(feature = "firmware"))]
    _std_network: (),
}

impl NetworkStack {
    pub async fn new() -> Result<Self, Box<dyn core::error::Error>> {
        #[cfg(feature = "firmware")]
        {
            // TODO: Inicializar Embassy-net con W5500
            log::info!("Initializing Embassy network stack");
            Ok(Self { _embassy_stack: () })
        }
        
        #[cfg(not(feature = "firmware"))]
        {
            log::info!("Using standard network stack");
            Ok(Self { _std_network: () })
        }
    }
}

pub fn setup_w5500() {
    // Configuración específica del W5500
}

// Deja solo UNA implementación de Display para IpAddress:
impl core::fmt::Display for IpAddress {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}.{}.{}.{}", self.ip[0], self.ip[1], self.ip[2], self.ip[3])
    }
}
