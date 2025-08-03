//! Módulo para control de relés
//! Abstrae el control de relés tanto para firmware (GPIO real) como para simulación

#![allow(dead_code)]

extern crate alloc;
use alloc::boxed::Box;

// ----------- Imports ESENCIALES para no_std -----------
use core::fmt;
use core::iter::Iterator; // Para .enumerate()
use core::option::Option::{self, None, Some};
use core::result::Result::{self, Err, Ok};
use core::write; // Para macro write
use core::default::Default;
use core::clone::Clone;
use core::marker::Copy;
use core::cmp::{PartialEq, Eq};

use heapless::{Deque, FnvIndexMap, String};

// Alias para Duration según el contexto
#[cfg(feature = "firmware")]
type Duration = embassy_time::Duration;
#[cfg(not(feature = "firmware"))]
type Duration = core::time::Duration;

// Instant para firmware (embassy) o simulación en PC
#[cfg(feature = "firmware")]
use embassy_time::Instant;
#[cfg(not(feature = "firmware"))]
pub struct Instant(pub u64);

#[cfg(not(feature = "firmware"))]
impl Instant {
    pub fn now() -> Self {
        #[cfg(not(feature = "firmware"))]
        {
            // En modo simulación - valor dummy para testing
            #[cfg(test)]
            {
                use std::time::{SystemTime, UNIX_EPOCH};
                let ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as u64;
                Instant(ms)
            }
            #[cfg(not(test))]
            {
                // Valor dummy para no-std
                Instant(0)
            }
        }
    }
}

#[cfg(not(feature = "firmware"))]
impl core::ops::Add<Duration> for Instant {
    type Output = Instant;
    fn add(self, dur: Duration) -> Instant {
        Instant(self.0 + dur.as_millis() as u64)
    }
}

#[cfg(not(feature = "firmware"))]
impl core::ops::Sub for Instant {
    type Output = Duration;
    fn sub(self, other: Instant) -> Duration {
        Duration::from_millis(self.0.saturating_sub(other.0))
    }
}

// Implementar traits manualmente para Instant en simulación
#[cfg(not(feature = "firmware"))]
impl Clone for Instant {
    fn clone(&self) -> Self {
        Instant(self.0)
    }
}

#[cfg(not(feature = "firmware"))]
impl Copy for Instant {}

#[cfg(not(feature = "firmware"))]
impl fmt::Debug for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Instant({})", self.0)
    }
}

#[cfg(not(feature = "firmware"))]
impl PartialEq for Instant {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

#[cfg(not(feature = "firmware"))]
impl Eq for Instant {}

#[cfg(not(feature = "firmware"))]
impl PartialOrd for Instant {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(not(feature = "firmware"))]
impl Ord for Instant {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

// ------------ Código del sistema de relés ------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
/// Estado de un relé individual
pub enum RelayState {
    Off,
    On,
}

/// Identificador de relé
pub type RelayId = u8;

/// Configuración de un relé
pub struct RelayConfig {
    pub id: RelayId,
    pub name: String<32>,
    pub inverted: bool,
}

// Implementar Clone manualmente
impl Clone for RelayConfig {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            name: {
                let mut new_name = String::new();
                new_name.push_str(&self.name).unwrap_or(());
                new_name
            },
            inverted: self.inverted,
        }
    }
}

impl fmt::Debug for RelayConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RelayConfig {{ id: {}, name: {:?}, inverted: {} }}", 
               self.id, self.name.as_str(), self.inverted)
    }
}

impl PartialEq for RelayConfig {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.name.as_str() == other.name.as_str() && self.inverted == other.inverted
    }
}

impl Eq for RelayConfig {}

/// Controlador de relés genérico
pub trait RelayController {
    type Error;
    fn set_relay(&mut self, id: RelayId, state: RelayState) -> Result<(), Self::Error>;
    fn get_relay(&self, id: RelayId) -> Result<RelayState, Self::Error>;
    fn get_all_states(&self) -> FnvIndexMap<RelayId, RelayState, 8>;
    fn toggle_relay(&mut self, id: RelayId) -> Result<RelayState, Self::Error> {
        let current = self.get_relay(id)?;
        let new_state = match current {
            RelayState::Off => RelayState::On,
            RelayState::On => RelayState::Off,
        };
        self.set_relay(id, new_state)?;
        Ok(new_state)
    }
}

