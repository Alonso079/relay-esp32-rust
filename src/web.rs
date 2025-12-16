//! Servidor web para control de relés con interfaz gráfica

use axum::{
    body::Body,
    extract::State,
    http::{header, Request, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{Html, Json, Response},
    routing::{get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use serde_json::to_string_pretty;
use crate::relay::{SimulatedRelay, RelayController, RelayConfig, RelayState};
use crate::config::{
    AutomationConfig,
    AutomationRelayRoles,
    ConfigManager,
    RemoteActionMode,
    RemoteBinding,
    RemoteConfig,
    ScenarioKind,
    SystemConfig,
    WebServerConfig,
};
use crate::proto::tcp::{DingtianTcpServer};
use heapless::{String as HeaplessString, Vec as HeaplessVec};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::time::{sleep, Duration as TokioDuration};
use anyhow::Result;
use std::sync::{Arc, Mutex};
use std::io;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use crate::bluetooth::{BluetoothAction, BluetoothCommand, BluetoothService, BluetoothStatusSnapshot};

/// Estado compartido del servidor web
#[derive(Clone)]
pub struct AppState {
    pub relay_controller: Arc<Mutex<SimulatedRelay>>,
    pub config: Arc<Mutex<SystemConfig>>,
    pub bluetooth: Arc<BluetoothService>,
    pub automation: Arc<AutomationController>,
}

const PASSWORD_HEADER: &str = "x-app-password";
const CONFIG_PATH: &str = "config.json";

#[derive(Clone)]
struct AppPasswordGuard {
    enabled: bool,
    password: String,
}

impl AppPasswordGuard {
    fn new(web: &WebServerConfig) -> Self {
        Self {
            enabled: web.auth_enabled,
            password: web.password.as_str().to_string(),
        }
    }

    fn verify(&self, candidate: &str) -> bool {
        if !self.enabled {
            return true;
        }
        !candidate.is_empty() && candidate == self.password
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }
}

#[derive(Serialize, Deserialize)]
struct RelayStatus {
    id: u8,
    name: String,
    state: RelayState,
    inverted: bool,
}

#[derive(Deserialize)]
struct SetRelayRequest {
    id: u8,
    state: RelayState,
}

#[derive(Deserialize)]
struct RemoteBindingRequest {
    channel: u8,
    label: Option<String>,
    relay_id: u8,
    mode: RemoteActionMode,
    pulse_ms: u32,
    enabled: bool,
}

#[derive(Deserialize)]
struct RemoteConfigRequest {
    enabled: bool,
    active_high: bool,
    debounce_ms: u32,
    release_guard_ms: u32,
    bindings: Vec<RemoteBindingRequest>,
}

#[derive(Serialize, Deserialize)]
struct HeatMetalStatus {
    relay_id: u8,
    name: String,
    current_temp: f32,
    target_temp: f32,
    max_temp: f32,
    heating_active: bool,
    safety_enabled: bool,
}

#[derive(Deserialize)]
struct HeatMetalCommand {
    relay_id: u8,
    target_temp: Option<f32>,
    max_temp: Option<f32>,
    emergency_stop: Option<bool>,
}

#[derive(Deserialize)]
struct TemperatureUpdate {
    relay_id: u8,
    temperature: f32,
}

#[derive(Deserialize, Clone)]
struct MotorDropRequest {
    id: u8,
    down_ms: u64,
    hold_ms: Option<u64>,
    repeat: Option<u8>,
}

#[derive(Serialize)]
struct MotorDropResponse {
    id: u8,
    scheduled_ms: u64,
    repeat: u8,
}

const MOTOR_MIN_MS: u64 = 100;
const MOTOR_MAX_MS: u64 = 60_000;
const MOTOR_MAX_REPEAT: u8 = 5;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TriggerSource {
    LocalButton,
    Apacom,
    Web,
    Bluetooth,
}

impl TriggerSource {
    fn label(&self) -> &'static str {
        match self {
            TriggerSource::LocalButton => "Botón local",
            TriggerSource::Apacom => "Apacom",
            TriggerSource::Web => "Web UI",
            TriggerSource::Bluetooth => "Bluetooth",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CyclePhase {
    Idle,
    PreOpen,
    PnDown,
    BarreraUp,
    Verde,
    Amarillo,
    Rojo,
    PreClose,
    BarreraDown,
    PnUp,
    Completed,
    Fault,
}

impl Default for CyclePhase {
    fn default() -> Self {
        CyclePhase::Idle
    }
}

#[derive(Clone, Serialize)]
struct AutomationStatus {
    scenario: ScenarioKind,
    active: bool,
    phase: CyclePhase,
    last_origin: Option<String>,
    last_trigger_epoch_ms: Option<u64>,
    last_error: Option<String>,
    phase_total_ms: Option<u32>,
    phase_elapsed_ms: Option<u64>,
    phase_remaining_ms: Option<u64>,
    phase_started_epoch_ms: Option<u64>,
    timeline: AutomationTimings,
    pre_close_config_ms: u32,
    open_since_epoch_ms: Option<u64>,
}

struct AutomationState {
    scenario: ScenarioKind,
    phase: CyclePhase,
    active: bool,
    last_origin: Option<String>,
    last_trigger: Option<SystemTime>,
    last_error: Option<String>,
    phase_started: Option<SystemTime>,
    phase_duration_ms: Option<u32>,
    close_notify: Option<Arc<Notify>>,
    open_since: Option<SystemTime>,
}

impl AutomationState {
    fn status(&self, timings: AutomationTimings, pre_close_ms: u32) -> AutomationStatus {
        let phase_started_epoch_ms = self
            .phase_started
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64);

        let (phase_elapsed_ms, phase_remaining_ms) = match (self.phase_started, self.phase_duration_ms) {
            (Some(start), Some(total)) => {
                match SystemTime::now().duration_since(start) {
                    Ok(elapsed) => {
                        let elapsed_ms = elapsed.as_millis() as u64;
                        let remaining = if elapsed_ms >= total as u64 {
                            0
                        } else {
                            total as u64 - elapsed_ms
                        };
                        (Some(elapsed_ms), Some(remaining))
                    }
                    Err(_) => (Some(0), Some(total as u64)),
                }
            }
            _ => (None, None),
        };

        AutomationStatus {
            scenario: self.scenario,
            active: self.active,
            phase: self.phase,
            last_origin: self.last_origin.clone(),
            last_error: self.last_error.clone(),
            last_trigger_epoch_ms: self
                .last_trigger
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64),
            phase_total_ms: self.phase_duration_ms,
            phase_elapsed_ms,
            phase_remaining_ms,
            phase_started_epoch_ms,
            timeline: timings,
            pre_close_config_ms: pre_close_ms,
            open_since_epoch_ms: self
                .open_since
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64),
        }
    }
}

fn phase_label(phase: CyclePhase) -> &'static str {
    match phase {
        CyclePhase::Idle => "En espera",
        CyclePhase::PreOpen => "Pre-Open (amarillo)",
        CyclePhase::PnDown => "PN Bajando",
        CyclePhase::BarreraUp => "Barrera Abriendo",
        CyclePhase::Verde => "Semáforo Verde",
        CyclePhase::Amarillo => "Semáforo Amarillo",
        CyclePhase::Rojo => "Semáforo Rojo",
        CyclePhase::PreClose => "Pre-Cierre (amarillo)",
        CyclePhase::BarreraDown => "Barrera Bajando",
        CyclePhase::PnUp => "PN Subiendo",
        CyclePhase::Completed => "Ciclo Finalizado",
        CyclePhase::Fault => "Fallo / Emergencia",
    }
}

fn phase_duration_for_phase(phase: CyclePhase, config: &AutomationConfig) -> Option<u32> {
    match phase {
        CyclePhase::PreOpen => Some(config.pre_open_yellow_ms),
        CyclePhase::PnDown | CyclePhase::PnUp => Some(config.pn_move_ms),
        CyclePhase::BarreraUp | CyclePhase::BarreraDown => Some(config.barrera_move_ms),
        CyclePhase::Verde => Some(config.max_open_ms),
        CyclePhase::Amarillo => Some(config.amarillo_ms),
        CyclePhase::PreClose => Some(config.pre_close_yellow_ms),
        CyclePhase::Rojo => Some(config.rojo_ms),
        CyclePhase::Idle | CyclePhase::Completed | CyclePhase::Fault => None,
    }
}

#[derive(Clone)]
struct AutomationController {
    relays: Arc<Mutex<SimulatedRelay>>,
    config: AutomationConfig,
    roles: AutomationRelayRoles,
    state: Arc<Mutex<AutomationState>>,
    timings: AutomationTimings,
    pre_close_ms: Arc<AtomicU32>,
}

#[derive(Clone, Copy, Serialize)]
struct AutomationTimings {
    pn_down_ms: u32,
    pn_up_ms: u32,
    barrera_up_ms: u32,
    barrera_down_ms: u32,
    semaforo_verde_ms: u32,
    semaforo_amarillo_ms: u32,
    semaforo_rojo_ms: u32,
    pre_open_yellow_ms: u32,
    pre_close_yellow_ms: u32,
    max_open_ms: u32,
    relay_pulse_ms: u32,
}

impl AutomationTimings {
    fn from_config(config: &AutomationConfig) -> Self {
        Self {
            pn_down_ms: config.pn_move_ms,
            pn_up_ms: config.pn_move_ms,
            barrera_up_ms: config.barrera_move_ms,
            barrera_down_ms: config.barrera_move_ms,
            semaforo_verde_ms: config.max_open_ms,
            semaforo_amarillo_ms: config.pre_close_yellow_ms,
            semaforo_rojo_ms: config.rojo_ms,
            pre_open_yellow_ms: config.pre_open_yellow_ms,
            pre_close_yellow_ms: config.pre_close_yellow_ms,
            max_open_ms: config.max_open_ms,
            relay_pulse_ms: config.relay_pulse_ms,
        }
    }
}

impl AutomationController {
    fn new(relays: Arc<Mutex<SimulatedRelay>>, config: AutomationConfig) -> Self {
        let state = AutomationState {
            scenario: config.default_scenario,
            phase: CyclePhase::Idle,
            active: false,
            last_origin: None,
            last_trigger: None,
            last_error: None,
            phase_started: None,
            phase_duration_ms: None,
            close_notify: None,
            open_since: None,
        };
        Self {
            relays,
            roles: config.roles.clone(),
            config,
            state: Arc::new(Mutex::new(state)),
            timings: AutomationTimings::from_config(&config),
            pre_close_ms: Arc::new(AtomicU32::new(config.pre_close_yellow_ms)),
        }
    }

    fn status(&self) -> AutomationStatus {
        let current_pre_close = self.pre_close_ms.load(Ordering::Relaxed);
        let mut timeline = self.timings;
        timeline.pre_close_yellow_ms = current_pre_close;
        timeline.semaforo_amarillo_ms = current_pre_close;
        self.state
            .lock()
            .unwrap()
            .status(timeline, current_pre_close)
    }

    fn timings(&self) -> AutomationTimings {
        self.timings
    }

    fn set_pre_close_ms(&self, millis: u32) -> Result<(), &'static str> {
        const MIN: u32 = 1000;
        const MAX: u32 = 60000;
        if millis < MIN || millis > MAX {
            return Err("pre_close_out_of_range");
        }
        self.pre_close_ms.store(millis, Ordering::Relaxed);
        Ok(())
    }

    fn request_close(&self) -> Result<(), &'static str> {
        let notify = {
            let state = self.state.lock().unwrap();
            if !matches!(state.phase, CyclePhase::Verde) {
                return Err("not_open");
            }
            state.close_notify.clone()
        };
        if let Some(n) = notify {
            n.notify_waiters();
            Ok(())
        } else {
            Err("no_cycle")
        }
    }

    fn set_scenario(&self, scenario: ScenarioKind) {
        {
            let mut guard = self.state.lock().unwrap();
            guard.scenario = scenario;
            if !guard.scenario.is_operational() {
                guard.active = false;
                guard.phase = CyclePhase::Fault;
                guard.last_error = Some("scenario_blocked".to_string());
                guard.phase_started = None;
                guard.phase_duration_ms = None;
                guard.close_notify = None;
                guard.open_since = None;
            } else if !guard.active {
                guard.phase = CyclePhase::Idle;
                guard.last_error = None;
            }
        }

        if !scenario.is_operational() {
            if let Err(err) = set_semaforo_color(&self.relays, &self.roles, SemColor::Rojo) {
                log::warn!("No se pudo forzar semáforo en rojo durante fallo: {}", err);
            }
        }
    }

    fn determine_initial_phase(&self, scenario: ScenarioKind) -> CyclePhase {
        if self.config.pre_open_yellow_ms > 0 {
            CyclePhase::PreOpen
        } else if scenario.includes_pn() {
            CyclePhase::PnDown
        } else if scenario.includes_barrera() {
            CyclePhase::BarreraUp
        } else {
            CyclePhase::Verde
        }
    }

    fn start_cycle(
        &self,
        source: TriggerSource,
        scenario_override: Option<ScenarioKind>,
    ) -> Result<(), &'static str> {
        let scenario = {
            let mut guard = self.state.lock().unwrap();
            if guard.active {
                return Err("cycle_in_progress");
            }
            if let Some(s) = scenario_override {
                guard.scenario = s;
            }
            if !guard.scenario.is_operational() {
                guard.active = false;
                guard.phase = CyclePhase::Fault;
                guard.last_error = Some("scenario_blocked".to_string());
                guard.phase_duration_ms = None;
                guard.phase_started = None;
                return Err("scenario_blocked");
            }
            guard.active = true;
            guard.phase = self.determine_initial_phase(guard.scenario);
            guard.last_origin = Some(source.label().to_string());
            let now = SystemTime::now();
            guard.last_trigger = Some(now);
            guard.last_error = None;
            guard.phase_started = Some(now);
            guard.phase_duration_ms = phase_duration_for_phase(guard.phase, &self.config);
            guard.close_notify = None;
            guard.open_since = None;
            guard.scenario
        };

        let relays = Arc::clone(&self.relays);
        let config = self.config.clone();
        let roles = self.roles.clone();
        let state_handle = Arc::clone(&self.state);
        let pre_close_handle = Arc::clone(&self.pre_close_ms);
        tokio::spawn(async move {
            if let Err(err) = run_cycle(
                relays,
                config,
                roles,
                Arc::clone(&state_handle),
                scenario,
                pre_close_handle,
            )
            .await
            {
                let mut guard = state_handle.lock().unwrap();
                guard.active = false;
                guard.phase = CyclePhase::Idle;
                guard.last_error = Some(err);
                guard.close_notify = None;
                guard.open_since = None;
            }
        });

        Ok(())
    }
}

