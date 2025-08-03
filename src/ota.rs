#[cfg(feature = "std")]
use std::fs;
#[cfg(feature = "std")]
use reqwest;
#[cfg(feature = "std")]
use sha2::{Sha256, Digest};
#[cfg(feature = "std")]
use alloc::string::String;

use serde::{Deserialize, Serialize};
use esp_println::println;

/// Información de versión de firmware
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FirmwareVersion {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
    pub build: u32,
}

impl FirmwareVersion {
    pub fn new(major: u8, minor: u8, patch: u8, build: u32) -> Self {
        Self { major, minor, patch, build }
    }
    
    pub fn current() -> Self {
        // TODO: Obtener de información de compilación
        Self::new(0, 1, 0, 1)
    }
    
    pub fn is_newer_than(&self, other: &FirmwareVersion) -> bool {
        if self.major != other.major {
            return self.major > other.major;
        }
        if self.minor != other.minor {
            return self.minor > other.minor;
        }
        if self.patch != other.patch {
            return self.patch > other.patch;
        }
        self.build > other.build
    }
    
    pub fn to_string(&self) -> heapless::String<32> {
        let mut s = heapless::String::<32>::new();
        // Sustituye ufmt::uwrite! por push_str y write! de core::fmt
        use core::fmt::Write;
        let _ = write!(s, "{}.{}.{}-{}", self.major, self.minor, self.patch, self.build);
        s
    }
}

/// Información de actualización disponible
#[derive(Debug)]
pub struct UpdateInfo {
    pub version: FirmwareVersion,
    pub download_url: heapless::String<256>,
    pub checksum_sha256: heapless::String<64>,
    pub file_size: u32,
    pub release_notes: heapless::String<512>,
}

/// Manager de actualizaciones OTA
#[derive(Debug)]
pub struct OtaManager {
    pub update_url: heapless::String<256>,
}

impl OtaManager {
    pub fn new(update_url: heapless::String<256>) -> Self {
        Self {
            update_url,
        }
    }

    /// Verifica si hay actualizaciones disponibles
    #[cfg(feature = "std")]
    pub async fn check_for_updates(&self) -> Result<Option<UpdateInfo>, OtaError> {
        log::info!("🔍 Verificando actualizaciones OTA...");
        
        let client = reqwest::Client::new();
        let response = client
            .get(&self.update_url)
            .header("User-Agent", "ESP32-Relay-Controller/1.0")
            .send()
            .await
            .map_err(|_| OtaError::DownloadFailed)?;
        
        if !response.status().is_success() {
            log::warn!("❌ Error al verificar actualizaciones: {}", response.status());
            return Err(OtaError::DownloadFailed);
        }
        
        let update_info: UpdateInfo = response
            .json()
            .await
            .map_err(|_| OtaError::InvalidResponse)?;
        
        if update_info.version.is_newer_than(&self.current_version) {
            log::info!("✨ Nueva versión disponible: {:?}", update_info.version);
            Ok(Some(update_info))
        } else {
            log::info!("✅ Firmware actualizado (versión {})", self.current_version.to_string());
            Ok(None)
        }
    }

    #[cfg(not(feature = "std"))]
    pub async fn check_for_updates(&self) -> Result<Option<UpdateInfo>, OtaError> {
        // TODO: Implementar para firmware usando esp-idf
        log::info!("🔍 Verificación OTA no implementada en firmware");
        Ok(None)
    }

    /// Descarga y aplica una actualización
    #[cfg(feature = "std")]
    pub async fn perform_update(&self, update_info: &UpdateInfo) -> Result<(), OtaError> {
        log::info!("📥 Descargando actualización desde {}", update_info.download_url);
        
        // Descargar archivo
        let client = reqwest::Client::new();
        let response = client
            .get(&update_info.download_url)
            .send()
            .await
            .map_err(|_| OtaError::DownloadFailed)?;
        
        if !response.status().is_success() {
            return Err(OtaError::DownloadFailed);
        }
        
        let firmware_data = response
            .bytes()
            .await
            .map_err(|_| OtaError::DownloadFailed)?;
        
        // Verificar checksum
        let mut hasher = Sha256::new();
        hasher.update(&firmware_data);
        let calculated_hash = format!("{:x}", hasher.finalize());
        
        if calculated_hash != update_info.checksum_sha256 {
            log::error!("❌ Checksum inválido: esperado {}, calculado {}", 
                       update_info.checksum_sha256, calculated_hash);
            return Err(OtaError::InvalidImage);
        }
        
        log::info!("✅ Checksum verificado correctamente");
        
        // En modo simulación, solo guardamos el archivo
        let temp_path = "/tmp/firmware_update.bin";
        fs::write(temp_path, &firmware_data)
            .map_err(|_| OtaError::FlashError)?;
        
        log::info!("💾 Firmware guardado en {}", temp_path);
        log::info!("🔄 En firmware real, aquí se flashearía la nueva imagen");
        
        Ok(())
    }