/// Controlador simulado para testing y PC
pub struct SimulatedRelay {
    states: FnvIndexMap<RelayId, RelayState, 8>,
    configs: FnvIndexMap<RelayId, RelayConfig, 8>,
}

// Implementar Debug manualmente
impl fmt::Debug for SimulatedRelay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SimulatedRelay {{ states: {:?}, configs: {:?} }}", 
               &self.states, &self.configs)
    }
}

impl SimulatedRelay {
    pub fn new() -> Self {
        Self {
            states: FnvIndexMap::new(),
            configs: FnvIndexMap::new(),
        }
    }
    pub fn add_relay(&mut self, config: RelayConfig) -> Result<(), &'static str> {
        if self.configs.len() >= 8 {
            return Err("Maximum relay count reached");
        }
        let config_clone = RelayConfig {
            id: config.id,
            name: config.name.clone(),
            inverted: config.inverted,
        };
        self.configs
            .insert(config.id, config_clone)
            .map_err(|_| "Failed to add config")?;
        self.states
            .insert(config.id, RelayState::Off)
            .map_err(|_| "Failed to add state")?;
        Ok(())
    }
}
impl RelayController for SimulatedRelay {
    type Error = &'static str;
    fn set_relay(&mut self, id: RelayId, state: RelayState) -> Result<(), Self::Error> {
        match self.states.get_mut(&id) {
            Some(relay_state) => {
                *relay_state = state;
                #[cfg(feature = "firmware")]
                esp_println::println!("Relé {} -> {:?}", id, state);
                Ok(())
            }
            None => {
                #[cfg(feature = "firmware")]
                esp_println::println!("❌ Error: Relé {} no encontrado", id);
                Err("Relay not found")
            },
        }
    }
    fn get_relay(&self, id: RelayId) -> Result<RelayState, Self::Error> {
        self.states.get(&id).copied().ok_or("Relay not found")
    }
    fn get_all_states(&self) -> FnvIndexMap<RelayId, RelayState, 8> {
        let mut result = FnvIndexMap::new();
        for (k, v) in self.states.iter() {
            let _ = result.insert(*k, *v);
        }
        result
    }
}

#[cfg(feature = "firmware")]
pub mod firmware {
    //! Implementación para ESP32 con GPIO real
    use super::*;
    use esp_hal::gpio::{Level, Output};
    use heapless::FnvIndexMap;

    pub struct EspRelayController {
        pins: FnvIndexMap<RelayId, Output<'static>, 8>,
        configs: FnvIndexMap<RelayId, RelayConfig, 8>,
        states: FnvIndexMap<RelayId, RelayState, 8>,
    }
    impl EspRelayController {
        pub fn new() -> Self {
            Self {
                pins: FnvIndexMap::new(),
                configs: FnvIndexMap::new(),
                states: FnvIndexMap::new(),
            }
        }
        pub fn add_relay(
            &mut self,
            config: RelayConfig,
            pin: Output<'static>,
        ) -> Result<(), &'static str> {
            if self.configs.len() >= 8 {
                return Err("Maximum relay count reached");
            }
            let id = config.id;
            self.configs
                .insert(id, config)
                .map_err(|_| "Failed to add config")?;
            self.pins.insert(id, pin).map_err(|_| "Failed to add pin")?;
            self.states
                .insert(id, RelayState::Off)
                .map_err(|_| "Failed to add state")?;
            Ok(())
        }
    }
    impl RelayController for EspRelayController {
        type Error = &'static str;
        fn set_relay(&mut self, id: RelayId, state: RelayState) -> Result<(), Self::Error> {
            let config = self.configs.get(&id).ok_or("Relay config not found")?;
            if let Some(relay_state) = self.states.get_mut(&id) {
                *relay_state = state;
            }
            if let Some(pin) = self.pins.get_mut(&id) {
                let level = match (state, config.inverted) {
                    (RelayState::On, false) | (RelayState::Off, true) => Level::High,
                    (RelayState::Off, false) | (RelayState::On, true) => Level::Low,
                };
                match level {
                    Level::High => pin.set_high(),
                    Level::Low => pin.set_low(),
                }
                Ok(())
            } else {
                Err("Relay pin not found")
            }
        }
        fn get_relay(&self, id: RelayId) -> Result<RelayState, Self::Error> {
            self.states.get(&id).copied().ok_or("Relay not found")
        }
        fn get_all_states(&self) -> FnvIndexMap<RelayId, RelayState, 8> {
            self.states.clone()
        }
    }
}

