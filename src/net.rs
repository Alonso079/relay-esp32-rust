//! Módulo de red - Abstracción de conectividad de red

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
    pub fn ip_string(&self) -> heapless::String<16> {
        let mut s = heapless::String::<16>::new();
        use core::fmt::Write;
        let _ = write!(
            s,
            "{}.{}.{}.{}",
            self.ip[0], self.ip[1], self.ip[2], self.ip[3]
        );
        s
    }
}

impl IpAddress {
    pub fn to_string(&self) -> heapless::String<16> {
        let mut s = heapless::String::<16>::new();
        use core::fmt::Write;
        let _ = write!(
            s,
            "{}.{}.{}.{}",
            self.ip[0], self.ip[1], self.ip[2], self.ip[3]
        );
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

}

pub struct NetworkStack {
    _embassy_stack: (),
}

impl NetworkStack {
    pub async fn new() -> Result<Self, &'static str> {
        // TODO: Inicializar Embassy-net con W5500
        log::info!("Initializing Embassy network stack");
        Ok(Self { _embassy_stack: () })
    }
}

pub fn setup_w5500() {
    // Configuración específica del W5500
}

// Deja solo UNA implementación de Display para IpAddress:
impl core::fmt::Display for IpAddress {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}",
            self.ip[0], self.ip[1], self.ip[2], self.ip[3]
        )
    }
}