async fn run_cycle(
    relays: Arc<Mutex<SimulatedRelay>>,
    config: AutomationConfig,
    roles: AutomationRelayRoles,
    state: Arc<Mutex<AutomationState>>,
    scenario: ScenarioKind,
    pre_close_handle: Arc<AtomicU32>,
) -> Result<(), String> {
    set_semaforo_color(&relays, &roles, SemColor::Rojo)?;
    {
        let mut guard = state.lock().unwrap();
        guard.close_notify = None;
        guard.open_since = None;
    }

    let initial_phase = if config.pre_open_yellow_ms > 0 {
        CyclePhase::PreOpen
    } else if scenario.includes_pn() {
        CyclePhase::PnDown
    } else if scenario.includes_barrera() {
        CyclePhase::BarreraUp
    } else {
        CyclePhase::Verde
    };
    update_phase(
        &state,
        initial_phase,
        phase_duration_for_phase(initial_phase, &config),
    );

    if config.pre_open_yellow_ms > 0 {
        update_phase(
            &state,
            CyclePhase::PreOpen,
            Some(config.pre_open_yellow_ms),
        );
        set_semaforo_color(&relays, &roles, SemColor::Amarillo)?;
        sleep(TokioDuration::from_millis(config.pre_open_yellow_ms as u64)).await;
        set_semaforo_color(&relays, &roles, SemColor::Rojo)?;
    }

    if scenario.includes_pn() {
        update_phase(
            &state,
            CyclePhase::PnDown,
            Some(config.pn_move_ms),
        );
        pulse_relay(&relays, roles.pn_down, config.relay_pulse_ms).await?;
        sleep(TokioDuration::from_millis(config.pn_move_ms as u64)).await;
    }

    if scenario.includes_barrera() {
        update_phase(
            &state,
            CyclePhase::BarreraUp,
            Some(config.barrera_move_ms),
        );
        pulse_relay(&relays, roles.barrera_up, config.relay_pulse_ms).await?;
        sleep(TokioDuration::from_millis(config.barrera_move_ms as u64)).await;
    }

    update_phase(
        &state,
        CyclePhase::Verde,
        Some(config.max_open_ms),
    );
    set_semaforo_color(&relays, &roles, SemColor::Verde)?;
    let close_notify = Arc::new(Notify::new());
    {
        let mut guard = state.lock().unwrap();
        guard.close_notify = Some(close_notify.clone());
        guard.open_since = Some(SystemTime::now());
    }

    if config.max_open_ms > 0 {
        let mut max_timer = sleep(TokioDuration::from_millis(config.max_open_ms as u64));
        tokio::select! {
            _ = close_notify.notified() => {}
            _ = &mut max_timer => {}
        }
    } else {
        close_notify.notified().await;
    }

    let pre_close_ms = pre_close_handle.load(Ordering::Relaxed);
    if pre_close_ms > 0 {
        update_phase(
            &state,
            CyclePhase::PreClose,
            Some(pre_close_ms),
        );
        set_semaforo_color(&relays, &roles, SemColor::Amarillo)?;
        sleep(TokioDuration::from_millis(pre_close_ms as u64)).await;
    }

    update_phase(
        &state,
        CyclePhase::Rojo,
        Some(config.rojo_ms),
    );
    set_semaforo_color(&relays, &roles, SemColor::Rojo)?;
    sleep(TokioDuration::from_millis(config.rojo_ms as u64)).await;

    if scenario.includes_barrera() {
        update_phase(
            &state,
            CyclePhase::BarreraDown,
            Some(config.barrera_move_ms),
        );
        pulse_relay(&relays, roles.barrera_down, config.relay_pulse_ms).await?;
        sleep(TokioDuration::from_millis(config.barrera_move_ms as u64)).await;
    }

    if scenario.includes_pn() {
        update_phase(
            &state,
            CyclePhase::PnUp,
            Some(config.pn_move_ms),
        );
        pulse_relay(&relays, roles.pn_up, config.relay_pulse_ms).await?;
        sleep(TokioDuration::from_millis(config.pn_move_ms as u64)).await;
    }

    update_phase(&state, CyclePhase::Completed, None);
    {
        let mut guard = state.lock().unwrap();
        guard.active = false;
        guard.phase = CyclePhase::Idle;
        guard.close_notify = None;
        guard.open_since = None;
    }

    Ok(())
}