/// Eventos de relé para logging y notificaciones
pub struct RelayEvent {
    pub relay_id: RelayId,
    pub old_state: RelayState,
    pub new_state: RelayState,
    pub timestamp: u64,
}

impl Clone for RelayEvent {
    fn clone(&self) -> Self {
        Self {
            relay_id: self.relay_id,
            old_state: self.old_state,
            new_state: self.new_state,
            timestamp: self.timestamp,
        }
    }
}

impl fmt::Debug for RelayEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RelayEvent {{ relay_id: {}, old_state: {:?}, new_state: {:?}, timestamp: {} }}", 
               self.relay_id, self.old_state, self.new_state, self.timestamp)
    }
}

/// Control de temperatura para relés de calentamiento
pub struct TemperatureControl {
    pub relay_id: RelayId,
    pub target_temp: f32,
    pub max_temp: f32,
    pub current_temp: f32,
    pub hysteresis: f32,
    pub safety_enabled: bool,
}

impl Clone for TemperatureControl {
    fn clone(&self) -> Self {
        Self {
            relay_id: self.relay_id,
            target_temp: self.target_temp,
            max_temp: self.max_temp,
            current_temp: self.current_temp,
            hysteresis: self.hysteresis,
            safety_enabled: self.safety_enabled,
        }
    }
}

impl fmt::Debug for TemperatureControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TemperatureControl {{ relay_id: {}, target_temp: {}, max_temp: {}, current_temp: {}, hysteresis: {}, safety_enabled: {} }}", 
               self.relay_id, self.target_temp, self.max_temp, self.current_temp, self.hysteresis, self.safety_enabled)
    }
}

/// Sistema Heat Metal para control de calentamiento
pub struct HeatMetalSystem {
    pub name: String<32>,
    pub heater_relay: RelayId,
    pub fan_relay: Option<RelayId>,
    pub temp_control: TemperatureControl,
    pub heating_active: bool,
    pub last_temp_reading: Instant,
}

impl Clone for HeatMetalSystem {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            heater_relay: self.heater_relay,
            fan_relay: self.fan_relay,
            temp_control: self.temp_control.clone(),
            heating_active: self.heating_active,
            last_temp_reading: self.last_temp_reading,
        }
    }
}

impl fmt::Debug for HeatMetalSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HeatMetalSystem {{ name: {:?}, heater_relay: {}, heating_active: {} }}", 
               self.name.as_str(), self.heater_relay, self.heating_active)
    }
}

impl HeatMetalSystem {
    pub fn new(
        name: &str,
        heater_relay: RelayId,
        target_temp: f32,
        max_temp: f32,
    ) -> Result<Self, &'static str> {
        let mut s: String<32> = String::new();
        s.push_str(name).map_err(|_| "Name too long")?;
        Ok(Self {
            name: s,
            heater_relay,
            fan_relay: None,
            temp_control: TemperatureControl {
                relay_id: heater_relay,
                target_temp,
                max_temp,
                current_temp: 20.0,
                hysteresis: 2.0,
                safety_enabled: true,
            },
            heating_active: false,
            last_temp_reading: Instant::now(),
        })
    }
    pub fn update_temperature(&mut self, temp: f32) -> bool {
        self.temp_control.current_temp = temp;
        self.last_temp_reading = Instant::now();
        if self.temp_control.safety_enabled && temp > self.temp_control.max_temp {
            self.heating_active = false;
            return false;
        }
        if !self.heating_active
            && temp < (self.temp_control.target_temp - self.temp_control.hysteresis)
        {
            self.heating_active = true;
        } else if self.heating_active
            && temp > (self.temp_control.target_temp + self.temp_control.hysteresis)
        {
            self.heating_active = false;
        }
        self.heating_active
    }
    pub fn emergency_stop(&mut self) {
        self.heating_active = false;
        self.temp_control.safety_enabled = true;
    }
}

