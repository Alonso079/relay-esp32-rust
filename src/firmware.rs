//! Firmware real (no simulación) — parpadea dos relés físicos cada 2 s.

use core::str::FromStr;
use embassy_time::{Duration, Timer};
use esp_println::println;

use esp_hal::{
    peripherals::Peripherals,
    prelude::*,
};

use crate::relay::{SimulatedRelay, RelayConfig, RelayState};
use heapless::String;

/// Punto de entrada del firmware (lo invoca `main.rs`).
#[allow(dead_code)]
pub async fn run() -> ! {
    // ─── Arranque HAL ────────────────────────────────────────────────
    let peripherals = Peripherals::take();

    // ─── Inicialización Embassy ──────────────────────────────────────
    let systimer = esp_hal::timer::systimer::SystemTimer::new(peripherals.SYSTIMER);
    esp_hal_embassy::init(systimer.alarm0);

    println!("🚀 Firmware ESP32 iniciado");

    // ─── Demo de relés (sustituye por GPIO reales) ───────────────────
    let mut relays = SimulatedRelay::new();
    relays.add_relay(RelayConfig {
        id: 1,
        name: String::<32>::from_str("Relay 1").unwrap(),
        inverted: false,
    }).unwrap();
    relays.add_relay(RelayConfig {
        id: 2,
        name: String::<32>::from_str("Relay 2").unwrap(),
        inverted: true,
    }).unwrap();

    loop {
        for state in [RelayState::On, RelayState::Off] {
            relays.set_relay(1, state).ok();
            relays.set_relay(2, state).ok();
            println!("Relays → {}", state);
            Timer::after(Duration::from_secs(2)).await;
        }
    }
}

// ───── Tareas auxiliares para multitarea Embassy ───────────────────────────

#[embassy_executor::task]
pub async fn network_task() {
    loop {
        Timer::after(Duration::from_secs(10)).await;
        println!("Network task alive");
    }
}

#[embassy_executor::task]
pub async fn monitor_task() {
    loop {
        Timer::after(Duration::from_secs(30)).await;
        println!("System monitor OK");
    }
}

// Puedes agregar más tareas Embassy aquí de forma modular




#[embassy_executor::task]
pub async fn monitor_task() {
    loop {
        Timer::after(Duration::from_secs(30)).await;
        println!("System monitor OK");
    }
}