fn update_phase(
    state: &Arc<Mutex<AutomationState>>,
    phase: CyclePhase,
    duration_ms: Option<u32>,
) {
    let mut guard = state.lock().unwrap();
    guard.phase = phase;
    guard.phase_started = Some(SystemTime::now());
    guard.phase_duration_ms = duration_ms;
}

async fn pulse_relay(
    relays: &Arc<Mutex<SimulatedRelay>>,
    relay_id: u8,
    pulse_ms: u32,
) -> Result<(), String> {
    {
        let mut controller = relays.lock().unwrap();
        controller
            .set_relay(relay_id, RelayState::On)
            .map_err(|e| e.to_string())?;
    }
    tokio::time::sleep(tokio::time::Duration::from_millis(pulse_ms as u64)).await;
    {
        let mut controller = relays.lock().unwrap();
        controller
            .set_relay(relay_id, RelayState::Off)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

enum SemColor {
    Rojo,
    Verde,
    Amarillo,
}

fn set_semaforo_color(
    relays: &Arc<Mutex<SimulatedRelay>>,
    roles: &AutomationRelayRoles,
    color: SemColor,
) -> Result<(), String> {
    let mut controller = relays.lock().unwrap();
    controller
        .set_relay(roles.semaforo_verde, RelayState::Off)
        .map_err(|e| e.to_string())?;
    controller
        .set_relay(roles.semaforo_rojo, RelayState::Off)
        .map_err(|e| e.to_string())?;
    controller
        .set_relay(roles.semaforo_amarillo, RelayState::Off)
        .map_err(|e| e.to_string())?;

    let target = match color {
        SemColor::Rojo => roles.semaforo_rojo,
        SemColor::Verde => roles.semaforo_verde,
        SemColor::Amarillo => roles.semaforo_amarillo,
    };
    controller
        .set_relay(target, RelayState::On)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Deserialize)]
struct CycleTriggerRequest {
    source: TriggerSource,
    scenario: Option<ScenarioKind>,
}

#[derive(Deserialize)]
struct ScenarioUpdateRequest {
    scenario: ScenarioKind,
}

#[derive(Deserialize)]
struct PreCloseUpdateRequest {
    millis: u32,
}

#[derive(Serialize)]
struct PreCloseConfigResponse {
    millis: u32,
}

#[derive(Serialize)]
struct BluetoothCommandResult {
    status: BluetoothStatusSnapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    pre_close_ms: Option<u32>,
}

#[derive(Clone, Copy)]
struct MotorDropPlan {
    relay_id: u8,
    down_ms: u64,
    hold_ms: u64,
    repeat: u8,
}

fn normalize_motor_drop(
    config: &SystemConfig,
    relay_id: u8,
    down_ms: u64,
    hold_ms: Option<u64>,
    repeat: Option<u8>,
) -> Result<MotorDropPlan, StatusCode> {
    let relay_info = config
        .relays
        .iter()
        .find(|relay| relay.id == relay_id)
        .ok_or(StatusCode::BAD_REQUEST)?;

    if !relay_info.enabled {
        return Err(StatusCode::FORBIDDEN);
    }

    let min_allowed = MOTOR_MIN_MS.max(config.jogging.min_time_ms as u64);
    let max_allowed = MOTOR_MAX_MS.min(config.jogging.max_time_ms as u64);

    let mut effective_down = down_ms;
    if !config.jogging.allow_custom_times {
        effective_down = relay_info.jog_time_ms as u64;
    }

    if effective_down < min_allowed || effective_down > max_allowed {
        return Err(StatusCode::BAD_REQUEST);
    }

    let effective_hold = hold_ms.unwrap_or(0);
    if effective_hold > MOTOR_MAX_MS {
        return Err(StatusCode::BAD_REQUEST);
    }

    let effective_repeat = repeat.unwrap_or(1);
    if effective_repeat == 0 || effective_repeat > MOTOR_MAX_REPEAT {
        return Err(StatusCode::BAD_REQUEST);
    }

    Ok(MotorDropPlan {
        relay_id,
        down_ms: effective_down,
        hold_ms: effective_hold,
        repeat: effective_repeat,
    })
}

fn spawn_motor_drop_task(controller: Arc<Mutex<SimulatedRelay>>, plan: MotorDropPlan) {
    tokio::spawn(async move {
        for cycle in 0..plan.repeat {
            {
                let mut guard = controller.lock().unwrap();
                let _ = guard.set_relay(plan.relay_id, RelayState::On);
            }
            sleep(TokioDuration::from_millis(plan.down_ms)).await;
            {
                let mut guard = controller.lock().unwrap();
                let _ = guard.set_relay(plan.relay_id, RelayState::Off);
            }
            if plan.hold_ms > 0 && cycle + 1 < plan.repeat {
                sleep(TokioDuration::from_millis(plan.hold_ms)).await;
            }
        }
    });
}

/// Página principal con interfaz gráfica de control
async fn index(State(state): State<AppState>) -> Html<String> {
    let config = state.config.lock().unwrap();
    let controller = state.relay_controller.lock().unwrap();
    let ble_status = state.bluetooth.status();
    let automation_status = state.automation.status();
    let scenario_value = automation_status.scenario.as_str();
    let automation_phase_label = phase_label(automation_status.phase);
    let automation_badge = if automation_status.active { "danger" } else { "secondary" };
    let automation_origin = automation_status
        .last_origin
        .clone()
        .unwrap_or_else(|| "Sin disparos".to_string());
    let automation_last_time = automation_status
        .last_trigger_epoch_ms
        .map(|_| "Hace instantes".to_string())
        .unwrap_or_else(|| "--".to_string());
    let automation_error = automation_status
        .last_error
        .clone()
        .unwrap_or_else(|| "--".to_string());
    let scenario_options = format!(
        r#"
        <option value="ambos" {ambos}>PN + Barrera (0/0)</option>
        <option value="solo_pn" {solo_pn}>Solo PN (0/1)</option>
        <option value="solo_barrera" {solo_barrera}>Solo Barrera (1/0)</option>
        <option value="fallo" {fallo}>Fallo / bloqueo (1/1)</option>
        "#,
        ambos = if scenario_value == "ambos" { "selected" } else { "" },
        solo_pn = if scenario_value == "solo_pn" { "selected" } else { "" },
        solo_barrera = if scenario_value == "solo_barrera" {
            "selected"
        } else {
            ""
        },
        fallo = if scenario_value == "fallo" { "selected" } else { "" }
    );
    
    let mut relay_buttons = String::new();
    let mut relay_options = String::new();
    let all_states = controller.get_all_states();
    let min_jog = config.jogging.min_time_ms;
    let max_jog = config.jogging.max_time_ms;
    
    for relay_info in &config.relays {
        let id = relay_info.id;
        let state = all_states.get(&id).copied().unwrap_or(RelayState::Off);
        let is_on = matches!(state, RelayState::On);
        
        let button_class = if is_on { "btn-success" } else { "btn-secondary" };
        let status_text = if is_on { "ON" } else { "OFF" };
        relay_options.push_str(&format!(
            "<option value=\"{id}\">{}</option>",
            relay_info.name.as_str()
        ));
        
        relay_buttons.push_str(&format!(
            r#"
            <div class="col-md-3 mb-3">
                <div class="card" data-relay-id="{id}">
                    <div class="card-body text-center">
                        <h5 class="card-title">{}</h5>
                        <p class="card-text">{}</p>
                        <div class="relay-status">
                            <span class="badge {} fs-6">{}</span>
                        </div>
                        <div class="btn-group w-100 mt-2">
                            <button class="btn btn-success" onclick="setRelay({}, 'on')">ON</button>
                            <button class="btn btn-danger" onclick="setRelay({}, 'off')">OFF</button>
                        </div>
                        <div class="input-group input-group-sm mt-3">
                            <span class="input-group-text">Bajada (ms)</span>
                            <input type="number" class="form-control" id="motor-time-{id}" min="{}" max="{}" step="100" value="{}">
                            <span class="input-group-text">Hold (ms)</span>
                            <input type="number" class="form-control" id="motor-hold-{id}" min="0" max="60000" step="100" value="500">
                            <button class="btn btn-outline-primary" onclick="scheduleMotorDropFromCard({})">
                                <i class="fas fa-arrow-down"></i>
                            </button>
                        </div>
                    </div>
                </div>
            </div>
            "#,
            relay_info.name.as_str(),
            relay_info.description.as_str(),
            button_class,
            status_text,
            id, id,
            min_jog,
            max_jog,
            relay_info.jog_time_ms,
            id
        ));
    }

    let mut bluetooth_devices_markup = String::new();
    for device in ble_status.connected_devices.iter() {
        bluetooth_devices_markup.push_str(&format!(
            r#"<li class="list-group-item d-flex justify-content-between">
                    <span>{}</span>
                    <span class="text-muted">{} dBm</span>
               </li>"#,
            device.name.as_str(),
            device.rssi
        ));
    }
    if bluetooth_devices_markup.is_empty() {
        bluetooth_devices_markup.push_str(
            r#"<li class="list-group-item text-muted">Sin dispositivos conectados</li>"#,
        );
    }

    let last_command_display = ble_status
        .last_command
        .as_ref()
        .map(|cmd| to_string_pretty(cmd).unwrap_or_else(|_| "Comando inválido".to_string()))
        .unwrap_or_else(|| "Sin comandos recientes".to_string());

    let ble_badge_class = if ble_status.enabled { "success" } else { "secondary" };
    let ble_status_text = if ble_status.advertising {
        "Anunciando"
    } else {
        "En reposo"
    };
    let ble_enabled_text = if ble_status.enabled { "Activo" } else { "Inactivo" };
    let app_name = config.app_name.as_str();
    let model_name = config.device_model.name.as_str();
    let tcp_port = config.tcp_server.port;
    let relay_count = config.device_model.relay_count;
    let ble_device_count = ble_status.connected_devices.len();
    let relay_catalog: Vec<_> = config
        .relays
        .iter()
        .map(|relay| serde_json::json!({
            "id": relay.id,
            "name": relay.name.as_str(),
        }))
        .collect();
    let relay_catalog_json =
        serde_json::to_string(&relay_catalog).unwrap_or_else(|_| "[]".to_string());
    let remote_config_json =
        serde_json::to_string(&config.remote).unwrap_or_else(|_| "{}".to_string());

    let html = format!(
        r#"
<!DOCTYPE html>
<html lang="es">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>{app_name}</title>
    <link href="https://cdn.jsdelivr.net/npm/bootstrap@5.1.3/dist/css/bootstrap.min.css" rel="stylesheet">
    <link href="https://cdnjs.cloudflare.com/ajax/libs/font-awesome/6.0.0/css/all.min.css" rel="stylesheet">
    <style>
        body {{ background-color: #f8f9fa; }}
        .main-header {{ 
            background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
            color: white;
            padding: 2rem 0;
            margin-bottom: 2rem;
        }}
        .relay-status {{
            margin: 1rem 0;
        }}
        .card {{ 
            box-shadow: 0 4px 6px rgba(0, 0, 0, 0.1);
            transition: transform 0.2s;
        }}
        .card:hover {{ 
            transform: translateY(-5px);
        }}
        .status-bar {{
            background-color: white;
            border-radius: 10px;
            padding: 1rem;
            margin-bottom: 2rem;
            box-shadow: 0 2px 4px rgba(0, 0, 0, 0.1);
        }}
        .btn-group .btn {{
            margin: 0;
        }}
        .emergency-stop {{
            position: fixed;
            top: 20px;
            right: 20px;
            z-index: 1000;
        }}
    </style>
</head>
<body>
    <div class="emergency-stop">
        <button class="btn btn-danger btn-lg" onclick="emergencyStop()">
            <i class="fas fa-stop"></i> EMERGENCY STOP
        </button>
    </div>

    <div class="main-header">
        <div class="container">
            <div class="row align-items-center">
                <div class="col-md-8">
                    <h1><i class="fas fa-microchip"></i> {app_name}</h1>
                    <p class="lead mb-0">Control de Relés - Modelo {model_name}</p>
                </div>
                <div class="col-md-4 text-end">
                    <button class="btn btn-light" onclick="refreshStatus()">
                        <i class="fas fa-sync-alt"></i> Actualizar
                    </button>
                    <button class="btn btn-outline-light ms-2" onclick="resetPassword()">
                        <i class="fas fa-key"></i> Cambiar clave
                    </button>
                </div>
            </div>
        </div>
    </div>

    <div class="container">
        <div class="status-bar">
            <div class="row">
                <div class="col-md-3">
                    <strong><i class="fas fa-network-wired"></i> Estado de Red:</strong>
                    <span class="badge bg-success">Conectado</span>
                </div>
                <div class="col-md-3">
                    <strong><i class="fas fa-server"></i> Servidor TCP:</strong>
                    <span class="badge bg-success">Puerto {tcp_port}</span>
                </div>
                <div class="col-md-3">
                    <strong><i class="fas fa-plug"></i> Relés Activos:</strong>
                    <span class="badge bg-info" id="active-relays">0</span>
                </div>
                <div class="col-md-3">
                    <strong><i class="fas fa-clock"></i> Última actualización:</strong>
                    <span id="last-update">--:--:--</span>
                </div>
                <div class="col-md-3">
                    <strong><i class="fas fa-bluetooth-b"></i> Bluetooth:</strong>
                    <span class="badge bg-{ble_badge_class}" id="ble-enabled">{ble_enabled_text}</span>
                </div>
            </div>
        </div>

        <div class="row">
            <div class="col-12">
                <h2><i class="fas fa-toggle-on"></i> Control de Relés</h2>
            </div>
        </div>

        <div class="row" id="relay-container">
            {relay_buttons}
        </div>

    <div class="row mt-4">
            <div class="col-md-6">
                <div class="card">
                    <div class="card-header">
                        <h5><i class="fas fa-list"></i> Acciones Rápidas</h5>
                    </div>
                    <div class="card-body">
                        <button class="btn btn-success me-2" onclick="allRelaysOn()">
                            <i class="fas fa-power-off"></i> Encender Todos
                        </button>
                        <button class="btn btn-warning me-2" onclick="allRelaysOff()">
                            <i class="fas fa-power-off"></i> Apagar Todos
                        </button>
                        <button class="btn btn-info" onclick="toggleAllRelays()">
                            <i class="fas fa-exchange-alt"></i> Alternar Todos
                        </button>
                    </div>
                </div>
            </div>
            <div class="col-md-6">
                <div class="card">
                    <div class="card-header">
                        <h5><i class="fas fa-info-circle"></i> Información del Sistema</h5>
                    </div>
                    <div class="card-body">
                        <p><strong>Versión:</strong> v0.1.0</p>
                        <p><strong>IP:</strong> 127.0.0.1:3000</p>
                        <p><strong>Protocolo:</strong> Dingtian Compatible</p>
                        <p><strong>Uptime:</strong> <span id="uptime">--</span></p>
                    </div>
                </div>
            </div>
        </div>

        <div class="row mt-4">
            <div class="col-12">
                <div class="card">
                    <div class="card-header d-flex justify-content-between align-items-center">
                        <h5 class="mb-0"><i class="fas fa-road"></i> Ciclo PN + Barrera</h5>
                        <span class="badge bg-{automation_badge}" id="automation-active-badge">{automation_phase_label}</span>
                    </div>
                    <div class="card-body">
                        <div class="row g-3">
                            <div class="col-md-4">
                                <label class="form-label">Escenario (DPDT)</label>
                                <select id="scenario-select" class="form-select" onchange="updateScenarioFromSelect(this.value)">
                                    {scenario_options}
                                </select>
                                <div class="form-text">DPDT on-on-on: 0/0 Ambos · 0/1 Solo PN · 1/0 Solo Barrera · 1/1 = Falla (bloquea)</div>
                                <div class="mt-3">
                                    <label class="form-label">Pre-cierre amarillo (ms)</label>
                                    <div class="input-group input-group-sm">
                                        <input type="number" class="form-control" id="pre-close-input" min="1000" max="60000" step="500" value="5000">
                                        <button class="btn btn-outline-primary" onclick="savePreCloseConfig()">
                                            <i class="fas fa-save"></i>
                                        </button>
                                    </div>
                                    <small class="text-muted">Actual: <span id="pre-close-display">--</span></small>
                                    <button class="btn btn-outline-danger btn-sm w-100 mt-2" onclick="requestCycleClose()">
                                        <i class="fas fa-door-closed"></i> Solicitar cierre
                                    </button>
                                </div>
                            </div>
                            <div class="col-md-4">
                                <p><strong>Fase actual:</strong> <span id="automation-phase">{automation_phase_label}</span></p>
                                <p><strong>Último origen:</strong> <span id="automation-origin">{automation_origin}</span></p>
                                <p><strong>Último disparo:</strong> <span id="automation-last-time">{automation_last_time}</span></p>
                                <p><strong>Tiempo fase:</strong> <span id="automation-phase-remaining">--</span> / <span id="automation-phase-total">--</span></p>
                            </div>
                            <div class="col-md-4">
                                <p><strong>Estado:</strong> <span id="automation-error" class="text-muted">{automation_error}</span></p>
                                <div class="small">
                                    <p class="mb-1"><strong>Semáforo:</strong></p>
                                    <ul class="list-unstyled mb-2">
                                        <li>Pre-Open (amarillo): <span id="timeline-pre-open">--</span></li>
                                        <li>Ventana verde (max): <span id="timeline-verde">--</span></li>
                                        <li>Pre-Cierre (amarillo): <span id="timeline-pre-close">--</span></li>
                                        <li>Rojo: <span id="timeline-rojo">--</span></li>
                                    </ul>
                                    <p class="mb-1"><strong>PN / Barrera:</strong></p>
                                    <ul class="list-unstyled mb-0">
                                        <li>PN ↓ / ↑: <span id="timeline-pn-down">--</span> / <span id="timeline-pn-up">--</span></li>
                                        <li>Barrera ↑ / ↓: <span id="timeline-barrera-up">--</span> / <span id="timeline-barrera-down">--</span></li>
                                    </ul>
                                </div>
                                <div class="d-flex flex-wrap gap-2 mt-2">
                                    <button class="btn btn-primary" onclick="triggerCycle('web')"><i class="fas fa-play"></i> Iniciar ciclo</button>
                                    <button class="btn btn-outline-success" onclick="triggerCycle('local_button')"><i class="fas fa-hand-pointer"></i> Botón local</button>
                                    <button class="btn btn-outline-warning" onclick="triggerCycle('apacom')"><i class="fas fa-wifi"></i> Señal Apacom</button>
                                    <button class="btn btn-outline-secondary" onclick="refreshAutomationStatus()"><i class="fas fa-sync"></i> Refrescar</button>
                                </div>
                            </div>
                        </div>
                    </div>
                </div>
            </div>
        </div>

        <div class="row mt-4">
            <div class="col-12">
                <div class="card">
                    <div class="card-header d-flex justify-content-between align-items-center">
                        <h5 class="mb-0"><i class="fas fa-satellite-dish"></i> Control remoto GE-RCV1</h5>
                        <div class="form-check form-switch">
                            <input class="form-check-input" type="checkbox" id="remote-enabled-switch">
                            <label class="form-check-label" for="remote-enabled-switch">Remoto activo</label>
                        </div>
                    </div>
                    <div class="card-body">
                        <div class="row g-3 mb-3">
                            <div class="col-md-4">
                                <label class="form-label">Polaridad</label>
                                <select id="remote-polarity" class="form-select">
                                    <option value="low">COM → GND (pull-up)</option>
                                    <option value="high">COM → 3V3 (pull-down)</option>
                                </select>
                                <div class="form-text">Ajusta según cómo cableas el común del joystick.</div>
                            </div>
                            <div class="col-md-4">
                                <label class="form-label">Debounce (ms)</label>
                                <input type="number" class="form-control" id="remote-debounce" min="0" max="500" step="5">
                            </div>
                            <div class="col-md-4">
                                <label class="form-label">Guardia de liberación (ms)</label>
                                <input type="number" class="form-control" id="remote-release" min="0" max="5000" step="10">
                            </div>
                        </div>
                        <div class="table-responsive">
                            <table class="table table-sm align-middle">
                                <thead>
                                    <tr>
                                        <th>Canal</th>
                                        <th>Etiqueta</th>
                                        <th>Relé</th>
                                        <th>Modo</th>
                                        <th>Pulso (ms)</th>
                                        <th>Activo</th>
                                        <th></th>
                                    </tr>
                                </thead>
                                <tbody id="remote-bindings-body"></tbody>
                            </table>
                        </div>
                        <div class="d-flex flex-wrap gap-2 mt-3">
                            <button class="btn btn-outline-secondary" onclick="addRemoteRow()"><i class="fas fa-plus"></i> Agregar canal</button>
                            <button class="btn btn-primary ms-auto" onclick="saveRemoteConfig()"><i class="fas fa-save"></i> Guardar configuración</button>
                        </div>
                        <small class="text-muted" id="remote-status"></small>
                    </div>
                </div>
            </div>
        </div>

        <div class="row mt-4">
            <div class="col-lg-8 mb-3">
                <div class="card h-100">
                    <div class="card-header">
                        <h5><i class="fas fa-arrow-down-long"></i> Control avanzado de motores</h5>
                    </div>
                    <div class="card-body">
                        <div class="row g-3 align-items-end">
                            <div class="col-md-3">
                                <label class="form-label">Relé</label>
                                <select id="motor-relay-select" class="form-select">
                                    {relay_options}
                                </select>
                            </div>
                            <div class="col-md-3">
                                <label class="form-label">Bajada (ms)</label>
                                <input type="number" class="form-control" id="motor-down-input" min="{min_jog}" max="{max_jog}" value="3000">
                            </div>
                            <div class="col-md-3">
                                <label class="form-label">Hold (ms)</label>
                                <input type="number" class="form-control" id="motor-hold-input" min="0" max="60000" value="500">
                            </div>
                            <div class="col-md-3">
                                <label class="form-label">Repeticiones</label>
                                <input type="number" class="form-control" id="motor-repeat-input" min="1" max="{motor_max_repeat}" value="1">
                            </div>
                        </div>
                        <div class="d-flex gap-2 mt-3 flex-wrap">
                            <button class="btn btn-primary" onclick="scheduleMotorDropFromPanel()">
                                <i class="fas fa-arrow-down"></i> Programar bajada
                            </button>
                            <button class="btn btn-outline-secondary" onclick="sendBluetoothMotorDrop()">
                                <i class="fas fa-bluetooth"></i> Enviar vía Bluetooth
                            </button>
                        </div>
                    </div>
                </div>
            </div>
            <div class="col-lg-4 mb-3">
                <div class="card h-100">
                    <div class="card-header d-flex justify-content-between align-items-center">
                        <h5 class="mb-0"><i class="fas fa-bluetooth-b"></i> Estado Bluetooth</h5>
                        <span class="badge bg-{ble_badge_class}">{ble_status_text}</span>
                    </div>
                    <div class="card-body">
                        <p><strong>Dispositivos conectados:</strong> <span id="ble-device-count">{ble_device_count}</span></p>
                        <ul class="list-group" id="bluetooth-device-list">
                            {bluetooth_devices_markup}
                        </ul>
                        <div class="mt-3">
                            <strong>Último comando recibido:</strong>
                            <pre class="bg-light p-2 rounded small" id="bluetooth-last-command">{last_command_display}</pre>
                        </div>
                        <button class="btn btn-outline-primary w-100" onclick="refreshBluetoothStatus()">
                            <i class="fas fa-sync"></i> Actualizar estado
                        </button>
                    </div>
                </div>
            </div>
        </div>
    </div>

    <script src="https://cdn.jsdelivr.net/npm/bootstrap@5.1.3/dist/js/bootstrap.bundle.min.js"></script>
    <script>
        let appPassword = sessionStorage.getItem('appPassword') || '';
        const RELAY_CATALOG = {relay_catalog_json};
        let remoteConfig = {remote_config_json};
        if (!remoteConfig || !Array.isArray(remoteConfig.bindings)) {
            remoteConfig = { enabled: false, active_high: false, debounce_ms: 0, release_guard_ms: 0, bindings: [] };
        }

        function formatDuration(value) {
            if (value === null || value === undefined) {
                return '--';
            }
            if (value >= 1000) {
                const seconds = (value / 1000).toFixed(1);
                return `${seconds}s`;
            }
            return `${value} ms`;
        }

        function ensurePassword() {
            while (!appPassword) {
                const input = prompt('Ingresa la contraseña del controlador');
                if (input === null) {
                    alert('Se requiere contraseña para operar el sistema.');
                } else {
                    const trimmed = input.trim();
                    if (trimmed.length > 0) {
                        appPassword = trimmed;
                        sessionStorage.setItem('appPassword', appPassword);
                    }
                }
            }
        }

        function remoteRelayOptions(selected) {
            return (RELAY_CATALOG || []).map(relay => {
                const isSelected = Number(relay.id) === Number(selected) ? 'selected' : '';
                return `<option value="${relay.id}" ${isSelected}>${relay.name}</option>`;
            }).join('');
        }

        function remoteModeOptions(selected) {
            const modes = [
                { value: 'pulse', label: 'Pulso' },
                { value: 'toggle', label: 'Toggle' }
            ];
            return modes.map(mode => {
                const isSelected = mode.value === selected ? 'selected' : '';
                return `<option value="${mode.value}" ${isSelected}>${mode.label}</option>`;
            }).join('');
        }

        function renderRemoteBindings() {
            const body = document.getElementById('remote-bindings-body');
            if (!body) return;
            body.innerHTML = '';
            const bindings = remoteConfig.bindings || [];
            bindings.forEach((binding, index) => {
                const row = document.createElement('tr');
                row.innerHTML = `
                    <td><input type="number" class="form-control form-control-sm remote-channel" value="${binding.channel}" min="1" max="8"></td>
                    <td><input type="text" class="form-control form-control-sm remote-label" value="${binding.label || ''}" maxlength="16"></td>
                    <td>
                        <select class="form-select form-select-sm remote-relay">
                            ${remoteRelayOptions(binding.relay_id)}
                        </select>
                    </td>
                    <td>
                        <select class="form-select form-select-sm remote-mode">
                            ${remoteModeOptions(binding.mode)}
                        </select>
                    </td>
                    <td><input type="number" class="form-control form-control-sm remote-pulse" value="${binding.pulse_ms}" min="0" max="60000" step="100"></td>
                    <td class="text-center">
                        <input class="form-check-input remote-enabled" type="checkbox" ${binding.enabled ? 'checked' : ''}>
                    </td>
                    <td class="text-end">
                        <button class="btn btn-sm btn-outline-danger" onclick="removeRemoteRow(${index})"><i class="fas fa-trash"></i></button>
                    </td>`;
                body.appendChild(row);
            });

            const enabledSwitch = document.getElementById('remote-enabled-switch');
            if (enabledSwitch) {
                enabledSwitch.checked = !!remoteConfig.enabled;
            }
            const polarity = document.getElementById('remote-polarity');
            if (polarity) {
                polarity.value = remoteConfig.active_high ? 'high' : 'low';
            }
            const debounce = document.getElementById('remote-debounce');
            if (debounce) {
                debounce.value = remoteConfig.debounce_ms ?? 0;
            }
            const release = document.getElementById('remote-release');
            if (release) {
                release.value = remoteConfig.release_guard_ms ?? 0;
            }
        }

        function syncRemoteBindingsFromForm() {
            const body = document.getElementById('remote-bindings-body');
            if (!body) return;
            const rows = Array.from(body.querySelectorAll('tr'));
            const updated = [];
            rows.forEach(row => {
                const channel = parseInt(row.querySelector('.remote-channel').value, 10) || 0;
                const label = row.querySelector('.remote-label').value || '';
                const relayId = parseInt(row.querySelector('.remote-relay').value, 10) || 1;
                const mode = row.querySelector('.remote-mode').value || 'toggle';
                const pulse = parseInt(row.querySelector('.remote-pulse').value, 10) || 0;
                const enabled = row.querySelector('.remote-enabled').checked;
                updated.push({ channel, label, relay_id: relayId, mode, pulse_ms: pulse, enabled });
            });
            remoteConfig.bindings = updated;
        }

        function addRemoteRow() {
            syncRemoteBindingsFromForm();
            if ((remoteConfig.bindings || []).length >= 8) {
                alert('Máximo 8 canales.');
                return;
            }
            const nextChannel = (remoteConfig.bindings?.length || 0) + 1;
            const fallbackRelay = (RELAY_CATALOG && RELAY_CATALOG[0]) ? RELAY_CATALOG[0].id : 1;
            remoteConfig.bindings = remoteConfig.bindings || [];
            remoteConfig.bindings.push({
                channel: nextChannel,
                label: `Canal ${nextChannel}`,
                relay_id: fallbackRelay,
                mode: 'toggle',
                pulse_ms: 500,
                enabled: true,
            });
            renderRemoteBindings();
        }

        function removeRemoteRow(index) {
            syncRemoteBindingsFromForm();
            remoteConfig.bindings.splice(index, 1);
            renderRemoteBindings();
        }

        function showRemoteStatus(message, success) {
            const status = document.getElementById('remote-status');
            if (!status) return;
            status.textContent = message;
            status.classList.toggle('text-success', !!success);
            status.classList.toggle('text-danger', !success);
        }

        async function refreshRemoteConfig() {
            try {
                const response = await apiFetch('/api/remote/config');
                if (!response.ok) {
                    throw new Error(await response.text());
                }
                remoteConfig = await response.json();
                renderRemoteBindings();
            } catch (error) {
                console.error('Error cargando remoto:', error);
            }
        }

        async function saveRemoteConfig() {
            try {
                syncRemoteBindingsFromForm();
                const payload = {
                    enabled: document.getElementById('remote-enabled-switch').checked,
                    active_high: document.getElementById('remote-polarity').value === 'high',
                    debounce_ms: parseInt(document.getElementById('remote-debounce').value, 10) || 0,
                    release_guard_ms: parseInt(document.getElementById('remote-release').value, 10) || 0,
                    bindings: remoteConfig.bindings || [],
                };
                const response = await apiFetch('/api/remote/config', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify(payload)
                });
                if (!response.ok) {
                    const text = await response.text();
                    showRemoteStatus('Error guardando: ' + text, false);
                    return;
                }
                remoteConfig = await response.json();
                renderRemoteBindings();
                showRemoteStatus('Configuración guardada correctamente.', true);
            } catch (error) {
                showRemoteStatus('Error guardando: ' + error.message, false);
            }
        }

        function resetPassword() {
            sessionStorage.removeItem('appPassword');
            appPassword = '';
            ensurePassword();
        }

        async function apiFetch(path, options = {}) {
            ensurePassword();
            const headers = options.headers ? { ...options.headers } : {};
            headers['X-App-Password'] = appPassword;
            const response = await fetch(path, { ...options, headers });
            if (response.status === 401) {
                sessionStorage.removeItem('appPassword');
                appPassword = '';
                alert('Contraseña incorrecta o expirada. Intenta nuevamente.');
                throw new Error('unauthorized');
            }
            return response;
        }

        ensurePassword();

        // Función para controlar relés
        async function setRelay(id, state) {{
            try {{
                const response = await apiFetch('/api/relay/set', {
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/json' }},
                    body: JSON.stringify({{ id: id, state: state === 'on' ? 'On' : 'Off' }})
                }});
                
                if (response.ok) {{
                    console.log(`Relé ${{id}} ${{state}}`);
                    await refreshStatus();
                }} else {{
                    alert('Error controlando relé');
                }}
            }} catch (error) {{
                alert('Error de conexión: ' + error.message);
            }}
        }}

        // Actualizar estado de todos los relés
        async function refreshStatus() {{
            try {{
                const response = await apiFetch('/api/relays');
                const relays = await response.json();
                
                let activeCount = 0;
                relays.forEach(relay => {{
                    if (relay.state === 'On') activeCount++;
                    
                    // Actualizar UI del relé
                    const card = document.querySelector(`[data-relay-id="${{relay.id}}"]`);
                    if (card) {{
                        const badge = card.querySelector('.badge');
                        const isOn = relay.state === 'On';
                        badge.textContent = isOn ? 'ON' : 'OFF';
                        badge.className = isOn ? 'badge bg-success fs-6' : 'badge bg-secondary fs-6';
                    }}
                }});
                
                document.getElementById('active-relays').textContent = activeCount;
                document.getElementById('last-update').textContent = new Date().toLocaleTimeString();
            }} catch (error) {{
                console.error('Error actualizando estado:', error);
            }}
        }}

        async function scheduleMotorDropFromCard(id) {{
            const down = parseInt(document.getElementById(`motor-time-${{id}}`).value, 10) || 1000;
            const hold = parseInt(document.getElementById(`motor-hold-${{id}}`).value, 10) || 0;
            await sendMotorDrop({{ id, down_ms: down, hold_ms: hold, repeat: 1 }});
        }}

        async function scheduleMotorDropFromPanel() {{
            const relayId = parseInt(document.getElementById('motor-relay-select').value, 10);
            const down = parseInt(document.getElementById('motor-down-input').value, 10) || 1000;
            const hold = parseInt(document.getElementById('motor-hold-input').value, 10) || 0;
            const repeat = parseInt(document.getElementById('motor-repeat-input').value, 10) || 1;
            await sendMotorDrop({{ id: relayId, down_ms: down, hold_ms: hold, repeat }});
        }}

        async function sendMotorDrop(payload) {{
            const response = await apiFetch('/api/motor/drop', {
                method: 'POST',
                headers: {{ 'Content-Type': 'application/json' }},
                body: JSON.stringify(payload)
            }});
            if (!response.ok) {{
                const text = await response.text();
                alert('Error programando bajada: ' + text);
            }} else {{
                await refreshStatus();
            }}
        }}

        async function refreshBluetoothStatus() {{
            try {{
                const response = await apiFetch('/api/bluetooth/status');
                const status = await response.json();
                document.getElementById('ble-enabled').textContent = status.enabled ? 'Activo' : 'Inactivo';
                document.getElementById('ble-device-count').textContent = status.connected_devices.length;

                const list = document.getElementById('bluetooth-device-list');
                list.innerHTML = '';
                if (status.connected_devices.length === 0) {{
                    list.innerHTML = '<li class="list-group-item text-muted">Sin dispositivos conectados</li>';
                }} else {{
                    status.connected_devices.forEach(device => {{
                        const li = document.createElement('li');
                        li.className = 'list-group-item d-flex justify-content-between';
                        li.innerHTML = `<span>${{device.name}}</span><span class="text-muted">${{device.rssi}} dBm</span>`;
                        list.appendChild(li);
                    }});
                }}

                document.getElementById('bluetooth-last-command').textContent = status.last_command
                    ? JSON.stringify(status.last_command, null, 2)
                    : 'Sin comandos recientes';
            }} catch (error) {{
                console.error('Error consultando Bluetooth:', error);
            }}
        }}

        async function refreshAutomationStatus() {{
            try {{
                const response = await apiFetch('/api/automation/status');
                const status = await response.json();
                document.getElementById('scenario-select').value = status.scenario;
                document.getElementById('automation-phase').textContent = automationPhaseLabel(status.phase);
                document.getElementById('automation-origin').textContent = status.last_origin || 'Sin disparos';
                document.getElementById('automation-last-time').textContent = status.last_trigger_epoch_ms ? new Date(status.last_trigger_epoch_ms).toLocaleTimeString() : '--';
                document.getElementById('automation-error').textContent = status.last_error || '--';
                document.getElementById('automation-phase-total').textContent = formatDuration(status.phase_total_ms);
                document.getElementById('automation-phase-remaining').textContent = formatDuration(status.phase_remaining_ms);
                document.getElementById('pre-close-display').textContent = formatDuration(status.pre_close_config_ms);
                const preCloseInput = document.getElementById('pre-close-input');
                if (document.activeElement !== preCloseInput) {
                    preCloseInput.value = status.pre_close_config_ms;
                }
                const badge = document.getElementById('automation-active-badge');
                badge.textContent = automationPhaseLabel(status.phase);
                badge.className = status.active ? 'badge bg-danger' : 'badge bg-secondary';

                if (status.timeline) {
                    document.getElementById('timeline-pre-open').textContent = formatDuration(status.timeline.pre_open_yellow_ms);
                    document.getElementById('timeline-verde').textContent = formatDuration(status.timeline.semaforo_verde_ms);
                    document.getElementById('timeline-pre-close').textContent = formatDuration(status.timeline.pre_close_yellow_ms);
                    document.getElementById('timeline-rojo').textContent = formatDuration(status.timeline.semaforo_rojo_ms);
                    document.getElementById('timeline-pn-down').textContent = formatDuration(status.timeline.pn_down_ms);
                    document.getElementById('timeline-pn-up').textContent = formatDuration(status.timeline.pn_up_ms);
                    document.getElementById('timeline-barrera-up').textContent = formatDuration(status.timeline.barrera_up_ms);
                    document.getElementById('timeline-barrera-down').textContent = formatDuration(status.timeline.barrera_down_ms);
                }
            }} catch (error) {{
                console.error('Error consultando automatización:', error);
            }}
        }}

        function automationPhaseLabel(phase) {{
            switch (phase) {{
                case 'idle': return 'En espera';
                case 'pre_open': return 'Pre-Open (amarillo)';
                case 'pn_down': return 'PN Bajando';
                case 'barrera_up': return 'Barrera Abriendo';
                case 'verde': return 'Semáforo Verde';
                case 'amarillo': return 'Semáforo Amarillo';
                case 'rojo': return 'Semáforo Rojo';
                case 'pre_close': return 'Pre-Cierre (amarillo)';
                case 'barrera_down': return 'Barrera Bajando';
                case 'pn_up': return 'PN Subiendo';
                case 'completed': return 'Ciclo Finalizado';
                case 'fault': return 'Fallo / Emergencia';
                default: return 'En progreso';
            }}
        }}

        async function updateScenarioFromSelect(value) {{
            try {{
                await apiFetch('/api/automation/scenario', {
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/json' }},
                    body: JSON.stringify({{ scenario: value }})
                }});
                await refreshAutomationStatus();
            }} catch (error) {{
                alert('Error actualizando escenario: ' + error.message);
            }}
        }}

        async function savePreCloseConfig() {{
            try {{
                const input = document.getElementById('pre-close-input');
                const value = parseInt(input.value, 10);
                if (Number.isNaN(value)) {{
                    alert('Ingresa un número válido.');
                    return;
                }}
                const response = await apiFetch('/api/automation/pre_close', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/json' }},
                    body: JSON.stringify({{ millis: value }})
                }});
                if (!response.ok) {{
                    const text = await response.text();
                    alert('No se pudo guardar: ' + text);
                    return;
                }}
                await refreshAutomationStatus();
            }} catch (error) {{
                alert('Error guardando valor: ' + error.message);
            }}
        }}

        async function requestCycleClose() {{
            try {{
                const response = await apiFetch('/api/automation/request_close', {{
                    method: 'POST'
                }});
                if (!response.ok) {{
                    const text = await response.text();
                    alert('No se pudo solicitar cierre: ' + text);
                    return;
                }}
                await refreshAutomationStatus();
            }} catch (error) {{
                alert('Error solicitando cierre: ' + error.message);
            }}
        }}

        async function triggerCycle(source) {{
            const scenario = document.getElementById('scenario-select').value;
            const response = await apiFetch('/api/automation/cycle', {
                method: 'POST',
                headers: {{ 'Content-Type': 'application/json' }},
                body: JSON.stringify({{ source, scenario }})
            }});
            if (!response.ok) {{
                const text = await response.text();
                alert('No se pudo iniciar el ciclo: ' + text);
            }} else {{
                await refreshAutomationStatus();
            }}
        }}

        async function sendBluetoothMotorDrop() {{
            const relayId = parseInt(document.getElementById('motor-relay-select').value, 10);
            const down = parseInt(document.getElementById('motor-down-input').value, 10) || 1000;
            const hold = parseInt(document.getElementById('motor-hold-input').value, 10) || 0;
            const repeat = parseInt(document.getElementById('motor-repeat-input').value, 10) || 1;
            const payload = {{
                origin: 'web-ui',
                action: 'motor_drop',
                relay_id: relayId,
                down_ms: down,
                hold_ms: hold,
                repeat,
            }};

            const response = await apiFetch('/api/bluetooth/command', {
                method: 'POST',
                headers: {{ 'Content-Type': 'application/json' }},
                body: JSON.stringify(payload)
            }});
            if (!response.ok) {{
                const text = await response.text();
                alert('Error enviando comando Bluetooth: ' + text);
            }} else {{
                await refreshBluetoothStatus();
            }}
        }}

        // Acciones rápidas
        async function allRelaysOn() {{
            for (let i = 1; i <= {relay_count}; i++) {{
                await setRelay(i, 'on');
                await new Promise(resolve => setTimeout(resolve, 100)); // Pequeña pausa
            }}
        }}

        async function allRelaysOff() {{
            for (let i = 1; i <= {relay_count}; i++) {{
                await setRelay(i, 'off');
                await new Promise(resolve => setTimeout(resolve, 100));
            }}
        }}

        async function toggleAllRelays() {{
            const response = await apiFetch('/api/relays');
            const relays = await response.json();
            
            for (const relay of relays) {{
                const newState = relay.state === 'On' ? 'off' : 'on';
                await setRelay(relay.id, newState);
                await new Promise(resolve => setTimeout(resolve, 100));
            }}
        }}

        async function emergencyStop() {{
            if (confirm('¿Está seguro de que desea realizar una parada de emergencia?')) {{
                await allRelaysOff();
                alert('PARADA DE EMERGENCIA EJECUTADA - Todos los relés han sido apagados');
            }}
        }}

        // Actualizar estado cada 5 segundos
    setInterval(refreshStatus, 5000);
    setInterval(refreshBluetoothStatus, 8000);
    setInterval(refreshAutomationStatus, 6000);
    setInterval(refreshRemoteConfig, 15000);
        // Actualización inicial
        refreshStatus();
        refreshBluetoothStatus();
        refreshAutomationStatus();
        renderRemoteBindings();
        refreshRemoteConfig();
        
        // Contador de uptime
        let startTime = Date.now();
        setInterval(() => {{
            const uptime = Math.floor((Date.now() - startTime) / 1000);
            const hours = Math.floor(uptime / 3600);
            const minutes = Math.floor((uptime % 3600) / 60);
            const seconds = uptime % 60;
            document.getElementById('uptime').textContent = 
                `${{hours.toString().padStart(2, '0')}}:${{minutes.toString().padStart(2, '0')}}:${{seconds.toString().padStart(2, '0')}}`;
        }}, 1000);
    </script>