/// Manager de relés con eventos y logging
pub struct RelayManager<T: RelayController> {
    controller: T,
    events: Deque<RelayEvent, 32>,
    heat_systems: FnvIndexMap<RelayId, HeatMetalSystem, 4>,
}

impl<T: RelayController> RelayManager<T> {
    pub fn new(controller: T) -> Self {
        Self {
            controller,
            events: Deque::new(),
            heat_systems: FnvIndexMap::new(),
        }
    }
    pub fn set_relay_with_event(
        &mut self,
        id: RelayId,
        state: RelayState,
    ) -> Result<(), T::Error> {
        let old_state = self.controller.get_relay(id).unwrap_or(RelayState::Off);
        self.controller.set_relay(id, state)?;
        let event = RelayEvent {
            relay_id: id,
            old_state,
            new_state: state,
            timestamp: 0,
        };
        if self.events.is_full() {
            self.events.pop_front();
        }
        let _ = self.events.push_back(event);
        Ok(())
    }
    pub fn get_recent_events(&self) -> &Deque<RelayEvent, 32> {
        &self.events
    }
    pub fn controller(&mut self) -> &mut T {
        &mut self.controller
    }
    pub fn add_heat_metal_system(
        &mut self,
        system: HeatMetalSystem,
    ) -> Result<(), &'static str> {
        if self.heat_systems.len() >= 4 {
            return Err("Maximum heat systems reached");
        }
        self.heat_systems
            .insert(system.heater_relay, system)
            .map_err(|_| "Failed to add heat system")?;
        Ok(())
    }
    pub fn update_heat_metal_temp(
        &mut self,
        relay_id: RelayId,
        temp: f32,
    ) -> Result<(), T::Error> {
        if let Some(system) = self.heat_systems.get_mut(&relay_id) {
            let should_heat = system.update_temperature(temp);
            let new_state = if should_heat { RelayState::On } else { RelayState::Off };
            self.controller.set_relay(relay_id, new_state)?;
            if let Some(fan_id) = system.fan_relay {
                let fan_state = if temp > system.temp_control.max_temp - 10.0 {
                    RelayState::On
                } else {
                    RelayState::Off
                };
                self.controller.set_relay(fan_id, fan_state)?;
            }
        }
        Ok(())
    }
    pub fn get_heat_metal_status(
        &self,
        relay_id: RelayId,
    ) -> Option<&HeatMetalSystem> {
        self.heat_systems.get(&relay_id)
    }
    pub fn emergency_stop_all_heating(
        &mut self,
    ) -> Result<(), T::Error> {
        for (relay_id, system) in self.heat_systems.iter_mut() {
            system.emergency_stop();
            self.controller.set_relay(*relay_id, RelayState::Off)?;
            if let Some(fan_id) = system.fan_relay {
                self.controller.set_relay(fan_id, RelayState::On)?;
            }
        }
        Ok(())
    }
}

// Usa async-trait para compatibilidad con objetos dyn
use async_trait::async_trait;
use core::marker::Send;

#[async_trait]
pub trait RelayBackend: Send {
    async fn set_hw(&mut self, id: u8, on: bool) -> Result<(), RelayError>;
}

pub enum RelayError {
    InvalidId,
    HardwareError,
    Debounce,
}

// Implementar Debug manualmente
impl fmt::Debug for RelayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RelayError::InvalidId => write!(f, "InvalidId"),
            RelayError::HardwareError => write!(f, "HardwareError"),
            RelayError::Debounce => write!(f, "Debounce"),
        }
    }
}

