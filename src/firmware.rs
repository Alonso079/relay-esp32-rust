//! Firmware real con 8 relés, selector rotativo de 3 posiciones
//! y un semáforo implementado en los últimos 3 relés.

use embassy_time::{Duration, Timer};
use esp_println::println;
use heapless::Vec;

use esp_hal::{
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    peripherals::Peripherals,
    timer::timg::TimerGroup,
};

#[cfg(not(feature = "firmware-minimal"))]
use crate::radio;
#[cfg(not(feature = "firmware-minimal"))]
use crate::{
    config::ScenarioKind,
    mobile::{self, MobileEvent},
    relay::RelayState,
};

const RELAY_ACTIVE_LOW: bool = true;
const LOOP_DELAY_MS: u64 = 10;
const RELAY_COUNT: usize = 8;
const MAX_TRIGGER_QUEUE: usize = 8;
const REMOTE_ACTIVE_HIGH: bool = false; // true = COM→3V3 con pulldown, false = COM→GND con pull-up
const CHANNEL_DEBUG_ENABLED: bool = true;
const CHANNEL_DEBUG_LOG_INTERVAL_LOOPS: u32 = 20; // ~200 ms con LOOP_DELAY_MS = 10

const CH1_GPIO: &str = "GPIO13";
const CH2_GPIO: &str = "GPIO12";
const CH3_GPIO: &str = "GPIO14";
const CH4_GPIO: &str = "GPIO27";

const CH1_MULTI_RELAYS: &[usize; 2] = &[0, 1];
const CH2_MULTI_RELAYS: &[usize; 2] = &[0, 2];
const RELAY_INDEX_SEMAFORO_AMARILLO: usize = 6;
const RELAY_INDEX_AUXILIAR: usize = 7;
const CH1_RELAY7_DELAY_MS: u64 = 3_000;
const CH2_RELAY1_DELAY_MS: u64 = 3_000;
const CH2_RELAY1_PULSE_MS: u32 = 1_000;
const CH2_RELAY3_PULSE_MS: u32 = 1_000;

#[derive(Clone, Copy)]
struct RelayDescriptor {
    label: &'static str,
    gpio_label: &'static str,
}

const RELAY_DESCRIPTORS: [RelayDescriptor; RELAY_COUNT] = [
    RelayDescriptor {
        label: "Relé 1 - PN Arriba",
        gpio_label: "GPIO4",
    },
    RelayDescriptor {
        label: "Relé 2 - PN Abajo",
        gpio_label: "GPIO16",
    },
    RelayDescriptor {
        label: "Relé 3 - Barrera Arriba",
        gpio_label: "GPIO17",
    },
    RelayDescriptor {
        label: "Relé 4 - Barrera Abajo",
        gpio_label: "GPIO18",
    },
    RelayDescriptor {
        label: "Relé 5 - Semáforo Verde",
        gpio_label: "GPIO19",
    },
    RelayDescriptor {
        label: "Relé 6 - Semáforo Rojo",
        gpio_label: "GPIO21",
    },
    RelayDescriptor {
        label: "Relé 7 - Semáforo Amarillo",
        gpio_label: "GPIO22",
    },
    RelayDescriptor {
        label: "Relé 8 - Auxiliar",
        gpio_label: "GPIO23",
    },
];

#[derive(Clone, Copy)]
enum ButtonAction {
    #[allow(dead_code)]
    Toggle { relay_index: usize },
    #[allow(dead_code)]
    Pulse { relay_index: usize, duration_ms: u32 },
    MultiPulse { relays: &'static [usize], duration_ms: u32 },
}

#[derive(Clone, Copy)]
struct ChannelBinding {
    name: &'static str,
    gpio_label: &'static str,
    action: ButtonAction,
}

#[derive(Default)]
struct ChannelInterlock {
    ch1_locked: bool,
    ch2_locked: bool,
}

impl ChannelInterlock {
    fn should_block(&self, binding: &ChannelBinding) -> bool {
        match binding.name {
            "CH1" => self.ch1_locked,
            "CH2" => self.ch2_locked,
            _ => false,
        }
    }

