#![cfg(feature = "firmware-net")]

//! Integración de embassy-net usando el WifiDevice de esp-wifi como Driver.
#![cfg(feature = "firmware-net")]

//! Integración de embassy-net usando el WifiDevice de esp-wifi como Driver.

use embassy_net::{
    self as net,
    udp::{PacketMetadata, UdpSocket},
    Config,
    IpAddress,
    IpEndpoint,
    Ipv4Address,
    Ipv4Cidr,
    StaticConfigV4,
    Stack,
    StackResources,
};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex,
    mutex::Mutex,
};
use heapless::Vec;
use static_cell::StaticCell;

use esp_wifi::wifi::WifiDevice;

const PORTAL_PREFIX: [u8; 3] = [192, 168, 7];
const PORTAL_IP: Ipv4Address = Ipv4Address::new(PORTAL_PREFIX[0], PORTAL_PREFIX[1], PORTAL_PREFIX[2], 1);
const PORTAL_NETMASK: Ipv4Address = Ipv4Address::new(255, 255, 255, 0);
const DHCP_POOL_START: u8 = 100;
const DHCP_POOL_END: u8 = 150;
const DHCP_MAX_LEASES: usize = 16;
const DHCP_LEASE_TIME_SECS: u32 = 3600;
const DHCP_RENEWAL_SECS: u32 = 1800;
const DHCP_REBIND_SECS: u32 = 3150;
const DHCP_HEADER_LEN: usize = 236;
const DHCP_COOKIE_LEN: usize = 4;
const DHCP_MAGIC_COOKIE: [u8; DHCP_COOKIE_LEN] = [99, 130, 83, 99];
const DHCP_BUFFER_SIZE: usize = 600;
const DHCP_META_CAPACITY: usize = 4;
const STACK_SOCKET_COUNT: usize = 4; // DHCP server + 3 sockets de aplicación.

// Recursos estáticos para el stack de red.
static NET_RESOURCES: StaticCell<StackResources<STACK_SOCKET_COUNT>> = StaticCell::new();
static NET_STACK: StaticCell<Stack<'static>> = StaticCell::new();
// Guardaremos el Runner tal y como lo devuelve `net::new`: el Driver es
// `&'static mut WifiDevice<'static>` (por eso el runner usa ese tipo).
pub static NET_RUNNER: StaticCell<net::Runner<'static, &'static mut WifiDevice<'static>>> = StaticCell::new();

static DHCP_SOCKET: StaticCell<UdpSocket<'static>> = StaticCell::new();
static DHCP_RX_META: StaticCell<[PacketMetadata; DHCP_META_CAPACITY]> = StaticCell::new();
static DHCP_TX_META: StaticCell<[PacketMetadata; DHCP_META_CAPACITY]> = StaticCell::new();
static DHCP_RX_BUF: StaticCell<[u8; DHCP_BUFFER_SIZE]> = StaticCell::new();
static DHCP_TX_BUF: StaticCell<[u8; DHCP_BUFFER_SIZE]> = StaticCell::new();

static DHCP_STATE: Mutex<CriticalSectionRawMutex, DhcpState> = Mutex::new(DhcpState::new());

/// Inicializa embassy-net con configuración IPv4 estática sobre el `WifiDevice`.
///
/// Configura la SoftAP como portal 192.168.7.1/24 sin gateway ni DNS.
pub fn init_with_wifi_device(
    device: &'static mut WifiDevice<'static>,
) -> (Stack<'static>, &'static mut net::Runner<'static, &'static mut WifiDevice<'static>>) {
    // Configuración IPv4 estática para el portal de configuración.
    let static_cfg = StaticConfigV4 {
        address: Ipv4Cidr::new(PORTAL_IP, 24),
        gateway: None,
        dns_servers: Default::default(),
    };

    let config = Config::ipv4_static(static_cfg);

    // Recursos del stack
    let resources = NET_RESOURCES.init(StackResources::new());

    // Semilla aleatoria simple; en un firmware real puedes usar RNG HW
    let seed = 0x1234_5678_9ABC_DEF0u64;

    let (stack, runner) = net::new(device, config, resources, seed);

    // Guardamos el handle del stack para uso global.
    let stack_ref = NET_STACK.init(stack);

    // Guardamos el Runner y devolvemos una referencia a él para poder spawnearlo.
    let runner_ref = NET_RUNNER.init(runner);

    (*stack_ref, runner_ref)
}

/// Tarea que ejecuta el Runner del stack. Debe ser ``spawn`` por el executor.
#[embassy_executor::task]
pub async fn net_runner_task(
    runner: &'static mut net::Runner<'static, &'static mut WifiDevice<'static>>,
) -> ! {
    runner.run().await
}

