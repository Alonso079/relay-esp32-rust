#![cfg(feature = "firmware")]

extern crate alloc;

#[cfg(feature = "firmware-net")]
use alloc::string::String;

use embedded_io::{Read, Write};
use esp_hal::{
    peripherals::BT,
    rng::Rng,
};
#[cfg(feature = "firmware-net")]
use esp_hal::peripherals::WIFI;
use esp_println::println;
use esp_wifi::{
    ble::controller::{BleConnector, BleConnectorError},
    EspWifiController,
    EspWifiTimerSource,
    InitializationError,
};
#[cfg(feature = "firmware-net")]
use esp_wifi::wifi::{
    AccessPointConfiguration,
    AuthMethod,
    Configuration,
    WifiController,
    WifiDevice,
    WifiError,
};
use static_cell::StaticCell;


// Solo exponemos el stack de red embassy-net y el portal HTTP si el firmware se compila con soporte de red.
#[cfg(feature = "firmware-net")]
use crate::{net_stack, portal};

static WIFI_DRIVER: StaticCell<EspWifiController<'static>> = StaticCell::new();
#[cfg(feature = "firmware-net")]
static WIFI_CTRL: StaticCell<WifiController<'static>> = StaticCell::new();
static BLE_CONN: StaticCell<BleConnector<'static>> = StaticCell::new();
// Exponer el dispositivo WiFi para usarlo como Driver de embassy-net
#[cfg(feature = "firmware-net")]
static WIFI_DEVICE: StaticCell<WifiDevice<'static>> = StaticCell::new();

#[cfg(feature = "firmware-net")]
const DEFAULT_AP_SSID: &str = "dtrelaySN";
#[cfg(feature = "firmware-net")]
const DEFAULT_AP_PASSWORD: &str = "dtpassword";
const DEFAULT_BLE_NAME: &str = "DTRelay";
#[cfg(feature = "firmware-net")]
const DEFAULT_AP_CHANNEL: u8 = 6;
#[cfg(feature = "firmware-net")]
const DEFAULT_AP_MAX_CLIENTS: u8 = 4;
#[cfg(feature = "firmware-net")]
const MIN_AP_PASSWORD_LEN: usize = 8;

#[derive(Debug)]
pub enum RadioError {
    WifiInit(InitializationError),
    #[cfg(feature = "firmware-net")]
    Wifi(WifiError),
    Ble(BleError),
}

#[derive(Debug)]
pub enum BleError {
    Io(BleConnectorError),
    PayloadTooLarge,
}

pub async fn init<T>(
    wifi_timer: T,
    rng: Rng,
    #[cfg(feature = "firmware-net")]
    wifi: WIFI<'static>,
    bt: BT<'static>,
) -> Result<(), RadioError>
where
    T: EspWifiTimerSource + 'static,
{
    let driver = WIFI_DRIVER
        .init(esp_wifi::init(wifi_timer, rng).map_err(RadioError::WifiInit)?);

    #[cfg(feature = "firmware-net")]
    {
        // `wifi::new` devuelve un `WifiController` y un `Interfaces`.
        // Usamos la interfaz AP como `WifiDevice` para embassy-net.
        let (wifi_controller, interfaces) =
            esp_wifi::wifi::new(driver, wifi).map_err(RadioError::Wifi)?;
        let controller = WIFI_CTRL.init(wifi_controller);
        configure_wifi(controller)?;

        let device_ref = WIFI_DEVICE.init(interfaces.ap);

        // Solo inicializamos el stack embassy-net cuando la feature está activa.
        let (stack, runner) = net_stack::init_with_wifi_device(device_ref);

        // Arrancamos la tarea que ejecuta el Runner y la que monitoriza la IP.
        let spawner = embassy_executor::Spawner::for_current_executor().await;
        spawner
            .spawn(net_stack::net_runner_task(runner))
            .expect("No se pudo spawn net_runner_task");
        spawner
            .spawn(net_stack::net_ip_monitor_task(stack))
            .expect("No se pudo spawn net_ip_monitor_task");
        spawner
            .spawn(net_stack::dhcp_server_task(stack))
            .expect("No se pudo spawn dhcp_server_task");
        spawner
            .spawn(portal::http_server_task(stack))
            .expect("No se pudo spawn portal HTTP");
    }

    if ble_enabled() {
        let connector = BLE_CONN.init(BleConnector::new(driver, bt));
        match start_ble_advertising(connector) {
            Ok(()) => {
                let mode = if cfg!(feature = "firmware-net") {
                    "WiFi + BLE"
                } else {
                    "solo BLE"
                };
                println!("✅ Radio inicializado ({mode})");
            }
            Err(err) => {
                println!("⚠️ BLE deshabilitado por error: {:?}", err);
                return Err(RadioError::Ble(err));
            }
        }
    } else {
        let _ = bt; // evitar warning cuando BLE está deshabilitado
        println!(
            "📡 BLE omitido (define RELAY_ENABLE_BLE=0 para desactivarlo explícitamente)"
        );
    }

    Ok(())
}