impl fmt::Display for RelayError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            RelayError::InvalidId => write!(f, "Invalid relay ID"),
            RelayError::HardwareError => write!(f, "Hardware error"),
            RelayError::Debounce => write!(f, "Debounce active"),
        }
    }
}

pub struct RelayStatus {
    pub on: bool,
    pub last_change: Instant,
    pub jog_until: Option<Instant>,
}

impl Clone for RelayStatus {
    fn clone(&self) -> Self {
        Self {
            on: self.on,
            last_change: self.last_change,
            jog_until: self.jog_until,
        }
    }
}

impl Copy for RelayStatus {}

impl fmt::Debug for RelayStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RelayStatus {{ on: {}, last_change: {:?}, jog_until: {:?} }}", 
               self.on, self.last_change, self.jog_until)
    }
}

impl Default for RelayStatus {
    fn default() -> Self {
        Self {
            on: false,
            last_change: Instant::now(),
            jog_until: None,
        }
    }
}

pub struct RelayBank {
    state: [RelayStatus; 8],
    allow_even: bool,
    allow_odd: bool,
    /// Tiempo por defecto para jogging en milisegundos
    default_jog_time_ms: u64,
}

impl RelayBank {
    pub fn new() -> Self {
        Self {
            state: [RelayStatus::default(); 8],
            allow_even: true,
            allow_odd: true,
            default_jog_time_ms: 1000, // Tiempo por defecto: 1 segundo
        }
    }
    
    /// Crea un nuevo RelayBank con tiempo de jog personalizado
    pub fn with_default_jog_time(jog_time_ms: u64) -> Self {
        Self {
            state: [RelayStatus::default(); 8],
            allow_even: true,
            allow_odd: true,
            default_jog_time_ms: jog_time_ms,
        }
    }
    
    /// Cambia el tiempo por defecto para jogging
    pub fn set_default_jog_time(&mut self, jog_time_ms: u64) {
        self.default_jog_time_ms = jog_time_ms;
    }
    
    /// Obtiene el tiempo por defecto para jogging
    pub fn get_default_jog_time(&self) -> u64 {
        self.default_jog_time_ms
    }
    
    pub async fn on(
        &mut self,
        id: u8,
        backend: &mut dyn RelayBackend,
    ) -> Result<(), RelayError> {
        self.validate_and_debounce(id)?;
        self.validate_even_odd(id)?;
        backend.set_hw(id, true).await?;
        let st = &mut self.state[id as usize - 1];
        st.on = true;
        st.last_change = Instant::now();
        st.jog_until = None;
        Ok(())
    }
    pub async fn off(
        &mut self,
        id: u8,
        backend: &mut dyn RelayBackend,
    ) -> Result<(), RelayError> {
        self.validate_and_debounce(id)?;
        backend.set_hw(id, false).await?;
        let st = &mut self.state[id as usize - 1];
        st.on = false;
        st.last_change = Instant::now();
        st.jog_until = None;
        Ok(())
    }
    pub async fn pulse(
        &mut self,
        id: u8,
        duration_ms: u64,
        backend: &mut dyn RelayBackend,
    ) -> Result<(), RelayError> {
        self.on(id, backend).await?;
        let st = &mut self.state[id as usize - 1];
        #[cfg(feature = "firmware")]
        {
            st.jog_until = Some(Instant::now() + embassy_time::Duration::from_millis(duration_ms));
        }
        #[cfg(not(feature = "firmware"))]
        {
            st.jog_until = Some(Instant::now() + Duration::from_millis(duration_ms));
        }
        Ok(())
    }
    
    /// Activa un relé por un tiempo por defecto (jogging)
    /// Usa el tiempo configurado en default_jog_time_ms
    pub async fn jog(
        &mut self,
        id: u8,
        backend: &mut dyn RelayBackend,
    ) -> Result<(), RelayError> {
        let jog_time = self.default_jog_time_ms;
        self.pulse(id, jog_time, backend).await
    }
    
