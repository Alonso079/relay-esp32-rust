//! ESP32 Relay Controller
//! =======================================================
//! Proyecto modular para controlar relés en distintos modos:
//!   - Firmware real para ESP32 (no_std)
//!   - Simulación en PC (std + Tokio)
//!   - Modo web (servidor HTTP con Tokio)
//!
//! Selección de modo mediante features exclusivas: `firmware`, `pc-sim`, `web`
//! =======================================================

#![cfg_attr(not(feature = "std"), no_std)]
#![cfg_attr(feature = "firmware", no_main)]
#![cfg_attr(feature = "firmware", feature(impl_trait_in_assoc_type))]

// ---------- Dependencias/Crates para cada modo ----------
#[cfg(feature = "firmware")]
extern crate alloc;
#[cfg(feature = "firmware")]
use esp_backtrace as _;
#[cfg(feature = "firmware")]
use core::mem::MaybeUninit;

// ---------- Módulos internos del proyecto ----------
pub mod relay;
pub mod config;
pub mod ota;
pub mod proto;
pub mod net;

// ========== Puntos de entrada según el modo ==========

// --- FIRMWARE (ESP32, Embassy, no_std) ---
#[cfg(feature = "firmware")]
extern crate esp_alloc;

#[cfg(feature = "firmware")]
#[esp_hal_embassy::main]
async fn main(_spawner: embassy_executor::Spawner) -> ! {
    esp_println::println!("==> Entrando al main (firmware)");
    init_heap();
    esp_println::println!("==> Heap inicializado correctamente");
    
    let _peripherals = esp_hal::init(esp_hal::Config::default());
    esp_println::println!("⚙️ Ave Omnissiah! El ritual de encendido del ESP32 ha comenzado.");

    // Log de arranque visible en picocom
    esp_println::println!("🟢 ESP32 Relay Controller iniciado. Esperando comandos...");

    firmware::run().await
}

#[cfg(feature = "firmware")]
fn init_heap() {
    use core::ptr::addr_of_mut;
    const HEAP_SIZE: usize = 32 * 1024; // 32 KB
    static mut HEAP: MaybeUninit<[u8; HEAP_SIZE]> = MaybeUninit::uninit();

    unsafe {
        esp_alloc::HEAP.add_region(esp_alloc::HeapRegion::new(
            addr_of_mut!(HEAP) as *mut u8,
            HEAP_SIZE,
            esp_alloc::MemoryCapability::Internal.into(),
        ));
    }
}

// Manejadores de interrupciones requeridos por esp-hal
#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn DefaultHandler() {}

// Interrupciones de nivel
#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn level4_interrupt() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn level5_interrupt() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn level6_interrupt() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn level7_interrupt() {
    DefaultHandler();
}

// Interrupciones de software
#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn Software0() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn Software1() {
    DefaultHandler();
}

// Interrupciones de timer
#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn Timer0() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn Timer1() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn Timer2() {
    DefaultHandler();
}

// Interrupciones especiales
#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn NMI() {
    DefaultHandler();
}

#[cfg(feature = "firmware")]
#[no_mangle]
extern "C" fn Profiling() {
    DefaultHandler();
}

// Macro para generar manejadores de periféricos
#[cfg(feature = "firmware")]
macro_rules! default_interrupt_handlers {
    ($($name:ident),*) => {
        $(
            #[no_mangle]
            extern "C" fn $name() {
                DefaultHandler();
            }
        )*
    };
}

#[cfg(feature = "firmware")]
default_interrupt_handlers!(
    WIFI_MAC, WIFI_NMI, WIFI_BB, BT_MAC, BT_BB, BT_BB_NMI, RWBT, RWBLE, RWBT_NMI, RWBLE_NMI,
    UHCI0, UHCI1, TG0_T0_LEVEL, TG0_T1_LEVEL, TG0_WDT_LEVEL, TG0_LACT_LEVEL,
    TG1_T0_LEVEL, TG1_T1_LEVEL, TG1_WDT_LEVEL, TG1_LACT_LEVEL, GPIO, GPIO_NMI,
    FROM_CPU_INTR0, FROM_CPU_INTR1, FROM_CPU_INTR2, FROM_CPU_INTR3,
    SPI0, SPI1, SPI2, SPI3, I2S0, I2S1, UART0, UART1, UART2, SDIO_HOST, ETH_MAC,
    MCPWM0, MCPWM1, MCPWM2, MCPWM3, LEDC, EFUSE, TWAI0, RTC_CORE, RMT, PCNT,
    I2C_EXT0, I2C_EXT1, RSA, SPI1_DMA, SPI2_DMA, SPI3_DMA, WDT, TIMER1, TIMER2,
    TG0_T0_EDGE, TG0_T1_EDGE, TG0_WDT_EDGE, TG0_LACT_EDGE,
    TG1_T0_EDGE, TG1_T1_EDGE, TG1_WDT_EDGE, TG1_LACT_EDGE,
    MMU_IA, MPU_IA, CACHE_IA
);

// --- ERROR DE COMPILACIÓN SI NO SE DEFINE UN MODO ---
#[cfg(not(any(feature = "firmware", feature = "pc-sim", feature = "web")))]
fn main() {
    panic!("[ERROR] Falta el dogma: selecciona una feature sagrada (firmware, pc-sim, o web) para invocar el espíritu máquina.");
}

// ========== Lógica FIRMWARE ==========

#[cfg(feature = "firmware")]
pub mod firmware {
    //! Lógica principal del modo firmware (para microcontrolador ESP32)
    //! Utiliza Embassy para multitarea cooperativa y timers.
    use embassy_time::{Duration, Timer};
    use crate::relay::SimulatedRelay;

    /// Ejecuta el sistema operativo mínimo del controlador de relés.
    pub async fn run() -> ! {
        esp_println::println!("🔧 Invocando el espíritu máquina de los relés...");
        let _relay_system = SimulatedRelay::new();

        // TODO: Aquí puedes inicializar GPIOs reales, etc.
        esp_println::println!("✅ Sistema de relés inicializado (simulado)");

        loop {
            esp_println::println!("💓 El pulso del Omnissiah mantiene el control de los relés...");
            Timer::after(Duration::from_secs(10)).await;
        }
    }
}

// ========== Pruebas unitarias básicas ==========
#[cfg(test)]
mod tests {
    #[test]
    fn test_basic_math() {
        assert_eq!(2 + 2, 4);
    }
}