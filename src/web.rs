//! Servidor web para control de relés con interfaz gráfica

use axum::{
    extract::{State},
    http::StatusCode,
    response::{Html, Json},
    routing::{get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use crate::relay::{SimulatedRelay, RelayController, RelayConfig, RelayState};
use crate::config::{SystemConfig, ConfigManager};
use crate::proto::tcp::{DingtianTcpServer};
use heapless::String as HeaplessString;
use tokio::net::TcpListener;
use anyhow::Result;
use std::sync::{Arc, Mutex};

/// Estado compartido del servidor web
#[derive(Clone)]
pub struct AppState {
    pub relay_controller: Arc<Mutex<SimulatedRelay>>,
    pub config: Arc<Mutex<SystemConfig>>,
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

/// Página principal con interfaz gráfica de control
async fn index(State(state): State<AppState>) -> Html<String> {
    let config = state.config.lock().unwrap();
    let controller = state.relay_controller.lock().unwrap();
    
    let mut relay_buttons = String::new();
    let all_states = controller.get_all_states();
    
    for relay_info in &config.relays {
        let id = relay_info.id;
        let state = all_states.get(&id).copied().unwrap_or(RelayState::Off);
        let is_on = matches!(state, RelayState::On);
        
        let button_class = if is_on { "btn-success" } else { "btn-secondary" };
        let status_text = if is_on { "ON" } else { "OFF" };
        let opposite_action = if is_on { "off" } else { "on" };
        
        relay_buttons.push_str(&format!(
            r#"
            <div class="col-md-3 mb-3">
                <div class="card">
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
                    </div>
                </div>
            </div>
            "#,
            relay_info.name.as_str(),
            relay_info.description.as_str(),
            button_class,
            status_text,
            id, id
        ));
    }
    
    let html = format!(
        r#"
<!DOCTYPE html>
<html lang="es">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>{}</title>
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
                    <h1><i class="fas fa-microchip"></i> {}</h1>
                    <p class="lead mb-0">Control de Relés - Modelo {}</p>
                </div>
                <div class="col-md-4 text-end">
                    <button class="btn btn-light" onclick="refreshStatus()">
                        <i class="fas fa-sync-alt"></i> Actualizar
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
                    <span class="badge bg-success">Puerto {}</span>
                </div>
                <div class="col-md-3">
                    <strong><i class="fas fa-plug"></i> Relés Activos:</strong>
                    <span class="badge bg-info" id="active-relays">0</span>
                </div>
                <div class="col-md-3">
                    <strong><i class="fas fa-clock"></i> Última actualización:</strong>
                    <span id="last-update">--:--:--</span>
                </div>
            </div>
        </div>

        <div class="row">
            <div class="col-12">
                <h2><i class="fas fa-toggle-on"></i> Control de Relés</h2>
            </div>
        </div>

        <div class="row" id="relay-container">
            {}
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
    </div>

    <script src="https://cdn.jsdelivr.net/npm/bootstrap@5.1.3/dist/js/bootstrap.bundle.min.js"></script>
    <script>
        // Función para controlar relés
        async function setRelay(id, state) {{
            try {{
                const response = await fetch('/api/relay/set', {{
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
                const response = await fetch('/api/relays');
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

        // Acciones rápidas
        async function allRelaysOn() {{
            for (let i = 1; i <= {}; i++) {{
                await setRelay(i, 'on');
                await new Promise(resolve => setTimeout(resolve, 100)); // Pequeña pausa
            }}
        }}

        async function allRelaysOff() {{
            for (let i = 1; i <= {}; i++) {{
                await setRelay(i, 'off');
                await new Promise(resolve => setTimeout(resolve, 100));
            }}
        }}

        async function toggleAllRelays() {{
            const response = await fetch('/api/relays');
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
        
        // Actualización inicial
        refreshStatus();
        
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
        config.app_name.as_str(), // title
        config.app_name.as_str(), // h1
        config.device_model.name.as_str(), // model
        config.tcp_server.port, // TCP port
        relay_buttons, // relay buttons HTML
        config.device_model.relay_count, // for allRelaysOn
        config.device_model.relay_count  // for allRelaysOff
    );

    Html(html)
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

/// Función principal del servidor web
pub async fn run() -> Result<()> {
    println!("🌐 Iniciando servidor web...");
    
    // Cargar configuración
    let mut config_manager = ConfigManager::new("config.json");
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
    let app_state = AppState {
        relay_controller: Arc::new(Mutex::new(relay_controller)),
        config: Arc::new(Mutex::new(config_manager.config().clone())),
    };
    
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
    let app = Router::new()
        .route("/", get(index))
        .route("/api/relays", get(get_relays))
        .route("/api/relay/set", post(set_relay))
        .route("/api/heat_metal/status", get(get_heat_metal_status))
        .route("/api/heat_metal/command", post(heat_metal_command))
        .route("/api/heat_metal/temperature", post(update_temperature))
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