</body>
</html>
        "#,
    app_name = app_name,
    model_name = model_name,
    tcp_port = tcp_port,
    ble_enabled_text = ble_enabled_text,
    relay_options = relay_options,
    scenario_options = scenario_options,
    automation_badge = automation_badge,
    automation_phase_label = automation_phase_label,
    automation_origin = automation_origin,
    automation_last_time = automation_last_time,
    automation_error = automation_error,
        min_jog = min_jog,
        max_jog = max_jog,
        motor_max_repeat = MOTOR_MAX_REPEAT,
        ble_badge_class = ble_badge_class,
        ble_status_text = ble_status_text,
        bluetooth_devices_markup = bluetooth_devices_markup,
        last_command_display = last_command_display,
        relay_buttons = relay_buttons,
        relay_count = relay_count,
        ble_device_count = ble_device_count,
        relay_catalog_json = relay_catalog_json,
        remote_config_json = remote_config_json
    );

    Html(html)
}

fn build_remote_config_from_request(req: RemoteConfigRequest) -> Result<RemoteConfig, StatusCode> {
    let mut bindings: HeaplessVec<RemoteBinding, 8> = HeaplessVec::new();

    for binding in req.bindings {
        if bindings.iter().any(|existing| existing.channel == binding.channel) {
            return Err(StatusCode::BAD_REQUEST);
        }

        let label_text = binding
            .label
            .unwrap_or_else(|| format!("Canal {}", binding.channel));
        let label = HeaplessString::<16>::try_from(label_text.as_str())
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;

        bindings
            .push(RemoteBinding {
                channel: binding.channel,
                label,
                relay_id: binding.relay_id,
                mode: binding.mode,
                pulse_ms: binding.pulse_ms,
                enabled: binding.enabled,
            })
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    }

    Ok(RemoteConfig {
        enabled: req.enabled,
        active_high: req.active_high,
        debounce_ms: req.debounce_ms,
        release_guard_ms: req.release_guard_ms,
        bindings,
    })
}

