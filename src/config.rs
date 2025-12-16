//! Sistema de configuración para el controlador de relés
//! Soporta carga desde archivos JSON y configuración en tiempo de ejecución

extern crate alloc;

use alloc::format;
use heapless::{String, Vec as HeaplessVec};
use serde::{Deserialize, Serialize};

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
    #[serde(default)]
    pub automation: AutomationConfig,
    #[serde(default)]
    pub remote: RemoteConfig,
    #[serde(default)]
    pub wifi_ap: WifiApConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioKind {
    Ambos,
    SoloPn,
    SoloBarrera,
    Fallo,
}

impl Default for ScenarioKind {
    fn default() -> Self {
        ScenarioKind::Ambos
    }
}

impl ScenarioKind {
    pub fn includes_pn(&self) -> bool {
        match self {
            ScenarioKind::Ambos | ScenarioKind::SoloPn => true,
            ScenarioKind::SoloBarrera | ScenarioKind::Fallo => false,
        }
    }

    pub fn includes_barrera(&self) -> bool {
        match self {
            ScenarioKind::Ambos | ScenarioKind::SoloBarrera => true,
            ScenarioKind::SoloPn | ScenarioKind::Fallo => false,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ScenarioKind::Ambos => "ambos",
            ScenarioKind::SoloPn => "solo_pn",
            ScenarioKind::SoloBarrera => "solo_barrera",
            ScenarioKind::Fallo => "fallo",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ScenarioKind::Ambos => "PN + Barrera",
            ScenarioKind::SoloPn => "Solo PN",
            ScenarioKind::SoloBarrera => "Solo Barrera",
            ScenarioKind::Fallo => "Fallo / Bloqueo",
        }
    }

    pub fn is_operational(&self) -> bool {
        !matches!(self, ScenarioKind::Fallo)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationRelayRoles {
    pub pn_up: u8,
    pub pn_down: u8,
    pub barrera_up: u8,
    pub barrera_down: u8,
    pub semaforo_verde: u8,
    pub semaforo_rojo: u8,
    pub semaforo_amarillo: u8,
}

impl Default for AutomationRelayRoles {
    fn default() -> Self {
        Self {
            pn_up: 1,
            pn_down: 2,
            barrera_up: 3,
            barrera_down: 4,
            semaforo_verde: 5,
            semaforo_rojo: 6,
            semaforo_amarillo: 7,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationConfig {
    pub pn_move_ms: u32,
    pub barrera_move_ms: u32,
    pub verde_ms: u32,
    pub amarillo_ms: u32,
    pub rojo_ms: u32,
    pub pre_open_yellow_ms: u32,
    pub max_open_ms: u32,
    pub pre_close_yellow_ms: u32,
    pub relay_pulse_ms: u32,
    pub relay_active_low: bool,
    pub default_scenario: ScenarioKind,
    pub roles: AutomationRelayRoles,
}

impl Default for AutomationConfig {
    fn default() -> Self {
        Self {
            pn_move_ms: 3000,
            barrera_move_ms: 4000,
            verde_ms: 8000,
            amarillo_ms: 3000,
            rojo_ms: 4000,
            pre_open_yellow_ms: 2000,
            max_open_ms: 15000,
            pre_close_yellow_ms: 5000,
            relay_pulse_ms: 500,
            relay_active_low: true,
            default_scenario: ScenarioKind::Ambos,
            roles: AutomationRelayRoles::default(),
        }
    }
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RemoteActionMode {
    Toggle,
    Pulse,
}

impl Default for RemoteActionMode {
    fn default() -> Self {
        RemoteActionMode::Toggle
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteBinding {
    pub channel: u8,
    pub label: String<16>,
    pub relay_id: u8,
    pub mode: RemoteActionMode,
    pub pulse_ms: u32,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    pub enabled: bool,
    pub active_high: bool,
    pub debounce_ms: u32,
    pub release_guard_ms: u32,
    pub bindings: HeaplessVec<RemoteBinding, 8>,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        let mut bindings = HeaplessVec::new();
        let defaults = [
            (1, "Canal 1", 1, RemoteActionMode::Pulse, 5_000),
            (2, "Canal 2", 2, RemoteActionMode::Pulse, 3_000),
            (3, "Canal 3", 3, RemoteActionMode::Pulse, 4_000),
            (4, "Canal 4", 4, RemoteActionMode::Toggle, 0),
        ];

        for (channel, label, relay_id, mode, pulse_ms) in defaults {
            let binding = RemoteBinding {
                channel,
                label: String::try_from(label).unwrap_or_default(),
                relay_id,
                mode,
                pulse_ms,
                enabled: true,
            };
            let _ = bindings.push(binding);
        }

        Self {
            enabled: true,
            active_high: false,
            debounce_ms: 20,
            release_guard_ms: 250,
            bindings,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WifiApAuthMode {
    Open,
    Wpa2,
}

impl Default for WifiApAuthMode {
    fn default() -> Self {
        WifiApAuthMode::Wpa2
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WifiApConfig {
    pub ssid: String<32>,
    pub password: String<64>,
    pub channel: u8,
    pub max_connections: u8,
    pub hidden: bool,
    pub auth_mode: WifiApAuthMode,
}

impl Default for WifiApConfig {
    fn default() -> Self {
        Self {
            ssid: String::try_from("dtrelaySN").unwrap_or_default(),
            password: String::try_from("dtpassword").unwrap_or_default(),
            channel: 6,
            max_connections: 4,
            hidden: false,
            auth_mode: WifiApAuthMode::Wpa2,
        }
    }
}

impl Default for SystemConfig {
    fn default() -> Self {
    esp_println::println!("⚙️ Cargando configuración por defecto...");
        let mut relays = HeaplessVec::new();

        // Configuración por defecto para 7 relés del sistema PN + barrera + semáforo
        let relay_defaults = [
            ("PN Arriba", "Activa el motor para subir el PN", 3000),
            ("PN Abajo", "Activa el motor para bajar el PN", 3000),
            ("Barrera Subir", "Abre la barrera abatible", 4000),
            ("Barrera Bajar", "Cierra la barrera abatible", 4000),
            ("Semáforo Verde", "Luz verde de paso", 1000),
            ("Semáforo Rojo", "Luz roja de retención", 1000),
            ("Semáforo Amarillo", "Luz amarilla de alerta", 1000),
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
            app_name: String::try_from("ESP32 PN Controller").unwrap_or_default(),
            device_model: DeviceModel {
                name: String::try_from("DT-R007").unwrap_or_default(),
                relay_count: relay_defaults.len() as u8,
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
                update_url: String::try_from("https://updates.example.com/firmware")
                    .unwrap_or_default(),
                auto_update: false,
            },
            jogging: JoggingConfig {
                default_time_ms: 2000,
                min_time_ms: 100,
                max_time_ms: 30000,
                allow_custom_times: true,
            },
            automation: AutomationConfig::default(),
            remote: RemoteConfig::default(),
            wifi_ap: WifiApConfig::default(),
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
                description: String::try_from(format!("Relay number {}", i).as_str())
                    .unwrap_or_default(),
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

pub struct Config {
    pub relay_count: usize,
}

impl Config {
    pub fn load() -> Self {
        esp_println::println!("📜 Cargando los pergaminos de configuración...");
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

}
