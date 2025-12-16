//! API de control móvil para comandos provenientes de BLE/app
//!
//! Este módulo actúa como una cola de órdenes compartida entre el stack
//! Bluetooth (que recibe comandos de la app) y el firmware principal que
//! ejecuta las acciones físicas sobre los relés.

use crate::bluetooth::{BluetoothAction, BluetoothCommand, RelayTimingEntry};
use crate::config::ScenarioKind;
use crate::relay::RelayState;
use heapless::{Deque, Vec as HeaplessVec};
use spin::Mutex;

const MOBILE_QUEUE_DEPTH: usize = 12;
const MAX_RELAY_PROFILES: usize = 8;
const MAX_SEQUENCE_RELAYS: usize = 8;
const MAX_TIMING_RELAYS: usize = MAX_RELAY_PROFILES;
const DEFAULT_RELAY_ON_MS: u32 = 3_000;
const DEFAULT_SEQUENCE_DELAY_MS: u32 = 750;

type RelaySequence = HeaplessVec<u8, MAX_SEQUENCE_RELAYS>;

/// Evento pendiente que debe ejecutar el firmware.
#[derive(Clone, Debug)]
pub enum MobileEvent {
    RelayWrite { relay_id: u8, state: RelayState },
    RelayPulse { relay_id: u8, duration_ms: u32 },
    MotorDrop {
        relay_id: u8,
        down_ms: u32,
        hold_ms: Option<u32>,
        repeat: u8,
    },
    CycleStart { scenario: ScenarioKind },
    RequestClose,
    RelaySequence { relays: RelaySequence },
}

#[derive(Clone, Debug)]
pub struct MobileConfigSnapshot {
    pub scenario: ScenarioKind,
    pub pre_close_ms: u32,
    pub relay_profiles: HeaplessVec<RelayTimingProfile, MAX_RELAY_PROFILES>,
    pub sequence_delay_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayTimingProfile {
    pub relay_id: u8,
    pub on_ms: u32,
}

#[derive(Clone, Copy, Debug)]
pub enum CommandStatus {
    Accepted,
    Queued,
    SnapshotOnly,
}

#[derive(Clone, Debug)]
pub struct CommandOutcome {
    pub status: CommandStatus,
    pub snapshot: MobileConfigSnapshot,
    pub note: Option<&'static str>,
}

#[derive(Debug)]
pub enum MobileCommandError {
    QueueFull,
    InvalidRelay(u8),
    SequenceEmpty,
}

struct MobileState {
    scenario: ScenarioKind,
    pre_close_ms: u32,
    pending: Deque<MobileEvent, MOBILE_QUEUE_DEPTH>,
    relay_profiles: HeaplessVec<RelayTimingProfile, MAX_RELAY_PROFILES>,
    sequence_delay_ms: u32,
}

impl MobileState {
    const fn new() -> Self {
        Self {
            scenario: ScenarioKind::Ambos,
            pre_close_ms: 5_000,
            pending: Deque::new(),
            relay_profiles: HeaplessVec::new(),
            sequence_delay_ms: DEFAULT_SEQUENCE_DELAY_MS,
        }
    }

    fn snapshot(&self) -> MobileConfigSnapshot {
        MobileConfigSnapshot {
            scenario: self.scenario.clone(),
            pre_close_ms: self.pre_close_ms,
            relay_profiles: self.relay_profiles.clone(),
            sequence_delay_ms: self.sequence_delay_ms,
        }
    }

    fn push_event(&mut self, event: MobileEvent) -> Result<(), MobileCommandError> {
        self.pending
            .push_back(event)
            .map_err(|_| MobileCommandError::QueueFull)
    }

    fn relay_on_ms(&self, relay_id: u8) -> u32 {
        self.relay_profiles
            .iter()
            .find(|profile| profile.relay_id == relay_id)
            .map(|profile| profile.on_ms)
            .unwrap_or(DEFAULT_RELAY_ON_MS)
    }