/// Tarea que espera a que el stack obtenga configuración (DHCP) y la muestra.
#[embassy_executor::task]
pub async fn net_ip_monitor_task(stack: embassy_net::Stack<'static>) {
    use embassy_net::Ipv4Address;

    esp_println::println!("🌐 [NET] Configuración IP estática activada, esperando link up...");

    // Esperamos a que el enlace WiFi esté arriba.
    stack.wait_link_up().await;

    if let Some(cfg) = stack.config_v4() {
        let addr: Ipv4Address = cfg.address.address();
        let o = addr.octets();
        esp_println::println!(
            "🌐 [NET] IP estática configurada: {}.{}.{}.{} (gw={:?})",
            o[0], o[1], o[2], o[3], cfg.gateway
        );
    } else {
        esp_println::println!(
            "⚠️ [NET] No hay config_v4 estática aplicada. link_up={}, config_up={}",
            stack.is_link_up(),
            stack.is_config_up(),
        );
    }
}

const DHCP_OP_BOOTREQUEST: u8 = 1;
const DHCP_MSG_DISCOVER: u8 = 1;
const DHCP_MSG_OFFER: u8 = 2;
const DHCP_MSG_REQUEST: u8 = 3;
const DHCP_MSG_ACK: u8 = 5;

const DHCP_OPTION_PAD: u8 = 0;
const DHCP_OPTION_END: u8 = 255;
const DHCP_OPTION_SUBNET_MASK: u8 = 1;
const DHCP_OPTION_ROUTER: u8 = 3;
const DHCP_OPTION_DNS: u8 = 6;
const DHCP_OPTION_REQUESTED_IP: u8 = 50;
const DHCP_OPTION_LEASE_TIME: u8 = 51;
const DHCP_OPTION_MESSAGE_TYPE: u8 = 53;
const DHCP_OPTION_SERVER_IDENTIFIER: u8 = 54;
const DHCP_OPTION_RENEWAL: u8 = 58;
const DHCP_OPTION_REBIND: u8 = 59;

struct DhcpPacket<'a> {
    op: u8,
    htype: u8,
    hlen: u8,
    xid: u32,
    secs: u16,
    flags: u16,
    ciaddr: [u8; 4],
    chaddr: [u8; 16],
    options: &'a [u8],
}

