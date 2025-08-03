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
    jog_time_ms: u32,
    enabled: bool,
}

#[derive(Deserialize)]
struct SetRelayRequest {
    id: u8,
    state: RelayState,
}

#[derive(Deserialize)]
struct JogRelayRequest {
    id: u8,
    duration_ms: Option<u32>,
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
        if !relay_info.enabled {
            continue;
        }
        
        let id = relay_info.id;
        let state = all_states.get(&id).copied().unwrap_or(RelayState::Off);
        let is_on = matches!(state, RelayState::On);
        
        let button_class = if is_on { "btn-success" } else { "btn-secondary" };
        let status_text = if is_on { "ON" } else { "OFF" };
        let jog_time_sec = relay_info.jog_time_ms as f32 / 1000.0;
        
        relay_buttons.push_str(&format!(
            r#"
            <div class="col-lg-3 col-md-4 col-sm-6 mb-4">
                <div class="card h-100" data-relay-id="{}">
                    <div class="card-body text-center d-flex flex-column">
                        <h5 class="card-title">{}</h5>
                        <p class="card-text text-muted small flex-grow-1">{}</p>
                        <div class="relay-status mb-3">
                            <span class="badge {} fs-6">{}</span>
                        </div>
                        <div class="btn-group-vertical w-100 gap-1">
                            <div class="btn-group">
                                <button class="btn btn-success btn-sm" onclick="setRelay({}, true)" title="Encender">
                                    <i class="fas fa-power-off"></i> ON
                                </button>
                                <button class="btn btn-danger btn-sm" onclick="setRelay({}, false)" title="Apagar">
                                    <i class="fas fa-stop"></i> OFF
                                </button>
                            </div>
                            <button class="btn btn-warning btn-sm" onclick="jogRelay({}, {})" title="Activar por {}s">
                                <i class="fas fa-play-circle"></i> JOG ({}s)
                            </button>
                            <div class="input-group input-group-sm">
                                <input type="number" class="form-control" id="custom-time-{}" 
                                       placeholder="{}ms" min="{}" max="{}" 
                                       value="{}" title="Tiempo personalizado">
                                <button class="btn btn-outline-info" onclick="jogRelayCustom({})" title="JOG personalizado">
                                    <i class="fas fa-clock"></i>
                                </button>
                            </div>
                        </div>
                    </div>
                </div>
            </div>
            "#,
            id,
            relay_info.name.as_str(),
            relay_info.description.as_str(),
            button_class,
            status_text,
            id, id,
            id, relay_info.jog_time_ms, jog_time_sec, jog_time_sec,
            id, relay_info.jog_time_ms, config.jogging.min_time_ms, config.jogging.max_time_ms,
            relay_info.jog_time_ms, id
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
    <link href="https://cdn.jsdelivr.net/npm/bootstrap@5.3.2/dist/css/bootstrap.min.css" rel="stylesheet">
    <link href="https://cdnjs.cloudflare.com/ajax/libs/font-awesome/6.5.0/css/all.min.css" rel="stylesheet">
    <style>
        body {{ 
            background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
            min-height: 100vh;
        }}
        .main-container {{
            background: rgba(255, 255, 255, 0.95);
            border-radius: 20px;
            margin: 20px;
            padding: 30px;
            box-shadow: 0 20px 40px rgba(0,0,0,0.1);
        }}
        .card {{ 
            border: none;
            box-shadow: 0 8px 25px rgba(0,0,0,0.15);
            transition: all 0.3s ease;
            border-radius: 15px;
        }}
        .card:hover {{ 
            transform: translateY(-8px);
            box-shadow: 0 15px 40px rgba(0,0,0,0.2);
        }}
        .btn {{ 
            border-radius: 10px;
            font-weight: 500;
            transition: all 0.2s ease;
        }}
        .btn:hover {{
            transform: scale(1.05);
        }}
        .status-bar {{
            background: linear-gradient(135deg, #4facfe 0%, #00f2fe 100%);
            color: white;
            border-radius: 15px;
            padding: 1.5rem;
            margin-bottom: 2rem;
            box-shadow: 0 10px 30px rgba(79, 172, 254, 0.3);
        }}
        .emergency-stop {{
            position: fixed;
            top: 20px;
            right: 20px;
            z-index: 1000;
        }}
        .controls-panel {{
            background: linear-gradient(135deg, #fa709a 0%, #fee140 100%);
            border-radius: 15px;
            padding: 1.5rem;
            color: white;
            margin-bottom: 2rem;
        }}
        .relay-status {{
            margin: 1rem 0;
        }}
        .input-group-sm .form-control {{
            border-radius: 8px;
        }}
        .toast {{
            border-radius: 15px;
        }}
    </style>
</head>
<body>
    <!-- Toast Container -->
    <div class="toast-container position-fixed top-0 end-0 p-3">
        <div id="notification-toast" class="toast" role="alert">
            <div class="toast-header">
                <i class="fas fa-info-circle text-primary me-2"></i>
                <strong class="me-auto">Estado</strong>
                <button type="button" class="btn-close" data-bs-dismiss="toast"></button>
            </div>
            <div class="toast-body"></div>
        </div>
    </div>

    <!-- Emergency Stop -->
    <div class="emergency-stop">
        <button class="btn btn-danger btn-lg shadow" onclick="emergencyStop()">
            <i class="fas fa-exclamation-triangle"></i> EMERGENCY STOP
        </button>
    </div>

    <div class="main-container">
        <!-- Header -->
        <div class="text-center mb-4">
            <h1 class="display-5 fw-bold">
                <i class="fas fa-microchip text-primary"></i> {}
            </h1>
            <p class="lead text-muted">Control Avanzado de Relés - Modelo {}</p>
        </div>

        <!-- Status Bar -->
        <div class="status-bar">
            <div class="row text-center">
                <div class="col-md-3">
                    <h6><i class="fas fa-network-wired me-2"></i>Red</h6>
                    <span class="badge bg-light text-dark">Conectado</span>
                </div>
                <div class="col-md-3">
                    <h6><i class="fas fa-server me-2"></i>TCP</h6>
                    <span class="badge bg-light text-dark">Puerto {}</span>
                </div>
                <div class="col-md-3">
                    <h6><i class="fas fa-plug me-2"></i>Activos</h6>
                    <span class="badge bg-light text-dark" id="active-relays">0</span>
                </div>
                <div class="col-md-3">
                    <h6><i class="fas fa-clock me-2"></i>Actualizado</h6>
                    <span class="badge bg-light text-dark" id="last-update">--:--:--</span>
                </div>
            </div>
        </div>

        <!-- Quick Controls -->
        <div class="controls-panel">
            <div class="row align-items-center">
                <div class="col-md-8">
                    <h5><i class="fas fa-magic me-2"></i>Controles Rápidos</h5>
                    <div class="btn-group me-2" role="group">
                        <button class="btn btn-light" onclick="allRelaysAction('on')">
                            <i class="fas fa-power-off"></i> Todos ON
                        </button>
                        <button class="btn btn-light" onclick="allRelaysAction('off')">
                            <i class="fas fa-stop"></i> Todos OFF
                        </button>
                        <button class="btn btn-light" onclick="allRelaysAction('toggle')">
                            <i class="fas fa-exchange-alt"></i> Alternar
                        </button>
                    </div>
                </div>
                <div class="col-md-4 text-end">
                    <button class="btn btn-light" onclick="refreshStatus()">
                        <i class="fas fa-sync-alt"></i> Actualizar
                    </button>
                </div>
            </div>
        </div>

        <!-- Relay Controls -->
        <div class="row" id="relay-container">
            {}
        </div>
    </div>

    <script src="https://cdn.jsdelivr.net/npm/bootstrap@5.3.2/dist/js/bootstrap.bundle.min.js"></script>
    <script>
        // Función para mostrar notificaciones
        function showToast(message, type = 'info') {{
            const toast = document.getElementById('notification-toast');
            const body = toast.querySelector('.toast-body');
            const icon = toast.querySelector('.fas');
            
            body.textContent = message;
            icon.className = `fas fa-${{type === 'success' ? 'check-circle text-success' : 
                                    type === 'error' ? 'exclamation-circle text-danger' : 
                                    'info-circle text-primary'}} me-2`;
            
            new bootstrap.Toast(toast).show();
        }}

        // Función para controlar relés
        async function setRelay(id, state) {{
            try {{
                const response = await fetch('/api/relay/set', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/json' }},
                    body: JSON.stringify({{ id: id, state: state ? 'On' : 'Off' }})
                }});
                
                if (response.ok) {{
                    showToast(`Relé ${{id}} ${{state ? 'encendido' : 'apagado'}}`, 'success');
                    await refreshStatus();
                }} else {{
                    showToast('Error controlando relé', 'error');
                }}
            }} catch (error) {{
                showToast('Error de conexión: ' + error.message, 'error');
            }}
        }}

        // Función para jogging con tiempo por defecto
        async function jogRelay(id, duration_ms) {{
            try {{
                const response = await fetch('/api/relay/jog', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/json' }},
                    body: JSON.stringify({{ id: id, duration_ms: duration_ms }})
                }});
                
                if (response.ok) {{
                    showToast(`JOG Relé ${{id}} por ${{duration_ms/1000}}s`, 'success');
                    await refreshStatus();
                }} else {{
                    showToast('Error en JOG', 'error');
                }}
            }} catch (error) {{
                showToast('Error de conexión: ' + error.message, 'error');
            }}
        }}

