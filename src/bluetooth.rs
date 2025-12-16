//! Servicio Bluetooth abstracto para coordinar comandos enviados desde apps móviles
//! (vía BLE, BT clásico o transporte equivalente).
//! Actualmente provee un estado compartido y registro de comandos
//! para integrarse con la UI web y las APIs REST.

#![allow(dead_code)]

use crate::config::ScenarioKind;
use crate::relay::RelayState;
use heapless::{String as HeaplessString, Vec as HeaplessVec};
use serde::{Deserialize, Serialize};

type SyncMutex<T> = spin::Mutex<T>;
type SyncMutexGuard<'a, T> = spin::MutexGuard<'a, T>;

const MAX_DEVICES: usize = 4;
const NAME_CAP: usize = 32;
const MAX_TIMING_RELAYS: usize = 8;
const MAX_SEQUENCE_RELAYS: usize = 8;

type ShortString = HeaplessString<NAME_CAP>;
type RelayList = HeaplessVec<u8, MAX_SEQUENCE_RELAYS>;

/// Estado visible del stack Bluetooth para mostrar en la UI / API
#[derive(Clone, Serialize, Debug)]
pub struct BluetoothStatusSnapshot {
    pub enabled: bool,
    pub advertising: bool,
    pub connected_devices: HeaplessVec<BluetoothDevice, MAX_DEVICES>,
    pub last_command: Option<BluetoothCommand>,
}

/// Perfil simple para definir cuánto tiempo debe permanecer encendido cada relé al recibir comandos móviles
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct RelayTimingEntry {
    pub relay_id: u8,
    pub on_ms: u32,
}

#[derive(Clone, Serialize, Debug)]
pub struct BluetoothDevice {
    pub name: ShortString,
    pub rssi: i8,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct BluetoothCommand {
    #[serde(default)]
    pub origin: Option<ShortString>,
    #[serde(flatten)]
    pub action: BluetoothAction,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BluetoothAction {
    /// Programa una secuencia de bajada para un motor controlado por relé
    MotorDrop {
        relay_id: u8,
        down_ms: u64,
        #[serde(default)]
        hold_ms: Option<u64>,
        #[serde(default)]
        repeat: Option<u8>,
    },
    /// Enciende o apaga un relé específico de forma inmediata
    RelayToggle {
        relay_id: u8,
        state: RelayState,
    },
    /// Inicia el ciclo completo PN + barrera
    CycleStart {
        #[serde(default)]
        scenario: Option<ScenarioKind>,
    },
    /// Ajusta el escenario del selector DPDT de forma remota
    SetScenario {
        scenario: ScenarioKind,
    },
    /// Solicita el inicio del cierre (desde app Bluetooth)
    RequestClose,
    /// Establece el tiempo de pre-cierre en milisegundos
    SetPreClose {
        millis: u32,
    },
    /// Consulta el tiempo actual de pre-cierre
    GetPreClose,
    /// Actualiza los perfiles de tiempo por relé y, opcionalmente, el delay global entre pasos de una secuencia
    SetRelayTimings {
        relays: HeaplessVec<RelayTimingEntry, MAX_TIMING_RELAYS>,
        #[serde(default)]
        sequence_delay_ms: Option<u32>,
    },
    /// Obtiene un snapshot de los perfiles configurados
    GetRelayTimings,
    /// Ejecuta una secuencia secuencial de relés respetando los perfiles y el delay configurado
    RunRelaySequence {
        #[serde(default)]
        relays: RelayList,
    },
}

struct BluetoothState {
    enabled: bool,
    advertising: bool,
    connected_devices: HeaplessVec<BluetoothDevice, MAX_DEVICES>,
    last_command: Option<BluetoothCommand>,
}

impl BluetoothState {
    fn new() -> Self {
        Self {
            enabled: true,
            advertising: true,
            connected_devices: HeaplessVec::new(),
            last_command: None,
        }
    }

    fn snapshot(&self) -> BluetoothStatusSnapshot {
        BluetoothStatusSnapshot {
            enabled: self.enabled,
            advertising: self.advertising,
            connected_devices: self.connected_devices.clone(),
            last_command: self.last_command.clone(),
        }
    }

    fn note_connection(&mut self, name: &ShortString) {
        if let Some(device) = self.connected_devices.iter_mut().find(|d| d.name == *name) {
            device.rssi = device.rssi.saturating_add(1);
            return;
        }

        if self.connected_devices.is_full() {
            self.connected_devices.remove(0);
        }

        let device = BluetoothDevice {
            name: name.clone(),
            rssi: -45,
        };
        let _ = self.connected_devices.push(device);
    }
}

/// Servicio seguro para compartir estado Bluetooth entre tareas
pub struct BluetoothService {
    state: SyncMutex<BluetoothState>,
}

impl BluetoothService {
    pub fn new() -> Self {
        Self {
            state: SyncMutex::new(BluetoothState::new()),
        }
    }

    pub fn status(&self) -> BluetoothStatusSnapshot {
        self.with_state_ref(|state| state.snapshot())
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.with_state(|state| state.enabled = enabled);
    }

    pub fn set_advertising(&self, advertising: bool) {
        self.with_state(|state| state.advertising = advertising);
    }

    pub fn record_command(&self, command: &BluetoothCommand) {
        self.with_state(|state| {
            state.last_command = Some(command.clone());
            if let Some(origin) = &command.origin {
                state.note_connection(origin);
            }
        });
    }

    pub fn register_origin(&self, origin: &Option<ShortString>) {
        if let Some(origin_name) = origin {
            self.with_state(|state| state.note_connection(origin_name));
        }
    }

    fn with_state<R>(&self, f: impl FnOnce(&mut BluetoothState) -> R) -> R {
        let mut guard: SyncMutexGuard<'_, BluetoothState> = self.state.lock();
        f(&mut *guard)
    }

    fn with_state_ref<R>(&self, f: impl FnOnce(&BluetoothState) -> R) -> R {
        let guard: SyncMutexGuard<'_, BluetoothState> = self.state.lock();
        f(&*guard)
    }
}