    /// Verifica y apaga relés que han cumplido su tiempo de pulso/jog
    pub async fn check_pulse_timeouts(
        &mut self,
        backend: &mut dyn RelayBackend,
    ) {
        let now = Instant::now();
        let mut expired_ids = heapless::Vec::<u8, 8>::new();
        
        // Primero recolectamos los IDs que han expirado
        for (idx, state) in self.state.iter().enumerate() {
            if let Some(deadline) = state.jog_until {
                if now >= deadline {
                    let id = (idx + 1) as u8;
                    let _ = expired_ids.push(id);
                }
            }
        }
        
        // Luego apagamos los relés expirados
        for id in expired_ids.iter() {
            let _ = self.off(*id, backend).await;
        }
    }
    pub fn get_state(&self, id: u8) -> Option<RelayStatus> {
        if id >= 1 && id <= 8 {
            Some(self.state[id as usize - 1])
        } else {
            None
        }
    }
    fn validate_and_debounce(&self, id: u8) -> Result<(), RelayError> {
        if id < 1 || id > 8 {
            return Err(RelayError::InvalidId);
        }
        let st = &self.state[id as usize - 1];
        #[cfg(feature = "firmware")]
        let debounce_time = embassy_time::Duration::from_millis(20);
        #[cfg(not(feature = "firmware"))]
        let debounce_time = Duration::from_millis(20);
        if (Instant::now() - st.last_change) < debounce_time {
            return Err(RelayError::Debounce);
        }
        Ok(())
    }
    fn validate_even_odd(&self, id: u8) -> Result<(), RelayError> {
        let is_even = id % 2 == 0;
        if (is_even && !self.allow_even) || (!is_even && !self.allow_odd) {
            return Err(RelayError::HardwareError);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;

    struct DummyBackend;

    #[async_trait]
    impl RelayBackend for DummyBackend {
        async fn set_hw(
            &mut self,
            _id: u8,
            _on: bool,
        ) -> Result<(), RelayError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn relay_bank_basic_on_off() {
        let mut bank = RelayBank::new();
        let mut backend = DummyBackend;

        // Enciende y apaga un relé válido
        assert!(bank.on(1, &mut backend).await.is_ok());
        assert_eq!(bank.get_state(1).unwrap().on, true);
        assert!(bank.off(1, &mut backend).await.is_ok());
        assert_eq!(bank.get_state(1).unwrap().on, false);
    }

    #[tokio::test]
    async fn relay_bank_invalid_id() {
        let mut bank = RelayBank::new();
        let mut backend = DummyBackend;
        // Ids fuera de rango
        assert!(matches!(
            bank.on(0, &mut backend).await,
            Err(RelayError::InvalidId)
        ));
        assert!(matches!(
            bank.on(9, &mut backend).await,
            Err(RelayError::InvalidId)
        ));
    }

    #[tokio::test]
    async fn relay_bank_jog_functionality() {
        let mut bank = RelayBank::new();
        let mut backend = DummyBackend;
        
        // Verificar tiempo por defecto
        assert_eq!(bank.get_default_jog_time(), 1000);
        
        // Cambiar tiempo por defecto
        bank.set_default_jog_time(500);
        assert_eq!(bank.get_default_jog_time(), 500);
        
        // Test jog con tiempo por defecto
        assert!(bank.jog(1, &mut backend).await.is_ok());
        let state = bank.get_state(1).unwrap();
        assert_eq!(state.on, true);
        assert!(state.jog_until.is_some());
        
        // Test pulse con tiempo personalizado
        assert!(bank.pulse(2, 2000, &mut backend).await.is_ok());
        let state2 = bank.get_state(2).unwrap();
        assert_eq!(state2.on, true);
        assert!(state2.jog_until.is_some());
    }

    #[tokio::test]
    async fn relay_bank_with_custom_jog_time() {
        let mut bank = RelayBank::with_default_jog_time(3000);
        let mut backend = DummyBackend;
        
        // Verificar tiempo personalizado al crear
        assert_eq!(bank.get_default_jog_time(), 3000);
        
        // Test jog con tiempo personalizado
        assert!(bank.jog(1, &mut backend).await.is_ok());
        let state = bank.get_state(1).unwrap();
        assert_eq!(state.on, true);
        assert!(state.jog_until.is_some());
    }
}