fn persist_config(snapshot: &SystemConfig) -> io::Result<()> {
    let serialized = serde_json::to_string_pretty(snapshot)
        .map_err(|err| io::Error::new(io::ErrorKind::Other, err))?;
    fs::write(CONFIG_PATH, serialized)
}

/// API: Obtener estado de todos los relés
async fn get_relays(State(state): State<AppState>) -> Json<Vec<RelayStatus>> {
    let controller = state.relay_controller.lock().unwrap();
    let config = state.config.lock().unwrap();
    let all_states = controller.get_all_states();
    
    let mut relays = Vec::new();
    for relay_info in &config.relays {
        let id = relay_info.id;
        let state = all_states.get(&id).copied().unwrap_or(RelayState::Off);
        relays.push(RelayStatus {
            id,
            name: relay_info.name.as_str().to_string(),
            state,
            inverted: relay_info.inverted,
        });
    }
    
    Json(relays)
}

async fn get_automation_status(State(state): State<AppState>) -> Json<AutomationStatus> {
    Json(state.automation.status())
}

async fn get_automation_timing(State(state): State<AppState>) -> Json<AutomationTimings> {
    Json(state.automation.timings())
}

async fn start_automation_cycle(
    State(state): State<AppState>,
    Json(req): Json<CycleTriggerRequest>,
) -> Result<Json<AutomationStatus>, StatusCode> {
    state
        .automation
        .start_cycle(req.source, req.scenario)
        .map_err(|_| StatusCode::CONFLICT)?;
    Ok(Json(state.automation.status()))
}

