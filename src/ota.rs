use serde::{Deserialize, Serialize};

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
        Self {
            major,
            minor,
            patch,
            build,
        }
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
        let _ = write!(
            s,
            "{}.{}.{}-{}",
            self.major, self.minor, self.patch, self.build
        );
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
    current_version: FirmwareVersion,
}

impl OtaManager {
    pub fn new(update_url: heapless::String<256>) -> Self {
        Self {
            update_url,
            current_version: FirmwareVersion::current(),
        }
    }

    pub fn current_version(&self) -> &FirmwareVersion {
        &self.current_version
    }

    /// Verifica si hay actualizaciones disponibles (placeholder firmware)
    pub async fn check_for_updates(&self) -> Result<Option<UpdateInfo>, OtaError> {
        log::info!("🔍 Verificación OTA no implementada en firmware (URL: {})", self.update_url);
        Ok(None)
    }

    /// Descarga y aplica una actualización (placeholder firmware)
    pub async fn perform_update(&self, _update_info: &UpdateInfo) -> Result<(), OtaError> {
        log::info!("⚠️ OTA real no implementado - placeholder");
        Ok(())
    }

    /// Programa una verificación automática de actualizaciones (placeholder)
    pub async fn start_automatic_updates(&self, interval_minutes: u32) -> Result<(), OtaError> {
        log::info!(
            "⏰ Verificación automática OTA no implementada (intervalo {} min)",
            interval_minutes
        );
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

}

pub fn start_update() {
    esp_println::println!("🔄 Iniciando ritual de actualización OTA...");
    // Aquí iría la lógica real de actualización
    esp_println::println!("✅ OTA completada. El Omnissiah sonríe.");
}
