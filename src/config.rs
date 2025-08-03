//! Sistema de configuración para el controlador de relés
//! Soporta carga desde archivos JSON y configuración en tiempo de ejecución

#[cfg(feature = "std")]
use std::fs;
#[cfg(feature = "std")]
use std::path::Path;

use serde::{Deserialize, Serialize};
use heapless::{String, Vec as HeaplessVec};

#[cfg(feature = "firmware")]
use alloc::format;
use esp_println::println;

/// Configuración principal del sistema
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemConfig {
    pub app_name: String<64>,
    pub device_model: DeviceModel,
    pub network: NetworkConfig,
    pub relays: HeaplessVec<RelayInfo, 8>,
    pub tcp_server: TcpServerConfig,
    pub web_server: WebServerConfig,
    pub ota: OtaConfig,
    pub jogging: JoggingConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceModel {
    pub name: String<32>,
    pub relay_count: u8,
    pub auto_detect: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub ip_address: String<16>,
    pub subnet_mask: String<16>,
    pub gateway: String<16>,
    pub dns_server: String<16>,
    pub dhcp_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayInfo {
    pub id: u8,
    pub name: String<32>,
    pub description: String<64>,
    pub inverted: bool,
    pub default_state: bool,
    pub jog_time_ms: u32,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcpServerConfig {
    pub enabled: bool,
    pub port: u16,
    pub max_connections: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebServerConfig {
    pub enabled: bool,
    pub port: u16,
    pub auth_enabled: bool,
    pub username: String<32>,
    pub password: String<64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OtaConfig {
    pub enabled: bool,
    pub check_interval_minutes: u32,
    pub update_url: String<128>,
    pub auto_update: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoggingConfig {
    pub default_time_ms: u32,
    pub min_time_ms: u32,
    pub max_time_ms: u32,
    pub allow_custom_times: bool,
}

impl Default for SystemConfig {
    fn default() -> Self {
        esp_println::println!("⚙️ Cargando configuración por defecto...");
        let mut relays = HeaplessVec::new();
        
        // Configuración por defecto para 8 relés con tiempos de jogging
        let relay_defaults = [
            ("Luz Principal", "Iluminación principal", 3000),
            ("Ventilador", "Sistema de ventilación", 5000),
            ("Bomba de Agua", "Bomba de recirculación", 10000),
            ("Calentador", "Sistema de calentamiento", 2000),
            ("Sirena", "Alarma de emergencia", 1000),
            ("Puerta Auto", "Control de acceso", 500),
            ("Compresor", "Compresor de aire", 15000),
            ("Motor Principal", "Motor de producción", 8000),
        ];
        
        for (i, (name, desc, jog_time)) in relay_defaults.iter().enumerate() {
            let relay = RelayInfo {
                id: (i + 1) as u8,
                name: String::try_from(*name).unwrap_or_default(),
                description: String::try_from(*desc).unwrap_or_default(),
                inverted: false,
                default_state: false,
                jog_time_ms: *jog_time,
                enabled: true,
            };
            let _ = relays.push(relay);
        }
        
        Self {
            app_name: String::try_from("ESP32 Relay Controller Pro").unwrap_or_default(),
            device_model: DeviceModel {
                name: String::try_from("DT-R008").unwrap_or_default(),
                relay_count: 8,
                auto_detect: true,
            },
            network: NetworkConfig {
                ip_address: String::try_from("192.168.1.100").unwrap_or_default(),
                subnet_mask: String::try_from("255.255.255.0").unwrap_or_default(),
                gateway: String::try_from("192.168.1.1").unwrap_or_default(),
                dns_server: String::try_from("8.8.8.8").unwrap_or_default(),
                dhcp_enabled: true,
            },
            relays,
            tcp_server: TcpServerConfig {
                enabled: true,
                port: 60001,
                max_connections: 5,
            },
            web_server: WebServerConfig {
                enabled: true,
                port: 3000,
                auth_enabled: false,
                username: String::try_from("admin").unwrap_or_default(),
                password: String::try_from("admin123").unwrap_or_default(),
            },
            ota: OtaConfig {
                enabled: true,
                check_interval_minutes: 60,
                update_url: String::try_from("https://updates.example.com/firmware").unwrap_or_default(),
                auto_update: false,
            },
            jogging: JoggingConfig {
                default_time_ms: 2000,
                min_time_ms: 100,
                max_time_ms: 30000,
                allow_custom_times: true,
            },
        }
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            ip_address: String::try_from("192.168.7.1").unwrap_or_default(),
            subnet_mask: String::try_from("255.255.255.0").unwrap_or_default(),
            gateway: String::try_from("192.168.7.1").unwrap_or_default(),
            dns_server: String::try_from("8.8.8.8").unwrap_or_default(),
            dhcp_enabled: true,
        }
    }
}

impl SystemConfig {
    /// Crea configuración para un modelo específico de relés
    pub fn for_model(relay_count: u8) -> Self {
        let mut config = Self::default();
        config.device_model.relay_count = relay_count;
        
        // Ajustar nombre del modelo
        let model_name = match relay_count {
            2 => "DT-R002",
            4 => "DT-R004", 
            6 => "DT-R006",
            8 => "DT-R008",
            _ => "DT-CUSTOM",
        };
        config.device_model.name = String::try_from(model_name).unwrap_or_default();
        
        // Ajustar lista de relés
        config.relays.clear();
        for i in 1..=relay_count {
            let relay = RelayInfo {
                id: i,
                name: String::try_from(format!("Relay #{}", i).as_str()).unwrap_or_default(),
                description: String::try_from(format!("Relay number {}", i).as_str()).unwrap_or_default(),
                inverted: false,
                default_state: false,
                jog_time_ms: 2000,
                enabled: true,
            };
            let _ = config.relays.push(relay);
        }
        
        config
    }
    
    /// Auto-detecta el número de relés (placeholder)
    pub fn auto_detect_model() -> u8 {
        // TODO: Implementar detección real basada en hardware
        // Por ahora retorna 8 por defecto
        8
    }
    
    /// Valida la configuración
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.device_model.relay_count == 0 || self.device_model.relay_count > 8 {
            return Err("Número de relés inválido (debe ser 1-8)");
        }
        
        if self.relays.len() != self.device_model.relay_count as usize {
            return Err("Número de relés configurados no coincide con el modelo");
        }
        
        if self.tcp_server.port == 0 {
            return Err("Puerto TCP inválido");
        }
        
        if self.web_server.port == 0 {
            return Err("Puerto web inválido");
        }
        
        Ok(())
    }
}

/// Manager de configuración con carga/guardado
#[cfg(feature = "std")]
pub struct ConfigManager {
    config: SystemConfig,
    config_path: String,
}

#[cfg(feature = "std")]
impl ConfigManager {
    pub fn new(config_path: impl Into<String>) -> Self {
        Self {
            config: SystemConfig::default(),
            config_path: config_path.into(),
        }
    }
    
    /// Carga configuración desde archivo JSON
    pub fn load_from_file(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if Path::new(&self.config_path).exists() {
            let contents = fs::read_to_string(&self.config_path)?;
            self.config = serde_json::from_str(&contents)?;
            self.config.validate().map_err(|e| e.to_string())?;
            println!("✅ Configuración cargada desde {}", self.config_path);
        } else {
            println!("⚠️ Archivo de configuración no encontrado, usando valores por defecto");
            self.save_to_file()?; // Crear archivo por defecto
        }
        Ok(())
    }
    
    /// Guarda configuración a archivo JSON
    pub fn save_to_file(&self) -> Result<(), Box<dyn std::error::Error>> {
        let json = serde_json::to_string_pretty(&self.config)?;
        fs::write(&self.config_path, json)?;
        println!("💾 Configuración guardada en {}", self.config_path);
        Ok(())
    }
    
    /// Obtiene referencia a la configuración
    pub fn config(&self) -> &SystemConfig {
        &self.config
    }
    
    /// Obtiene referencia mutable a la configuración
    pub fn config_mut(&mut self) -> &mut SystemConfig {
        &mut self.config
    }
    
    /// Actualiza configuración y la guarda
    pub fn update_config(&mut self, new_config: SystemConfig) -> Result<(), Box<dyn std::error::Error>> {
        new_config.validate().map_err(|e| e.to_string())?;
        self.config = new_config;
        self.save_to_file()?;
        Ok(())
    }
    
    /// Detecta automáticamente el modelo de dispositivo
    pub fn auto_detect_and_configure(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let detected_count = SystemConfig::auto_detect_model();
        println!("🔍 Modelo detectado: {} relés", detected_count);
        
        self.config = SystemConfig::for_model(detected_count);
        self.save_to_file()?;
        Ok(())
    }
}

pub struct Config {
    pub relay_count: usize,
}

impl Config {
    pub fn load() -> Self {
        println!("📜 Cargando los pergaminos de configuración...");
        Config { relay_count: 4 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_default_config() {
        let config = SystemConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.device_model.relay_count, 8);
        assert_eq!(config.relays.len(), 8);
        assert_eq!(config.tcp_server.port, 60001);
    }
    
    #[test]
    fn test_model_specific_config() {
        let config2 = SystemConfig::for_model(2);
        assert_eq!(config2.device_model.relay_count, 2);
        assert_eq!(config2.relays.len(), 2);
        assert_eq!(config2.device_model.name.as_str(), "DT-R002");
        
        let config4 = SystemConfig::for_model(4);
        assert_eq!(config4.device_model.relay_count, 4);
        assert_eq!(config4.relays.len(), 4);
        assert_eq!(config4.device_model.name.as_str(), "DT-R004");
    }
    
    #[test]
    fn test_config_validation() {
        let mut config = SystemConfig::default();
        
        // Configuración válida
        assert!(config.validate().is_ok());
        
        // Número de relés inválido
        config.device_model.relay_count = 0;
        assert!(config.validate().is_err());
        
        config.device_model.relay_count = 10;
        assert!(config.validate().is_err());
        
        // Puerto inválido
        config.device_model.relay_count = 8;
        config.tcp_server.port = 0;
        assert!(config.validate().is_err());
    }
    
    #[cfg(feature = "std")]
    #[test]
    fn test_json_serialization() {
        let config = SystemConfig::for_model(4);
        
        // Serializar a JSON
        let json = serde_json::to_string_pretty(&config).unwrap();
        assert!(json.contains("DT-R004"));
        assert!(json.contains("Relay #1"));
        
        // Deserializar desde JSON
        let deserialized: SystemConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.device_model.relay_count, 4);
        assert_eq!(deserialized.relays.len(), 4);
    }
}