    fn notify_trigger(&mut self, binding: &ChannelBinding) {
        match binding.name {
            "CH1" => {
                self.ch1_locked = true;
                self.ch2_locked = false;
            }
            "CH2" => {
                self.ch2_locked = true;
                self.ch1_locked = false;
            }
            _ => {}
        }
    }
}

const REMOTE_CHANNEL_BINDINGS: [ChannelBinding; 4] = [
    ChannelBinding {
        name: "CH1",
        gpio_label: CH1_GPIO,
        action: ButtonAction::MultiPulse {
            relays: CH1_MULTI_RELAYS,
            duration_ms: 1_000,
        },
    },
    ChannelBinding {
        name: "CH2",
        gpio_label: CH2_GPIO,
        action: ButtonAction::MultiPulse {
            relays: CH2_MULTI_RELAYS,
            duration_ms: 1_000,
        },
    },
    ChannelBinding {
        name: "CH3",
        gpio_label: CH3_GPIO,
        action: ButtonAction::Pulse {
            relay_index: 0,
            duration_ms: 1_000,
        },
    },
    ChannelBinding {
        name: "CH4",
        gpio_label: CH4_GPIO,
        action: ButtonAction::Pulse {
            relay_index: 3,
            duration_ms: 1_000,
        },
    },
];

struct RelayHandle<'a> {
    descriptor: RelayDescriptor,
    pin: Output<'a>,
    is_on: bool,
}

impl<'a> RelayHandle<'a> {
    fn new(descriptor: RelayDescriptor, mut pin: Output<'a>) -> Self {
        relay_off(&mut pin);
        Self {
            descriptor,
            pin,
            is_on: false,
        }
    }

    fn ensure_on(&mut self) {
        if !self.is_on {
            relay_on(&mut self.pin);
            self.is_on = true;
        }
    }

    fn ensure_off(&mut self) {
        if self.is_on {
            relay_off(&mut self.pin);
            self.is_on = false;
        }
    }

    fn toggle(&mut self) {
        if self.is_on {
            self.ensure_off();
        } else {
            self.ensure_on();
        }
    }

    async fn pulse(&mut self, duration_ms: u32) {
        self.ensure_on();
        Timer::after(Duration::from_millis(duration_ms as u64)).await;
        self.ensure_off();
    }
}

#[derive(Clone, Copy)]
struct TriggeredAction {
    binding: ChannelBinding,
}

struct RemoteInput<'a> {
    binding: ChannelBinding,
    pin: Input<'a>,
    last_level: bool,
}

impl<'a> RemoteInput<'a> {
    fn new(binding: ChannelBinding, pin: Input<'a>) -> Self {
        let last_level = pin.is_high();
        Self {
            binding,
            pin,
            last_level,
        }
    }

    fn sample(&mut self, queue: &mut Vec<TriggeredAction, MAX_TRIGGER_QUEUE>) -> bool {
        let now_level = self.pin.is_high();
        let pressed = if REMOTE_ACTIVE_HIGH {
            now_level
        } else {
            !now_level
        };
        let last_pressed = if REMOTE_ACTIVE_HIGH {
            self.last_level
        } else {
            !self.last_level
        };
        let trigger = pressed && !last_pressed;

        if trigger {
            if queue.push(TriggeredAction { binding: self.binding }).is_err() {
                println!(
                    "⚠️ Cola de acciones llena, se descarta {}",
                    self.binding.name
                );
            }
        }
        self.last_level = now_level;
        pressed
    }
}

