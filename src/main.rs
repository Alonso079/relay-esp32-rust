#![cfg_attr(feature = "firmware", no_std)]
#![cfg_attr(feature = "firmware", no_main)]
#![cfg_attr(feature = "firmware", feature(impl_trait_in_assoc_type))] // 👈 ESTA LÍNEA FALTA

#[cfg(feature = "firmware")]
use esp_backtrace as _; // panic/exception handler

#[cfg(feature = "firmware")]
extern crate esp_alloc;

#[cfg(feature = "firmware")]
esp_bootloader_esp_idf::esp_app_desc!();

#[cfg(feature = "firmware")]
use core::mem::MaybeUninit;
#[cfg(feature = "firmware")]
use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "firmware")]
use log::LevelFilter;
#[cfg(all(feature = "firmware", not(feature = "firmware-minimal")))]
use static_cell::StaticCell;

// ---------- Módulos ----------
pub mod bluetooth;
pub mod config;
pub mod relay;

#[cfg(feature = "firmware")]
pub mod firmware; // lo dejamos aunque no lo usemos aún

#[cfg(feature = "firmware")]
pub mod mobile;

#[cfg(feature = "firmware")]
pub mod net;

#[cfg(all(feature = "firmware", not(feature = "firmware-minimal")))]
pub mod radio;

#[cfg(all(feature = "firmware", feature = "firmware-net"))]
pub mod portal;

// Stack de red embassy-net (solo cuando se usa firmware-net)
#[cfg(feature = "firmware-net")]
mod net_stack;

#[cfg(all(feature = "firmware", not(feature = "firmware-minimal")))]
static EXECUTOR: StaticCell<esp_hal_embassy::Executor> = StaticCell::new();

#[cfg(all(feature = "firmware", not(feature = "firmware-minimal")))]
#[embassy_executor::task]
async fn firmware_async_entry(peripherals: esp_hal::peripherals::Peripherals) -> ! {
    firmware::run(peripherals).await;
}

#[cfg(all(feature = "firmware", not(feature = "firmware-minimal")))]
#[esp_hal::main]
fn firmware_entry() -> ! {
    init_heap();
    init_logging();

    esp_println::println!("🚀 Firmware completo inicializando" );

    let config = esp_hal::Config::default();
    let peripherals = esp_hal::init(config);

    let executor = EXECUTOR.init(esp_hal_embassy::Executor::new());
    executor.run(|spawner| {
        spawner
            .spawn(firmware_async_entry(peripherals))
            .expect("No se pudo arrancar la tarea principal del firmware");
    });
}

// ========== FIRMWARE MINIMAL (solo este modo por ahora) ==========

#[cfg(all(feature = "firmware", feature = "firmware-minimal"))]
#[esp_hal::main]
fn firmware_minimal_entry() -> ! {
    init_heap();
    init_logging();

    esp_println::println!("==> Heap inicializado correctamente");

    let config = esp_hal::Config::default();
    let _peripherals = esp_hal::init(config);

    esp_println::println!("🧪 Entrando en modo diagnóstico síncrono (firmware-minimal)");

    firmware_minimal_loop()
}

#[cfg(all(feature = "firmware", feature = "firmware-minimal"))]
fn firmware_minimal_loop() -> ! {
    use esp_hal::time::{Duration, Instant};

    esp_println::println!("⚙️ Configuración base inicializada. Iniciando keep-alive...");

    let mut heartbeat: u32 = 0;
    loop {
        esp_println::println!("🔁 Diagnóstico keep-alive #{}", heartbeat);
        heartbeat = heartbeat.wrapping_add(1);

        let start = Instant::now();
        while Instant::now() - start < Duration::from_millis(1000) {
            core::hint::spin_loop();
        }
    }
}

// ========== Heap + Logging ==========

#[cfg(feature = "firmware")]
fn init_heap() {
    use core::ptr::addr_of_mut;

    const HEAP_SIZE: usize = 96 * 1024;
    static mut HEAP: MaybeUninit<[u8; HEAP_SIZE]> = MaybeUninit::uninit();

    unsafe {
        esp_alloc::HEAP.add_region(esp_alloc::HeapRegion::new(
            addr_of_mut!(HEAP) as *mut u8,
            HEAP_SIZE,
            esp_alloc::MemoryCapability::Internal.into(),
        ));
    }
}

#[cfg(feature = "firmware")]
fn init_logging() {
    static LOGGER_READY: AtomicBool = AtomicBool::new(false);

    if LOGGER_READY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        esp_println::logger::init_logger(LevelFilter::Info);
        esp_println::println!("📡 Logger esp-println inicializado (INFO)");
    }
}

// Host mode (por si compilas sin `firmware`)
#[cfg(not(feature = "firmware"))]
fn main() {
    println!("[ERROR] Selecciona la feature 'firmware' para construir en ESP32.");
}
#[cfg(feature = "firmware")]
#[no_mangle]
pub extern "C" fn DefaultHandler() {
    loop {
        // handler por defecto: bucle infinito
        core::hint::spin_loop();
    }
}