impl<'a> DhcpPacket<'a> {
    fn client_mac(&self) -> Option<[u8; 6]> {
        if self.hlen < 6 {
            return None;
        }
        let mut mac = [0u8; 6];
        mac.copy_from_slice(&self.chaddr[..6]);
        Some(mac)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Lease {
    mac: [u8; 6],
    ip_octet: u8,
}

struct DhcpState {
    leases: Vec<Lease, DHCP_MAX_LEASES>,
    next_candidate: u8,
}

impl DhcpState {
    const fn new() -> Self {
        Self {
            leases: Vec::new(),
            next_candidate: DHCP_POOL_START,
        }
    }

    fn lease_for(&mut self, mac: [u8; 6], preferred: Option<u8>) -> u8 {
        if let Some(lease) = self.leases.iter().find(|l| l.mac == mac) {
            return lease.ip_octet;
        }

        if let Some(pref) = preferred.filter(|ip| self.is_ip_available(*ip)) {
            return self.insert(mac, pref);
        }

        let assigned = self.next_available();
        self.insert(mac, assigned)
    }

    fn next_available(&mut self) -> u8 {
        let mut candidate = self.next_candidate;
        for _ in DHCP_POOL_START..=DHCP_POOL_END {
            if self.is_ip_available(candidate) {
                self.next_candidate = bump_ip(candidate);
                return candidate;
            }
            candidate = bump_ip(candidate);
        }
        // Si el pool se agotó, reaprovechamos el candidato actual.
        self.next_candidate = bump_ip(candidate);
        candidate
    }

    fn is_ip_available(&self, octet: u8) -> bool {
        self.leases.iter().all(|l| l.ip_octet != octet)
    }

    fn insert(&mut self, mac: [u8; 6], ip_octet: u8) -> u8 {
        if self.leases.len() == self.leases.capacity() {
            let _ = self.leases.remove(0);
        }
        let _ = self.leases.push(Lease { mac, ip_octet });
        ip_octet
    }
}

const fn bump_ip(value: u8) -> u8 {
    if value >= DHCP_POOL_END {
        DHCP_POOL_START
    } else {
        value + 1
    }
}

async fn handle_dhcp_message(request: &[u8], response: &mut [u8]) -> Option<usize> {
    let packet = parse_dhcp_packet(request)?;
    if packet.op != DHCP_OP_BOOTREQUEST {
        return None;
    }

    let mac = packet.client_mac()?;
    let msg_type = option_message_type(packet.options)?;

    match msg_type {
        DHCP_MSG_DISCOVER => {
            let ip = allocate_ip(mac, None).await;
            esp_println::println!(
                "📡 [DHCP] Discover {:02X?} → {}.{}.{}.{}",
                mac,
                ip[0],
                ip[1],
                ip[2],
                ip[3]
            );
            build_dhcp_reply(&packet, response, ip, DHCP_MSG_OFFER)
        }
        DHCP_MSG_REQUEST => {
            if let Some(server_id) = option_server_id(packet.options) {
                if server_id != PORTAL_IP.octets() {
                    return None;
                }
            }
            let requested = option_requested_ip(packet.options).or_else(|| nonzero_ip(packet.ciaddr));
            let ip = allocate_ip(mac, requested).await;
            esp_println::println!(
                "📡 [DHCP] Request {:02X?} → {}.{}.{}.{}",
                mac,
                ip[0],
                ip[1],
                ip[2],
                ip[3]
            );
            build_dhcp_reply(&packet, response, ip, DHCP_MSG_ACK)
        }
        _ => None,
    }
}

async fn allocate_ip(mac: [u8; 6], requested: Option<[u8; 4]>) -> [u8; 4] {
    let preferred = requested.and_then(ip_last_octet_if_valid);
    let mut state = DHCP_STATE.lock().await;
    let octet = state.lease_for(mac, preferred);
    host_ip(octet)
}

fn host_ip(octet: u8) -> [u8; 4] {
    [PORTAL_PREFIX[0], PORTAL_PREFIX[1], PORTAL_PREFIX[2], octet]
}

fn ip_last_octet_if_valid(ip: [u8; 4]) -> Option<u8> {
    if ip[0..3] == PORTAL_PREFIX && (DHCP_POOL_START..=DHCP_POOL_END).contains(&ip[3]) {
        Some(ip[3])
    } else {
        None
    }
}

fn parse_dhcp_packet(data: &[u8]) -> Option<DhcpPacket<'_>> {
    if data.len() < DHCP_HEADER_LEN + DHCP_COOKIE_LEN {
        return None;
    }

    if data[DHCP_HEADER_LEN..DHCP_HEADER_LEN + DHCP_COOKIE_LEN] != DHCP_MAGIC_COOKIE {
        return None;
    }

    let op = data[0];
    let htype = data[1];
    let hlen = data[2];
    let xid = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let secs = u16::from_be_bytes([data[8], data[9]]);
    let flags = u16::from_be_bytes([data[10], data[11]]);
    let mut ciaddr = [0u8; 4];
    ciaddr.copy_from_slice(&data[12..16]);
    let mut chaddr = [0u8; 16];
    chaddr.copy_from_slice(&data[28..44]);
    let options = &data[DHCP_HEADER_LEN + DHCP_COOKIE_LEN..];

    Some(DhcpPacket {
        op,
        htype,
        hlen,
        xid,
        secs,
        flags,
        ciaddr,
        chaddr,
        options,
    })
}

fn build_dhcp_reply(
    packet: &DhcpPacket<'_>,
    response: &mut [u8],
    ip: [u8; 4],
    msg_type: u8,
) -> Option<usize> {
    if packet.htype != 1 || packet.hlen != 6 {
        return None;
    }

    if response.len() < DHCP_HEADER_LEN + DHCP_COOKIE_LEN + 64 {
        return None;
    }

    response.fill(0);
    response[0] = 2; // BOOTREPLY
    response[1] = packet.htype;
    response[2] = packet.hlen;
    response[4..8].copy_from_slice(&packet.xid.to_be_bytes());
    response[8..10].copy_from_slice(&packet.secs.to_be_bytes());
    response[10..12].copy_from_slice(&packet.flags.to_be_bytes());
    response[16..20].copy_from_slice(&ip);
    response[20..24].copy_from_slice(&PORTAL_IP.octets());
    response[28..44].copy_from_slice(&packet.chaddr);

    let mut idx = DHCP_HEADER_LEN;
    response[idx..idx + DHCP_COOKIE_LEN].copy_from_slice(&DHCP_MAGIC_COOKIE);
    idx += DHCP_COOKIE_LEN;

    append_option(response, &mut idx, DHCP_OPTION_MESSAGE_TYPE, &[msg_type])?;
    append_option(response, &mut idx, DHCP_OPTION_SERVER_IDENTIFIER, &PORTAL_IP.octets())?;
    append_option(response, &mut idx, DHCP_OPTION_SUBNET_MASK, &PORTAL_NETMASK.octets())?;
    append_option(response, &mut idx, DHCP_OPTION_ROUTER, &PORTAL_IP.octets())?;
    append_option(response, &mut idx, DHCP_OPTION_DNS, &PORTAL_IP.octets())?;
    append_option(response, &mut idx, DHCP_OPTION_LEASE_TIME, &DHCP_LEASE_TIME_SECS.to_be_bytes())?;
    append_option(response, &mut idx, DHCP_OPTION_RENEWAL, &DHCP_RENEWAL_SECS.to_be_bytes())?;
    append_option(response, &mut idx, DHCP_OPTION_REBIND, &DHCP_REBIND_SECS.to_be_bytes())?;

    if idx < response.len() {
        response[idx] = DHCP_OPTION_END;
        idx += 1;
    }

    Some(idx)
}

fn append_option(buffer: &mut [u8], idx: &mut usize, kind: u8, data: &[u8]) -> Option<()> {
    let needed = 2 + data.len();
    if *idx + needed > buffer.len() {
        return None;
    }
    buffer[*idx] = kind;
    buffer[*idx + 1] = data.len() as u8;
    buffer[*idx + 2..*idx + 2 + data.len()].copy_from_slice(data);
    *idx += needed;
    Some(())
}

fn option_message_type(options: &[u8]) -> Option<u8> {
    find_option(options, DHCP_OPTION_MESSAGE_TYPE).and_then(|data| data.first().copied())
}

fn option_requested_ip(options: &[u8]) -> Option<[u8; 4]> {
    find_option(options, DHCP_OPTION_REQUESTED_IP).and_then(slice_to_ip)
}

fn option_server_id(options: &[u8]) -> Option<[u8; 4]> {
    find_option(options, DHCP_OPTION_SERVER_IDENTIFIER).and_then(slice_to_ip)
}

fn slice_to_ip(data: &[u8]) -> Option<[u8; 4]> {
    if data.len() == 4 {
        Some([data[0], data[1], data[2], data[3]])
    } else {
        None
    }
}

fn nonzero_ip(ip: [u8; 4]) -> Option<[u8; 4]> {
    if ip == [0, 0, 0, 0] {
        None
    } else {
        Some(ip)
    }
}

fn find_option<'a>(options: &'a [u8], target: u8) -> Option<&'a [u8]> {
    let mut idx = 0;
    while idx < options.len() {
        let code = options[idx];
        match code {
            DHCP_OPTION_PAD => {
                idx += 1;
                continue;
            }
            DHCP_OPTION_END => break,
            _ => {
                if idx + 1 >= options.len() {
                    break;
                }
                let len = options[idx + 1] as usize;
                if idx + 2 + len > options.len() {
                    break;
                }
                if code == target {
                    return Some(&options[idx + 2..idx + 2 + len]);
                }
                idx += 2 + len;
            }
        }
    }
    None
}