    fn apply_profiles(
        &mut self,
        updates: &HeaplessVec<RelayTimingProfile, MAX_RELAY_PROFILES>,
    ) {
        self.ensure_default_profiles();
        for update in updates.iter() {
            if let Some(existing) = self
                .relay_profiles
                .iter_mut()
                .find(|profile| profile.relay_id == update.relay_id)
            {
                existing.on_ms = update.on_ms;
            } else if self.relay_profiles.push(update.clone()).is_err() {
                // Si está llena, reemplazamos el primero para garantizar que el nuevo perfil quede registrado
                if !self.relay_profiles.is_empty() {
                    self.relay_profiles.remove(0);
                    let _ = self.relay_profiles.push(update.clone());
                }
            }
        }
    }

    fn ensure_default_profiles(&mut self) {
        if self.relay_profiles.is_empty() {
            for profile in DEFAULT_RELAY_PROFILES.iter() {
                let _ = self.relay_profiles.push(*profile);
            }
        }
    }
}

const DEFAULT_RELAY_PROFILES: [RelayTimingProfile; 4] = [
    RelayTimingProfile {
        relay_id: 1,
        on_ms: 3_000,
    },
    RelayTimingProfile {
        relay_id: 2,
        on_ms: 3_000,
    },
    RelayTimingProfile {
        relay_id: 3,
        on_ms: 3_000,
    },
    RelayTimingProfile {
        relay_id: 4,
        on_ms: 3_000,
    },
];

fn default_sequence() -> RelaySequence {
    let mut relays = RelaySequence::new();
    for relay_id in 1..=4 {
        let _ = relays.push(relay_id);
    }
    relays
}

static STATE: Mutex<MobileState> = Mutex::new(MobileState::new());

/// Convierte un comando BLE en eventos consumibles por el firmware.
pub fn enqueue_command(
    command: BluetoothCommand,
) -> Result<CommandOutcome, MobileCommandError> {
    let mut shared = STATE.lock();
    shared.ensure_default_profiles();
    match command.action {
        BluetoothAction::RelayToggle {
            relay_id,
            state: target_state,
        } => {
            validate_relay(relay_id)?;
            match target_state {
                RelayState::On => {
                    let duration = shared.relay_on_ms(relay_id);
                    shared.push_event(MobileEvent::RelayPulse {
                        relay_id,
                        duration_ms: duration,
                    })?;
                    Ok(CommandOutcome {
                        status: CommandStatus::Queued,
                        snapshot: shared.snapshot(),
                        note: Some("RelayToggle -> pulse"),
                    })
                }
                RelayState::Off => {
                    shared.push_event(MobileEvent::RelayWrite {
                        relay_id,
                        state: RelayState::Off,
                    })?;
                    Ok(CommandOutcome {
                        status: CommandStatus::Queued,
                        snapshot: shared.snapshot(),
                        note: Some("RelayToggle -> off"),
                    })
                }
            }
        }
        BluetoothAction::MotorDrop {
            relay_id,
            down_ms,
            hold_ms,
            repeat,
        } => {
            validate_relay(relay_id)?;
            let repeat = repeat.unwrap_or(1).max(1);
            shared.push_event(MobileEvent::MotorDrop {
                relay_id,
                down_ms: down_ms.min(u32::MAX as u64) as u32,
                hold_ms: hold_ms.map(|v| v.min(u32::MAX as u64) as u32),
                repeat,
            })?;
            Ok(CommandOutcome {
                status: CommandStatus::Queued,
                snapshot: shared.snapshot(),
                note: Some("MotorDrop encolado"),
            })
        }
        BluetoothAction::CycleStart { scenario } => {
            let target = scenario.unwrap_or(shared.scenario.clone());
            shared.push_event(MobileEvent::CycleStart { scenario: target })?;
            Ok(CommandOutcome {
                status: CommandStatus::Queued,
                snapshot: shared.snapshot(),
                note: Some("CycleStart encolado"),
            })
        }
        BluetoothAction::SetScenario { scenario } => {
            shared.scenario = scenario;
            Ok(CommandOutcome {
                status: CommandStatus::Accepted,
                snapshot: shared.snapshot(),
                note: Some("Escenario actualizado"),
            })
        }
        BluetoothAction::RequestClose => {
            shared.push_event(MobileEvent::RequestClose)?;
            Ok(CommandOutcome {
                status: CommandStatus::Queued,
                snapshot: shared.snapshot(),
                note: Some("Cierre solicitado"),
            })
        }
        BluetoothAction::SetPreClose { millis } => {
            shared.pre_close_ms = millis;
            Ok(CommandOutcome {
                status: CommandStatus::Accepted,
                snapshot: shared.snapshot(),
                note: Some("PreClose actualizado"),
            })
        }
        BluetoothAction::GetPreClose => Ok(CommandOutcome {
            status: CommandStatus::SnapshotOnly,
            snapshot: shared.snapshot(),
            note: Some("Snapshot enviado"),
        }),
        BluetoothAction::SetRelayTimings {
            relays,
            sequence_delay_ms,
        } => {
            let updates = convert_entries(&relays)?;
            shared.apply_profiles(&updates);
            if let Some(delay) = sequence_delay_ms {
                shared.sequence_delay_ms = delay;
            }
            Ok(CommandOutcome {
                status: CommandStatus::Accepted,
                snapshot: shared.snapshot(),
                note: Some("Perfiles de relé actualizados"),
            })
        }
        BluetoothAction::GetRelayTimings => Ok(CommandOutcome {
            status: CommandStatus::SnapshotOnly,
            snapshot: shared.snapshot(),
            note: Some("Timings actuales"),
        }),
        BluetoothAction::RunRelaySequence { relays } => {
            let sequence = sanitize_sequence(relays)?;
            shared.push_event(MobileEvent::RelaySequence { relays: sequence })?;
            Ok(CommandOutcome {
                status: CommandStatus::Queued,
                snapshot: shared.snapshot(),
                note: Some("Secuencia programada"),
            })
        }
    }
}

/// Devuelve el siguiente evento pendiente para el firmware.
pub fn next_event() -> Option<MobileEvent> {
    let mut state = STATE.lock();
    state.pending.pop_front()
}

/// Obtiene un snapshot actual sin modificar la cola.
pub fn snapshot() -> MobileConfigSnapshot {
    let mut state = STATE.lock();
    state.ensure_default_profiles();
    state.snapshot()
}

/// Devuelve el tiempo configurado para mantener encendido un relé específico.
pub fn relay_on_duration(relay_id: u8) -> u32 {
    let mut state = STATE.lock();
    state.ensure_default_profiles();
    state.relay_on_ms(relay_id)
}

/// Devuelve el delay global entre pasos de secuencias.
pub fn sequence_delay_ms() -> u32 {
    let state = STATE.lock();
    state.sequence_delay_ms
}

fn validate_relay(relay_id: u8) -> Result<(), MobileCommandError> {
    if (1..=8).contains(&relay_id) {
        Ok(())
    } else {
        Err(MobileCommandError::InvalidRelay(relay_id))
    }
}

fn convert_entries(
    entries: &HeaplessVec<RelayTimingEntry, MAX_TIMING_RELAYS>,
) -> Result<HeaplessVec<RelayTimingProfile, MAX_RELAY_PROFILES>, MobileCommandError> {
    let mut profiles = HeaplessVec::new();
    for entry in entries.iter() {
        validate_relay(entry.relay_id)?;
        let _ = profiles.push(RelayTimingProfile {
            relay_id: entry.relay_id,
            on_ms: entry.on_ms,
        });
    }
    Ok(profiles)
}

fn sanitize_sequence(mut relays: RelaySequence) -> Result<RelaySequence, MobileCommandError> {
    if relays.is_empty() {
        relays = default_sequence();
    }

    if relays.is_empty() {
        return Err(MobileCommandError::SequenceEmpty);
    }

    let mut cleaned = RelaySequence::new();
    for relay_id in relays.into_iter() {
        validate_relay(relay_id)?;
        if cleaned.iter().any(|existing| *existing == relay_id) {
            continue;
        }
        let _ = cleaned.push(relay_id);
    }

    if cleaned.is_empty() {
        return Err(MobileCommandError::SequenceEmpty);
    }

    Ok(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enqueue_and_consume() {
        let cmd = BluetoothCommand {
            origin: None,
            action: BluetoothAction::RelayToggle {
                relay_id: 1,
                state: RelayState::On,
            },
        };
        enqueue_command(cmd).unwrap();
        let event = next_event().expect("evento");
        match event {
            MobileEvent::RelayPulse {
                relay_id,
                duration_ms,
            } => {
                assert_eq!(relay_id, 1);
                assert_eq!(duration_ms, DEFAULT_RELAY_ON_MS);
            }
            _ => panic!("Evento inesperado"),
        }
    }
}