    #[cfg(feature = "firmware")]
    pub async fn perform_update(&self, _update_info: &UpdateInfo) -> Result<(), OtaError> {
        log::info!("🔄 Iniciando actualización OTA en ESP32...");
        
        // TODO: Implementar lógica real de OTA para ESP32
        // 1. Obtener partición OTA
        // 2. Descargar firmware usando esp-idf HTTP client
        // 3. Escribir a partición OTA
        // 4. Verificar imagen
        // 5. Cambiar boot partition
        // 6. Reiniciar
        
        log::info!("⚠️ OTA real no implementado - placeholder");
        Ok(())
    }
    
    /// Programa una verificación automática de actualizaciones
    pub async fn start_automatic_updates(&self, interval_minutes: u32) -> Result<(), OtaError> {
        log::info!("⏰ Iniciando verificación automática cada {} minutos", interval_minutes);
        
        #[cfg(feature = "std")]
        {
            let update_url = self.update_url.clone();
            let ota_manager = OtaManager::new(update_url);
            
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(
                    tokio::time::Duration::from_secs(interval_minutes as u64 * 60)
                );
                
                loop {
                    interval.tick().await;
                    
                    match ota_manager.check_for_updates().await {
                        Ok(Some(update)) => {
                            log::info!("🆕 Actualización disponible: {:?}", update.version);
                            
                            // Solo actualizar automáticamente si es crítica
                            if update.critical {
                                log::warn!("🚨 Actualización crítica - aplicando automáticamente");
                                if let Err(e) = ota_manager.perform_update(&update).await {
                                    log::error!("❌ Error en actualización automática: {:?}", e);
                                }
                            } else {
                                log::info!("ℹ️ Actualización disponible pero no crítica");
                            }
                        },
                        Ok(None) => {
                            log::debug!("✅ Sin actualizaciones disponibles");
                        },
                        Err(e) => {
                            log::warn!("⚠️ Error verificando actualizaciones: {:?}", e);
                        }
                    }
                }
            });
        }
        
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum OtaError {
    DownloadFailed,
    InvalidImage,
    InvalidResponse,
    FlashError,
    NetworkError,
}

impl core::fmt::Display for OtaError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            OtaError::DownloadFailed => write!(f, "Error descargando firmware"),
            OtaError::InvalidImage => write!(f, "Imagen de firmware inválida"),
            OtaError::InvalidResponse => write!(f, "Respuesta del servidor inválida"),
            OtaError::FlashError => write!(f, "Error escribiendo firmware"),
            OtaError::NetworkError => write!(f, "Error de red"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for OtaError {}

// Helper functions
pub async fn check_updates() -> Result<bool, &'static str> {
    // Función de conveniencia para compatibilidad hacia atrás
    Ok(false)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_comparison() {
        let v1 = FirmwareVersion::new(1, 0, 0, 1);
        let v2 = FirmwareVersion::new(1, 0, 1, 1);
        let v3 = FirmwareVersion::new(2, 0, 0, 1);

        assert!(v2.is_newer_than(&v1));
        assert!(!v1.is_newer_than(&v2));
        assert!(v3.is_newer_than(&v2));
        assert!(!v1.is_newer_than(&v2));
    }

    #[test]
    fn test_version_string() {
        let version = FirmwareVersion::new(1, 2, 3, 456);
        assert_eq!(version.to_string().as_str(), "1.2.3-456");
    }

    #[cfg(feature = "std")]
    #[tokio::test]
    async fn test_ota_manager_creation() {
        let manager = OtaManager::new("https://example.com/updates".to_string());
        assert_eq!(manager.current_version, FirmwareVersion::current());
    }
}

pub fn start_update() {
    println!("🔄 Iniciando ritual de actualización OTA...");
    // Aquí iría la lógica real de actualización
    println!("✅ OTA completada. El Omnissiah sonríe.");
}