async fn update_automation_scenario(
    State(state): State<AppState>,
    Json(req): Json<ScenarioUpdateRequest>,
) -> Json<AutomationStatus> {
    state.automation.set_scenario(req.scenario);
    Json(state.automation.status())
}

async fn get_pre_close_config(State(state): State<AppState>) -> Json<PreCloseConfigResponse> {
    let status = state.automation.status();
    Json(PreCloseConfigResponse {
        millis: status.pre_close_config_ms,
    })
}

async fn set_pre_close_config(
    State(state): State<AppState>,
    Json(req): Json<PreCloseUpdateRequest>,
) -> Result<Json<AutomationStatus>, StatusCode> {
    state
        .automation
        .set_pre_close_ms(req.millis)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(Json(state.automation.status()))
}

async fn get_remote_config(State(state): State<AppState>) -> Json<RemoteConfig> {
    let config = state.config.lock().unwrap();
    Json(config.remote.clone())
}

async fn update_remote_config(
    State(state): State<AppState>,
    Json(req): Json<RemoteConfigRequest>,
) -> Result<Json<RemoteConfig>, StatusCode> {
    let new_remote = build_remote_config_from_request(req)?;

    {
        let mut config = state.config.lock().unwrap();
        config.remote = new_remote.clone();
        persist_config(&config).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    Ok(Json(new_remote))
}

async fn request_cycle_close(State(state): State<AppState>) -> Result<Json<AutomationStatus>, StatusCode> {
    state
        .automation
        .request_close()
        .map_err(|err| match err {
            "not_open" => StatusCode::CONFLICT,
            "no_cycle" => StatusCode::BAD_REQUEST,
            _ => StatusCode::BAD_REQUEST,
        })?;
    Ok(Json(state.automation.status()))
}

/// API: Controlar un relé específico
async fn set_relay(
    State(state): State<AppState>,
    Json(request): Json<SetRelayRequest>
) -> Result<Json<RelayStatus>, StatusCode> {
    let mut controller = state.relay_controller.lock().unwrap();
    let config = state.config.lock().unwrap();
    
    // Verificar que el relé existe
    if !config.relays.iter().any(|r| r.id == request.id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    
    // Controlar relé
    match controller.set_relay(request.id, request.state) {
        Ok(()) => {
            let relay_info = config.relays.iter().find(|r| r.id == request.id).unwrap();
            Ok(Json(RelayStatus {
                id: request.id,
                name: relay_info.name.as_str().to_string(),
                state: request.state,
                inverted: relay_info.inverted,
            }))
        }
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

async fn schedule_motor_drop(
    State(state): State<AppState>,
    Json(request): Json<MotorDropRequest>,
) -> Result<Json<MotorDropResponse>, StatusCode> {
    let plan = {
        let config = state.config.lock().unwrap();
        normalize_motor_drop(
            &config,
            request.id,
            request.down_ms,
            request.hold_ms,
            request.repeat,
        )?
    };

    spawn_motor_drop_task(Arc::clone(&state.relay_controller), plan);

    Ok(Json(MotorDropResponse {
        id: plan.relay_id,
        scheduled_ms: plan.down_ms,
        repeat: plan.repeat,
    }))
}

/// API: Obtener estado de sistemas de calentamiento
async fn get_heat_metal_status(State(state): State<AppState>) -> Json<Vec<HeatMetalStatus>> {
    // TODO: Implementar cuando tengamos HeatMetalManager
    Json(vec![])
}

/// API: Enviar comando a sistema de calentamiento
async fn heat_metal_command(
    State(state): State<AppState>,
    Json(command): Json<HeatMetalCommand>
) -> StatusCode {
    // TODO: Implementar control de calentamiento
    println!("🔥 Comando Heat Metal: {:?}", command);
    StatusCode::OK
}

/// API: Actualizar temperatura de un sistema
async fn update_temperature(
    State(state): State<AppState>,
    Json(update): Json<TemperatureUpdate>
) -> StatusCode {
    // TODO: Implementar actualización de temperatura
    println!("🌡️ Actualización temperatura: Relé {} = {}°C", update.relay_id, update.temperature);
    StatusCode::OK
}

async fn get_bluetooth_status(State(state): State<AppState>) -> Json<BluetoothStatusSnapshot> {
    Json(state.bluetooth.status())
}

async fn handle_bluetooth_command(
    State(state): State<AppState>,
    Json(command): Json<BluetoothCommand>,
) -> Result<Json<BluetoothCommandResult>, StatusCode> {
    let mut pre_close_ms = None;
    match &command.action {
        BluetoothAction::MotorDrop {
            relay_id,
            down_ms,
            hold_ms,
            repeat,
        } => {
            let plan = {
                let config = state.config.lock().unwrap();
                normalize_motor_drop(&config, *relay_id, *down_ms, *hold_ms, *repeat)?
            };
            spawn_motor_drop_task(Arc::clone(&state.relay_controller), plan);
        }
        BluetoothAction::RelayToggle {
            relay_id,
            state: desired_state,
        } => {
            {
                let config = state.config.lock().unwrap();
                if !config.relays.iter().any(|relay| relay.id == *relay_id && relay.enabled) {
                    return Err(StatusCode::BAD_REQUEST);
                }
            }
            let mut controller = state.relay_controller.lock().unwrap();
            controller
                .set_relay(*relay_id, *desired_state)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        }
        BluetoothAction::CycleStart { scenario } => {
            state
                .automation
                .start_cycle(TriggerSource::Bluetooth, *scenario)
                .map_err(|_| StatusCode::CONFLICT)?;
        }
        BluetoothAction::SetScenario { scenario } => {
            state.automation.set_scenario(*scenario);
        }
        BluetoothAction::RequestClose => {
            state
                .automation
                .request_close()
                .map_err(|_| StatusCode::CONFLICT)?;
        }
        BluetoothAction::SetPreClose { millis } => {
            state
                .automation
                .set_pre_close_ms(*millis)
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            pre_close_ms = Some(*millis);
        }
        BluetoothAction::GetPreClose => {
            let status = state.automation.status();
            pre_close_ms = Some(status.pre_close_config_ms);
        }
    }

    state.bluetooth.record_command(&command);
    let status_snapshot = state.bluetooth.status();
    Ok(Json(BluetoothCommandResult {
        status: status_snapshot,
        pre_close_ms,
    }))
}

fn unauthorized_response() -> Response {
    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"error":"unauthorized"}"#))
        .unwrap()
}

async fn require_app_password<B>(
    State(guard): State<Arc<AppPasswordGuard>>,
    req: Request<B>,
    next: Next<B>,
) -> Result<Response, StatusCode> {
    if !guard.is_enabled() {
        return Ok(next.run(req).await);
    }

    let supplied = req
        .headers()
        .get(PASSWORD_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");

    if !guard.verify(supplied) {
        return Ok(unauthorized_response());
    }

    Ok(next.run(req).await)
}

/// Función principal del servidor web
pub async fn run() -> Result<()> {
    println!("🌐 Iniciando servidor web...");
    
    // Cargar configuración
    let mut config_manager = ConfigManager::new(CONFIG_PATH);
    if let Err(e) = config_manager.load_from_file() {
        println!("⚠️ Error cargando configuración: {}", e);
        println!("📝 Usando configuración por defecto");
    }
    
    // Inicializar controlador de relés
    let mut relay_controller = SimulatedRelay::new();
    
    // Configurar relés según la configuración
    for relay_info in &config_manager.config().relays {
        let config = RelayConfig {
            id: relay_info.id,
            name: HeaplessString::from_str(relay_info.name.as_str()).unwrap_or_default(),
            inverted: relay_info.inverted,
        };
        if let Err(e) = relay_controller.add_relay(config) {
            println!("❌ Error configurando relé {}: {}", relay_info.id, e);
        }
    }
    
    // Estado compartido
    let relay_controller = Arc::new(Mutex::new(relay_controller));
    let config_snapshot = config_manager.config().clone();
    let automation_cfg = config_snapshot.automation.clone();
    let config_arc = Arc::new(Mutex::new(config_snapshot));
    let automation = Arc::new(AutomationController::new(
        Arc::clone(&relay_controller),
        automation_cfg,
    ));
    let bluetooth = Arc::new(BluetoothService::new());

    let app_state = AppState {
        relay_controller,
        config: config_arc,
        bluetooth,
        automation,
    };

    let password_guard = Arc::new(AppPasswordGuard::new(
        &config_manager.config().web_server,
    ));

    // Iniciar servidor TCP Dingtian si está habilitado
    if config_manager.config().tcp_server.enabled {
        let tcp_controller = Arc::clone(&app_state.relay_controller);
        let tcp_port = config_manager.config().tcp_server.port;
        
        tokio::spawn(async move {
            let mut tcp_server = DingtianTcpServer::new(tcp_controller);
            if let Err(e) = tcp_server.start(tcp_port).await {
                eprintln!("❌ Error iniciando servidor TCP: {}", e);
                return;
            }
            
            if let Err(e) = tcp_server.accept_connections().await {
                eprintln!("❌ Error en servidor TCP: {}", e);
            }
        });
    }
    
    // Configurar rutas web
    let api_routes = Router::new()
        .route("/relays", get(get_relays))
        .route("/relay/set", post(set_relay))
        .route("/motor/drop", post(schedule_motor_drop))
        .route("/automation/status", get(get_automation_status))
        .route("/automation/timing", get(get_automation_timing))
        .route("/automation/cycle", post(start_automation_cycle))
        .route("/automation/scenario", post(update_automation_scenario))
        .route(
            "/automation/pre_close",
            get(get_pre_close_config).post(set_pre_close_config),
        )
        .route("/automation/request_close", post(request_cycle_close))
        .route("/heat_metal/status", get(get_heat_metal_status))
        .route("/heat_metal/command", post(heat_metal_command))
    .route("/remote/config", get(get_remote_config).post(update_remote_config))
        .route("/heat_metal/temperature", post(update_temperature))
        .route("/bluetooth/status", get(get_bluetooth_status))
        .route("/bluetooth/command", post(handle_bluetooth_command))
        .layer(from_fn_with_state(
            Arc::clone(&password_guard),
            require_app_password,
        ));

    let app = Router::new()
        .route("/", get(index))
        .nest("/api", api_routes)
        .with_state(app_state);
    
    // Iniciar servidor web
    let web_port = config_manager.config().web_server.port;
    let addr = format!("127.0.0.1:{}", web_port);
    let listener = TcpListener::bind(&addr).await?;
    
    println!("🚀 Servidor web corriendo en http://{}", addr);
    println!("🔌 Protocolo TCP Dingtian en puerto {}", config_manager.config().tcp_server.port);
    
    axum::serve(listener, app).await.unwrap();
    
    Ok(())
}