        // Función para jogging con tiempo personalizado
        async function jogRelayCustom(id) {{
            const input = document.getElementById(`custom-time-${{id}}`);
            const duration_ms = parseInt(input.value) || {};
            
            if (duration_ms < {} || duration_ms > {}) {{
                showToast(`Tiempo debe estar entre {} y {}ms`, 'error');
                return;
            }}
            
            await jogRelay(id, duration_ms);
        }}

        // Actualizar estado de todos los relés
        async function refreshStatus() {{
            try {{
                const response = await fetch('/api/relays');
                const relays = await response.json();
                
                let activeCount = 0;
                relays.forEach(relay => {{
                    if (relay.state === 'On') activeCount++;
                    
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
                showToast('Error actualizando estado', 'error');
            }}
        }}

        // Acciones grupales
        async function allRelaysAction(action) {{
            const relays = await (await fetch('/api/relays')).json();
            let promises = [];
            
            for (const relay of relays) {{
                let newState;
                switch(action) {{
                    case 'on': newState = true; break;
                    case 'off': newState = false; break;
                    case 'toggle': newState = relay.state !== 'On'; break;
                }}
                promises.push(setRelay(relay.id, newState));
                await new Promise(resolve => setTimeout(resolve, 100));
            }}
            
            showToast(`Acción "${{action}}" ejecutada en todos los relés`, 'success');
        }}

        async function emergencyStop() {{
            if (confirm('¿Está seguro de ejecutar PARADA DE EMERGENCIA?')) {{
                await allRelaysAction('off');
                showToast('🚨 PARADA DE EMERGENCIA EJECUTADA', 'error');
            }}
        }}

        // Auto-refresh cada 5 segundos
        setInterval(refreshStatus, 5000);
        
        // Carga inicial
        refreshStatus();
    </script>
</body>
</html>
        "#,
        config.app_name.as_str(), // title
        config.app_name.as_str(), // h1
        config.device_model.name.as_str(), // model
        config.tcp_server.port, // TCP port
        relay_buttons, // relay buttons HTML
        config.jogging.default_time_ms, // default jog time
        config.jogging.min_time_ms, config.jogging.max_time_ms, // min/max times
        config.jogging.min_time_ms, config.jogging.max_time_ms // for validation message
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
            jog_time_ms: relay_info.jog_time_ms,
            enabled: relay_info.enabled,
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

/// API: Jogging de relé (activar por tiempo limitado)
async fn jog_relay(
    State(state): State<AppState>,
    Json(request): Json<JogRelayRequest>
) -> Result<Json<RelayStatus>, StatusCode> {
    let controller = state.relay_controller.lock().unwrap();
    let config = state.config.lock().unwrap();
    
    // Verificar que el relé existe
    let relay_info = config.relays.iter().find(|r| r.id == request.id)
        .ok_or(StatusCode::BAD_REQUEST)?;
    
    if !relay_info.enabled {
        return Err(StatusCode::FORBIDDEN);
    }
    
    // Usar tiempo personalizado o por defecto
    let duration_ms = request.duration_ms.unwrap_or(relay_info.jog_time_ms);
    
    // Validar tiempo dentro de límites
    if duration_ms < config.jogging.min_time_ms || duration_ms > config.jogging.max_time_ms {
        return Err(StatusCode::BAD_REQUEST);
    }
    
    drop(controller);
    drop(config);
    
    // Ejecutar jogging en background
    let controller_clone = Arc::clone(&state.relay_controller);
    let relay_id = request.id;
    
    tokio::spawn(async move {
        // Encender relé
        {
            let mut controller = controller_clone.lock().unwrap();
            let _ = controller.set_relay(relay_id, RelayState::On);
        }
        
        // Esperar tiempo especificado
        tokio::time::sleep(tokio::time::Duration::from_millis(duration_ms as u64)).await;
        
        // Apagar relé
        {
            let mut controller = controller_clone.lock().unwrap();
            let _ = controller.set_relay(relay_id, RelayState::Off);
        }
    });
    
    let config = state.config.lock().unwrap();
    let relay_info = config.relays.iter().find(|r| r.id == request.id).unwrap();
    
    Ok(Json(RelayStatus {
        id: request.id,
        name: relay_info.name.as_str().to_string(),
        state: RelayState::On, // Temporalmente encendido
        inverted: relay_info.inverted,
        jog_time_ms: relay_info.jog_time_ms,
        enabled: relay_info.enabled,
    }))
}

/// API: Obtener estado de sistemas de calentamiento
async fn get_heat_metal_status(_state: State<AppState>) -> Json<Vec<HeatMetalStatus>> {
    // TODO: Implementar cuando tengamos HeatMetalManager
    Json(vec![])
}

/// API: Enviar comando a sistema de calentamiento
async fn heat_metal_command(
    _state: State<AppState>,
    Json(command): Json<HeatMetalCommand>
) -> StatusCode {
    // TODO: Implementar control de calentamiento
    println!("🔥 Comando Heat Metal: {:?}", command);
    StatusCode::OK
}

/// API: Actualizar temperatura de un sistema
async fn update_temperature(
    _state: State<AppState>,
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
        .route("/api/relay/jog", post(jog_relay))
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