#[cfg(feature = "firmware-net")]
fn configure_wifi(controller: &mut WifiController<'static>) -> Result<(), RadioError> {
    let ap_conf = build_ap_configuration();
    let ap_name = ap_conf.ssid.clone();

    controller
        .set_configuration(&Configuration::AccessPoint(ap_conf))
        .map_err(RadioError::Wifi)?;
    controller.start().map_err(RadioError::Wifi)?;

    println!(
        "📶 WiFi configurado solo como AP='{}' (ch {}, max {} clientes)",
        ap_name,
        ap_channel(),
        ap_max_connections()
    );

    Ok(())
}

fn start_ble_advertising(connector: &mut BleConnector<'static>) -> Result<(), BleError> {
    send_hci_command(connector, 0x0C03, &[])?; // Reset

    let adv_params = [
        0x00, 0x08, // intervalo min (0x0800)
        0x00, 0x08, // intervalo max (0x0800)
        0x00,       // ADV_IND
        0x00,       // own addr type
        0x00,       // peer addr type
        0, 0, 0, 0, 0, 0, // peer addr (unused)
        0x07, // channel map
        0x00, // filter policy
    ];
    send_hci_command(connector, 0x2006, &adv_params)?;

    let adv_data = build_adv_payload();
    send_hci_command(connector, 0x2008, &adv_data)?;

    send_hci_command(connector, 0x200A, &[0x01])?; // enable advertising
    println!("📡 BLE anunciando como '{}'", ble_name());
    Ok(())
}

fn send_hci_command(
    connector: &mut BleConnector<'static>,
    opcode: u16,
    params: &[u8],
) -> Result<(), BleError> {
    if params.len() > 255 {
        return Err(BleError::PayloadTooLarge);
    }

    let mut buffer = [0u8; 260];
    let total_len = 4 + params.len();
    buffer[0] = 0x01; // Command packet
    buffer[1] = (opcode & 0xFF) as u8;
    buffer[2] = (opcode >> 8) as u8;
    buffer[3] = params.len() as u8;
    buffer[4..total_len].copy_from_slice(params);

    connector
        .write(&buffer[..total_len])
        .map_err(BleError::Io)?;
    drain_events(connector);
    Ok(())
}

fn drain_events(connector: &mut BleConnector<'static>) {
    let mut buf = [0u8; 64];
    loop {
        match connector.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue,
            Err(_) => break,
        }
    }
}

fn build_adv_payload() -> [u8; 32] {
    let mut payload = [0u8; 31];
    let mut idx = 0usize;

    payload[idx] = 2;
    payload[idx + 1] = 0x01;
    payload[idx + 2] = 0x06;
    idx += 3;

    let name_bytes = ble_name().as_bytes();
    let available = payload.len().saturating_sub(idx);
    let copy_len = name_bytes.len().min(available.saturating_sub(2));

    if copy_len > 0 {
        payload[idx] = (copy_len + 1) as u8;
        payload[idx + 1] = 0x09;
        payload[idx + 2..idx + 2 + copy_len].copy_from_slice(&name_bytes[..copy_len]);
        idx += 2 + copy_len;
    }

    let mut params = [0u8; 32];
    params[0] = idx as u8;
    params[1..1 + idx].copy_from_slice(&payload[..idx]);
    params
}

#[cfg(feature = "firmware-net")]
fn ap_ssid() -> &'static str {
    option_env!("RELAY_AP_SSID").unwrap_or(DEFAULT_AP_SSID)
}

#[cfg(feature = "firmware-net")]
fn ap_password() -> &'static str {
    option_env!("RELAY_AP_PASSWORD").unwrap_or(DEFAULT_AP_PASSWORD)
}

#[cfg(feature = "firmware-net")]
fn ap_channel() -> u8 {
    option_env!("RELAY_AP_CHANNEL")
        .and_then(|val| val.parse().ok())
        .filter(|ch| (1..=13).contains(ch))
        .unwrap_or(DEFAULT_AP_CHANNEL)
}

#[cfg(feature = "firmware-net")]
fn ap_max_connections() -> u8 {
    option_env!("RELAY_AP_MAX_CLIENTS")
    .and_then(|val| val.parse::<u8>().ok())
    .map(|count| count.clamp(1, 10))
        .unwrap_or(DEFAULT_AP_MAX_CLIENTS)
}

#[cfg(feature = "firmware-net")]
fn build_ap_configuration() -> AccessPointConfiguration {
    let mut ap_conf = AccessPointConfiguration::default();
    ap_conf.ssid = String::from(ap_ssid());
    ap_conf.channel = ap_channel();
    ap_conf.max_connections = ap_max_connections() as u16;

    let raw_password = ap_password();
    if raw_password.len() < MIN_AP_PASSWORD_LEN {
        if !raw_password.is_empty() {
            println!(
                "⚠️ Clave AP '{}' demasiado corta (<{}). Se configurará abierto.",
                raw_password,
                MIN_AP_PASSWORD_LEN
            );
        }
        ap_conf.auth_method = AuthMethod::None;
        ap_conf.password = String::new();
    } else {
        ap_conf.auth_method = AuthMethod::WPA2Personal;
        ap_conf.password = String::from(raw_password);
    }

    ap_conf
}

fn ble_name() -> &'static str {
    option_env!("RELAY_BLE_NAME").unwrap_or(DEFAULT_BLE_NAME)
}

fn ble_enabled() -> bool {
    match option_env!("RELAY_ENABLE_BLE") {
        Some(val) => !matches!(val, "0" | "false" | "False" | "FALSE" | "off" | "OFF"),
        None => true,
    }
}