/// Punto de entrada del firmware (lo invoca `main.rs`).
#[cfg(not(feature = "firmware-minimal"))]
#[allow(dead_code)]
pub async fn run(peripherals: Peripherals) -> ! {
    let Peripherals {
        GPIO4,
        GPIO16,
        GPIO17,
        GPIO18,
        GPIO19,
        GPIO21,
        GPIO22,
        GPIO23,
        GPIO12,
        GPIO13,
        GPIO14,
        GPIO27,
        TIMG0,
        RNG,
        #[cfg(feature = "firmware-net")]
        WIFI,
        BT,
        ..
    } = peripherals;

    // Use two timers from the same TimerGroup: one for Embassy, one for esp-wifi
    let timg0 = TimerGroup::new(TIMG0);
    let embassy_timer = timg0.timer0;
    let wifi_timer = timg0.timer1;

    esp_hal_embassy::init(embassy_timer);
    println!("🚀 Firmware ESP32 iniciado (GE-RCV1 + 8 relés)");

    let mut relays = [
        RelayHandle::new(
            RELAY_DESCRIPTORS[0],
            Output::new(GPIO4, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[1],
            Output::new(GPIO16, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[2],
            Output::new(GPIO17, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[3],
            Output::new(GPIO18, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[4],
            Output::new(GPIO19, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[5],
            Output::new(GPIO21, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[6],
            Output::new(GPIO22, Level::High, OutputConfig::default()),
        ),
        RelayHandle::new(
            RELAY_DESCRIPTORS[7],
            Output::new(GPIO23, Level::High, OutputConfig::default()),
        ),
    ];

    println!(
        "Relés inicializados en OFF: {:?}",
        RELAY_DESCRIPTORS
            .iter()
            .map(|d| d.gpio_label)
            .collect::<Vec<&str, RELAY_COUNT>>()
    );

    // Entradas del receptor GE-RCV1 (CH1 -> GPIO13, CH2 -> GPIO12, CH3 -> GPIO14, CH4 -> GPIO27)
    // Configuramos pull-down para mantenerlos en LOW mientras el receptor no envíe señal.
    let pull_cfg = if REMOTE_ACTIVE_HIGH {
        Pull::Down
    } else {
        Pull::Up
    };
    let input_cfg = InputConfig::default().with_pull(pull_cfg);
    let mut remote_channels = [
        RemoteInput::new(REMOTE_CHANNEL_BINDINGS[0], Input::new(GPIO13, input_cfg)),
        RemoteInput::new(REMOTE_CHANNEL_BINDINGS[1], Input::new(GPIO12, input_cfg)),
        RemoteInput::new(REMOTE_CHANNEL_BINDINGS[2], Input::new(GPIO14, input_cfg)),
        RemoteInput::new(REMOTE_CHANNEL_BINDINGS[3], Input::new(GPIO27, input_cfg)),
    ];

    if let Err(err) =
        radio::init(
            wifi_timer,
            esp_hal::rng::Rng::new(RNG),
            #[cfg(feature = "firmware-net")]
            WIFI,
            BT,
        )
        .await
    {
        esp_println::println!("❗️ Error inicializando radio: {:?}", err);
    }

    println!("GE-RCV1 listo, esperando botones...");

    let mut loop_counter: u32 = 0;
    let mut interlock = ChannelInterlock::default();

    loop {
        let mut queue: Vec<TriggeredAction, MAX_TRIGGER_QUEUE> = Vec::new();
        let mut channel_levels = [false; REMOTE_CHANNEL_BINDINGS.len()];
        for (idx, channel) in remote_channels.iter_mut().enumerate() {
            channel_levels[idx] = channel.sample(&mut queue);
        }

        if CHANNEL_DEBUG_ENABLED
            && CHANNEL_DEBUG_LOG_INTERVAL_LOOPS > 0
            && loop_counter % CHANNEL_DEBUG_LOG_INTERVAL_LOOPS == 0
        {
            println!(
                "CH1={} CH2={} CH3={} CH4={}",
                channel_levels[0], channel_levels[1], channel_levels[2], channel_levels[3]
            );
        }

        loop_counter = loop_counter.wrapping_add(1);

        for action in queue.into_iter() {
            if interlock.should_block(&action.binding) {
                println!(
                    "🚫 {} bloqueado hasta que el otro canal sea presionado",
                    action.binding.name
                );
                continue;
            }
            handle_button_action(action, &mut relays).await;
            interlock.notify_trigger(&action.binding);
        }

        process_mobile_events(&mut relays).await;

        Timer::after(Duration::from_millis(LOOP_DELAY_MS)).await;
    }
}

#[cfg(not(feature = "firmware-minimal"))]
async fn handle_button_action<'a>(action: TriggeredAction, relays: &mut [RelayHandle<'a>]) {
    let channel = action.binding;
    match channel.action {
        ButtonAction::Toggle { relay_index } => {
            if let Some(relay) = relays.get_mut(relay_index) {
                println!(
                    "GE-RCV1: {} ({}) -> toggle {} ({})",
                    channel.name,
                    channel.gpio_label,
                    relay.descriptor.label,
                    relay.descriptor.gpio_label
                );
                relay.toggle();
            } else {
                println!(
                    "⚠️ Canal {} mapeado a relé inválido {}",
                    channel.name,
                    relay_index + 1
                );
            }
        }
        ButtonAction::Pulse {
            relay_index,
            duration_ms,
        } => {
            if let Some(relay) = relays.get_mut(relay_index) {
                let relay_id = (relay_index + 1) as u8;
                let configured = configured_duration_for(relay_id, duration_ms);
                println!(
                    "GE-RCV1: {} ({}) -> pulso {} ({}) por {} ms",
                    channel.name,
                    channel.gpio_label,
                    relay.descriptor.label,
                    relay.descriptor.gpio_label,
                    configured
                );
                relay.pulse(configured).await;
            } else {
                println!(
                    "⚠️ Canal {} mapeado a relé inválido {}",
                    channel.name,
                    relay_index + 1
                );
            }
        }
        ButtonAction::MultiPulse {
            relays: relay_indices,
            duration_ms,
        } => {
            println!(
                "GE-RCV1: {} ({}) -> pulso conjunto {:?} por {} ms",
                channel.name,
                channel.gpio_label,
                relay_indices,
                duration_ms
            );

            let is_channel_ch2 = channel.name == "CH2";
            if is_channel_ch2 {
                match relays.get_mut(RELAY_INDEX_SEMAFORO_AMARILLO) {
                    Some(yellow) => {
                        println!("   ↳ CH2 apaga el relé 7 (semáforo amarillo)");
                        yellow.ensure_off();
                    }
                    None => {
                        println!(
                            "⚠️ CH2 no pudo acceder al relé 7 (índice fuera de rango)"
                        );
                    }
                }

                match relays.get_mut(RELAY_INDEX_AUXILIAR) {
                    Some(aux) => {
                        println!("   ↳ CH2 enciende inmediatamente el relé 8 (auxiliar)");
                        aux.ensure_on();
                    }
                    None => {
                        println!(
                            "⚠️ CH2 no pudo acceder al relé 8 (índice fuera de rango)"
                        );
                    }
                }

                handle_ch2_relay_sequence(relays).await;
                return;
            }

            let mut any_valid = false;
            for &idx in relay_indices.iter() {
                if let Some(relay) = relays.get_mut(idx) {
                    relay.ensure_on();
                    any_valid = true;
                } else {
                    println!(
                        "⚠️ Canal {} referencia relé inválido {}",
                        channel.name,
                        idx + 1
                    );
                }
            }

            let is_channel_ch1 = channel.name == "CH1";

            if any_valid {
                let duration_us = duration_ms as u64;
                if is_channel_ch1 {
                    match relays.get_mut(RELAY_INDEX_AUXILIAR) {
                        Some(aux) => {
                            println!("   ↳ CH1 apaga el relé 8 (auxiliar)");
                            aux.ensure_off();
                        }
                        None => {
                            println!(
                                "⚠️ CH1 no pudo acceder al relé 8 (índice fuera de rango)"
                            );
                        }
                    }

                    if CH1_RELAY7_DELAY_MS <= duration_us {
                        if CH1_RELAY7_DELAY_MS > 0 {
                            Timer::after(Duration::from_millis(CH1_RELAY7_DELAY_MS)).await;
                        }
                        activate_ch1_relay7(relays);
                        let remaining = duration_us - CH1_RELAY7_DELAY_MS;
                        if remaining > 0 {
                            Timer::after(Duration::from_millis(remaining)).await;
                        }
                        ensure_relays_off(relays, relay_indices);
                    } else {
                        if duration_us > 0 {
                            Timer::after(Duration::from_millis(duration_us)).await;
                        }
                        ensure_relays_off(relays, relay_indices);
                        let extra_wait = CH1_RELAY7_DELAY_MS - duration_us;
                        Timer::after(Duration::from_millis(extra_wait)).await;
                        activate_ch1_relay7(relays);
                    }
                } else {
                    if duration_us > 0 {
                        Timer::after(Duration::from_millis(duration_us)).await;
                    }
                    ensure_relays_off(relays, relay_indices);
                }
            }
        }
    }
}

#[cfg(not(feature = "firmware-minimal"))]
async fn process_mobile_events(relays: &mut [RelayHandle<'_>]) {
    while let Some(event) = mobile::next_event() {
        handle_mobile_event(event, relays).await;
    }
}

#[cfg(not(feature = "firmware-minimal"))]
async fn handle_mobile_event(event: MobileEvent, relays: &mut [RelayHandle<'_>]) {
    match event {
        MobileEvent::RelayWrite { relay_id, state } => {
            if let Some(idx) = relay_index(relay_id, relays.len()) {
                let relay = &mut relays[idx];
                match state {
                    RelayState::On => relay.ensure_on(),
                    RelayState::Off => relay.ensure_off(),
                }
                println!("📱 BLE -> Relé {} {:?}", relay_id, state);
            } else {
                println!("⚠️ BLE solicitó relé inválido {}", relay_id);
            }
        }
        MobileEvent::RelayPulse {
            relay_id,
            duration_ms,
        } => {
            if let Some(idx) = relay_index(relay_id, relays.len()) {
                let relay = &mut relays[idx];
                println!("📱 BLE -> pulso relé {} por {} ms", relay_id, duration_ms);
                relay.pulse(duration_ms).await;
            } else {
                println!("⚠️ BLE solicitó pulso inválido {}", relay_id);
            }
        }
        MobileEvent::MotorDrop {
            relay_id,
            down_ms,
            hold_ms,
            repeat,
        } => {
            if let Some(idx) = relay_index(relay_id, relays.len()) {
                let relay = &mut relays[idx];
                let iterations = repeat.max(1);
                println!(
                    "📱 BLE -> motor {} ({} repeticiones de {} ms)",
                    relay_id, iterations, down_ms
                );
                for cycle in 0..iterations {
                    println!("   ↳ ciclo {}", cycle + 1);
                    relay.pulse(down_ms).await;
                    if let Some(hold) = hold_ms {
                        Timer::after(Duration::from_millis(hold as u64)).await;
                    }
                }
            } else {
                println!("⚠️ MotorDrop apunta a relé inválido {}", relay_id);
            }
        }
        MobileEvent::CycleStart { scenario } => {
            println!("▶️ Ciclo remoto solicitado ({})", scenario.label());
            run_cycle_via_bindings(scenario, relays).await;
        }
        MobileEvent::RequestClose => {
            println!("📱 Solicitud de cierre remoto (BLE)");
            if !trigger_binding_by_index(3, relays).await {
                println!("⚠️ No existe binding CH4 para cerrar");
            }
        }
        MobileEvent::RelaySequence { relays: sequence } => {
            if sequence.is_empty() {
                println!("⚠️ Secuencia BLE vacía ignorada");
                return;
            }
            let total = sequence.len();
            let delay_ms = mobile::sequence_delay_ms();
            println!("📱 BLE -> secuencia {:?}", sequence);
            for (idx, relay_id) in sequence.into_iter().enumerate() {
                if let Some(relay_idx) = relay_index(relay_id, relays.len()) {
                    let duration = configured_duration_for(relay_id, 0);
                    println!(
                        "   ↳ paso {}: relé {} por {} ms",
                        idx + 1,
                        relay_id,
                        duration
                    );
                    relays[relay_idx].pulse(duration).await;
                    if idx + 1 != total && delay_ms > 0 {
                        Timer::after(Duration::from_millis(delay_ms as u64)).await;
                    }
                } else {
                    println!("⚠️ Secuencia refiere relé inválido {}", relay_id);
                }
            }
        }
    }
}

#[cfg(not(feature = "firmware-minimal"))]
async fn run_cycle_via_bindings(scenario: ScenarioKind, relays: &mut [RelayHandle<'_>]) {
    if scenario.includes_pn() {
        let _ = trigger_binding_by_index(0, relays).await;
    }
    if scenario.includes_barrera() {
        let _ = trigger_binding_by_index(1, relays).await;
    }
}

#[cfg(not(feature = "firmware-minimal"))]
async fn trigger_binding_by_index(
    index: usize,
    relays: &mut [RelayHandle<'_>],
) -> bool {
    if let Some(binding) = REMOTE_CHANNEL_BINDINGS.get(index).copied() {
        handle_button_action(TriggeredAction { binding }, relays).await;
        true
    } else {
        false
    }
}

#[cfg(not(feature = "firmware-minimal"))]
fn relay_index(relay_id: u8, total: usize) -> Option<usize> {
    if relay_id == 0 {
        return None;
    }
    let idx = (relay_id - 1) as usize;
    (idx < total).then_some(idx)
}

#[cfg(not(feature = "firmware-minimal"))]
fn configured_duration_for(relay_id: u8, fallback: u32) -> u32 {
    let configured = mobile::relay_on_duration(relay_id);
    if configured > 0 {
        configured
    } else {
        fallback
    }
}

fn ensure_relays_off(relays: &mut [RelayHandle<'_>], indices: &[usize]) {
    for &idx in indices.iter() {
        if let Some(relay) = relays.get_mut(idx) {
            relay.ensure_off();
        } else {
            println!("⚠️ Solicitud de apagado para relé inválido {}", idx + 1);
        }
    }
}

fn activate_ch1_relay7(relays: &mut [RelayHandle<'_>]) {
    if let Some(relay) = relays.get_mut(RELAY_INDEX_SEMAFORO_AMARILLO) {
        println!(
            "   ↳ CH1 activa el relé 7 (semáforo amarillo) tras {} ms",
            CH1_RELAY7_DELAY_MS
        );
        relay.ensure_on();
    } else {
        println!("⚠️ CH1 no encontró el relé 7 (índice fuera de rango)");
    }
}

#[cfg(not(feature = "firmware-minimal"))]
async fn handle_ch2_relay_sequence(relays: &mut [RelayHandle<'_>]) {
    let relay1_idx = CH2_MULTI_RELAYS[0];
    let relay3_idx = CH2_MULTI_RELAYS[1];

    if let Some(relay) = relays.get_mut(relay3_idx) {
        println!(
            "   ↳ CH2 activa de inmediato {} ({}) por {} ms",
            relay.descriptor.label,
            relay.descriptor.gpio_label,
            CH2_RELAY3_PULSE_MS
        );
        relay.ensure_on();
    } else {
        println!(
            "⚠️ CH2 no pudo acceder al relé {} (índice fuera de rango)",
            relay3_idx + 1
        );
    }

    let mut elapsed = 0u64;
    if CH2_RELAY3_PULSE_MS > 0 {
        Timer::after(Duration::from_millis(CH2_RELAY3_PULSE_MS as u64)).await;
        elapsed = CH2_RELAY3_PULSE_MS as u64;
    }

    if let Some(relay) = relays.get_mut(relay3_idx) {
        relay.ensure_off();
    }

    if CH2_RELAY1_DELAY_MS > elapsed {
        let wait_ms = CH2_RELAY1_DELAY_MS - elapsed;
        Timer::after(Duration::from_millis(wait_ms)).await;
    }

    if let Some(relay) = relays.get_mut(relay1_idx) {
        println!(
            "   ↳ CH2 enciende {} ({}) tras {} ms por {} ms",
            relay.descriptor.label,
            relay.descriptor.gpio_label,
            CH2_RELAY1_DELAY_MS,
            CH2_RELAY1_PULSE_MS
        );
        relay.ensure_on();
    } else {
        println!(
            "⚠️ CH2 no pudo acceder al relé {} (índice fuera de rango)",
            relay1_idx + 1
        );
        return;
    }

    if CH2_RELAY1_PULSE_MS > 0 {
        Timer::after(Duration::from_millis(CH2_RELAY1_PULSE_MS as u64)).await;
    }

    if let Some(relay) = relays.get_mut(relay1_idx) {
        relay.ensure_off();
    }
}

fn relay_on(pin: &mut Output<'_>) {
    if RELAY_ACTIVE_LOW {
        pin.set_low();
    } else {
        pin.set_high();
    }
}

fn relay_off(pin: &mut Output<'_>) {
    if RELAY_ACTIVE_LOW {
        pin.set_high();
    } else {
        pin.set_low();
    }
}

// ───── Tareas auxiliares para multitarea Embassy ───────────────────────────

// Sólo cuando NO estás en firmware-minimal
#[cfg(not(feature = "firmware-minimal"))]
#[embassy_executor::task]
pub async fn network_task() {
    loop {
        Timer::after(Duration::from_secs(10)).await;
        println!("Network task alive");
    }
}

#[cfg(not(feature = "firmware-minimal"))]
#[embassy_executor::task]
pub async fn monitor_task() {
    loop {
        Timer::after(Duration::from_secs(30)).await;
        println!("System monitor OK");
    }
}