/// Servidor DHCP mínimo para repartir IPs en la SoftAP.
#[embassy_executor::task]
pub async fn dhcp_server_task(stack: embassy_net::Stack<'static>) -> ! {
    let socket = DHCP_SOCKET.init(UdpSocket::new(
        stack,
        DHCP_RX_META.init([PacketMetadata::EMPTY; DHCP_META_CAPACITY]),
        DHCP_RX_BUF.init([0; DHCP_BUFFER_SIZE]),
        DHCP_TX_META.init([PacketMetadata::EMPTY; DHCP_META_CAPACITY]),
        DHCP_TX_BUF.init([0; DHCP_BUFFER_SIZE]),
    ));

    if let Err(err) = socket.bind(67) {
        esp_println::println!("❌ [DHCP] No se pudo abrir el socket: {:?}", err);
        loop {
            embassy_time::Timer::after_millis(1_000).await;
        }
    }

    esp_println::println!("📡 [DHCP] Servidor activo (pool {}-{})", DHCP_POOL_START, DHCP_POOL_END);

    let mut rx_frame = [0u8; DHCP_BUFFER_SIZE];
    let mut tx_frame = [0u8; DHCP_BUFFER_SIZE];

    loop {
        let (len, _meta) = match socket.recv_from(&mut rx_frame).await {
            Ok(res) => res,
            Err(err) => {
                esp_println::println!("⚠️ [DHCP] Error recibiendo paquete: {:?}", err);
                continue;
            }
        };

        if let Some(resp_len) = handle_dhcp_message(&rx_frame[..len], &mut tx_frame).await {
            if let Err(err) = socket
                .send_to(
                    &tx_frame[..resp_len],
                    IpEndpoint::new(IpAddress::Ipv4(Ipv4Address::new(255, 255, 255, 255)), 68),
                )
                .await
            {
                esp_println::println!("⚠️ [DHCP] Error enviando respuesta: {:?}", err);
            }
        }
    }
}
