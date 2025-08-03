//! Simulación de relés en PC con Tokio

use crate::relay::{SimulatedRelay, RelayController, RelayConfig, RelayState, RelayManager};
use heapless::String;
use tokio::time::{sleep, Duration};

#[cfg(feature = "pc-sim")]
use clap::{Parser, Subcommand};
use anyhow::Result;
use crate::relay::{RelayBackend, RelayError};
use crate::proto::http::HttpClient;

#[derive(Parser, Debug, Clone, PartialEq)]
#[command(name = "relay_rust")]
#[command(about = "Relay controller CLI simulation")]
struct Args {
    #[command(subcommand)]
    command: Commands,
    
    #[arg(long, default_value = "http://192.168.1.50")]
    base_url: String,
}

#[derive(Subcommand)]
enum Commands {
    /// Turn relay ON
    On { id: u8 },
    /// Turn relay OFF  
    Off { id: u8 },
    /// Toggle relay state
    Toggle { id: u8 },
    /// Pulse relay for specified milliseconds
    Pulse { id: u8, duration: u64 },
    /// Get relay status
    Status,
    /// Interactive mode
    Interactive,
    /// Heat Metal control
    Heat { 
        relay_id: u8, 
        target_temp: f32,
        #[arg(long, default_value = "100.0")]
        max_temp: f32 
    },
    /// Update temperature for heat metal system
    Temp { relay_id: u8, temperature: f32 },
    /// Emergency stop all heating
    EmergencyStop,
}

struct MockBackend {
    http: HttpClient,
}

impl RelayBackend for MockBackend {
    async fn set_hw(&mut self, id: u8, on: bool) -> Result<(), RelayError> {
        self.http.set_relay(id, on).await
            .map_err(|_| RelayError::HardwareError)?;
        println!("🔌 Relay {} {}", id, if on { "ON" } else { "OFF" });
        Ok(())
    }
}

pub async fn run() -> Result<()> {
    env_logger::init();
    
    let args = Args::parse();
    let mut controller = RelayController::new();
    let mut backend = MockBackend {
        http: HttpClient::new(args.base_url),
    };
    
    match args.command {
        Commands::On { id } => {
            controller.on(id, &mut backend).await
                .map_err(|e| anyhow::anyhow!("Failed to turn on relay {}: {}", id, e))?;
        }
        Commands::Off { id } => {
            controller.off(id, &mut backend).await
                .map_err(|e| anyhow::anyhow!("Failed to turn off relay {}: {}", id, e))?;
        }
        Commands::Toggle { id } => {
            let current_state = controller.get_state(id)
                .ok_or_else(|| anyhow::anyhow!("Invalid relay ID: {}", id))?;
            
            if current_state.on {
                controller.off(id, &mut backend).await?;
            } else {
                controller.on(id, &mut backend).await?;
            }
        }
        Commands::Pulse { id, duration } => {
            controller.pulse(id, duration, &mut backend).await
                .map_err(|e| anyhow::anyhow!("Failed to pulse relay {}: {}", id, e))?;
            println!("⏱️  Relay {} pulsed for {}ms", id, duration);
        }
        Commands::Status => {
            let status = backend.http.get_status().await?;
            println!("📊 Status: {}", status);
            
            for id in 1..=8 {
                if let Some(state) = controller.get_state(id) {
                    println!("  Relay {}: {}", id, if state.on { "ON" } else { "OFF" });
                }
            }
        }
        Commands::Interactive => {
            println!("🎮 Interactive mode - type 'help' for commands");
            interactive_mode(&mut controller, &mut backend).await?;
        }
        Commands::Heat { relay_id, target_temp, max_temp } => {
            println!("🔥 Setting up Heat Metal system for relay {}", relay_id);
            println!("   Target: {}°C, Max: {}°C", target_temp, max_temp);
            
            // Simular configuración del sistema de calentamiento
            controller.on(relay_id, &mut backend).await?;
            println!("🌡️ Heat Metal system activated");
        }
        Commands::Temp { relay_id, temperature } => {
            println!("🌡️ Temperature update: Relay {} = {}°C", relay_id, temperature);
            
            // Simular control de temperatura
            if temperature > 80.0 {
                controller.off(relay_id, &mut backend).await?;
                println!("🔥 Heating OFF - Target temperature reached");
            } else if temperature < 60.0 {
                controller.on(relay_id, &mut backend).await?;
                println!("🔥 Heating ON - Below target temperature");
            }
        }
        Commands::EmergencyStop => {
            println!("🚨 EMERGENCY STOP - All heating systems");
            for id in 1..=8 {
                let _ = controller.off(id, &mut backend).await;
            }
            println!("✅ All relays turned OFF for safety");
        }
    }
    
    Ok(())
}

#[cfg(feature = "pc-sim")]
async fn interactive_mode(
    controller: &mut RelayController, 
    backend: &mut MockBackend
) -> Result<()> {
    use std::io::{self, Write};
    
    loop {
        print!("relay> ");
        io::stdout().flush()?;
        
        let mut input = String::new();
        io::stdin().read_line(&mut input)?;
        let input = input.trim();
        
        if input.is_empty() {
            continue;
        }
        
        let parts: Vec<&str> = input.split_whitespace().collect();
        match parts.as_slice() {
            ["help"] => {
                println!("Commands:");
                println!("  on <id>, off <id>, toggle <id>, pulse <id> <ms>");
                println!("  heat <id> <target_temp>, temp <id> <current_temp>");
                println!("  emergency, status, quit");
            }
            ["quit"] | ["exit"] => break,
            ["on", id] => {
                if let Ok(id) = id.parse::<u8>() {
                    let _ = controller.on(id, backend).await;
                }
            }
            ["off", id] => {
                if let Ok(id) = id.parse::<u8>() {
                    let _ = controller.off(id, backend).await;
                }
            }
            ["status"] => {
                for id in 1..=8 {
                    if let Some(state) = controller.get_state(id) {
                        println!("  Relay {}: {}", id, if state.on { "ON" } else { "OFF" });
                    }
                }
            }
            ["heat", id, temp] => {
                if let (Ok(id), Ok(temp)) = (id.parse::<u8>(), temp.parse::<f32>()) {
                    println!("🔥 Setting up Heat Metal: Relay {} target {}°C", id, temp);
                    let _ = controller.on(id, backend).await;
                }
            }
            ["temp", id, temp] => {
                if let (Ok(id), Ok(temp)) = (id.parse::<u8>(), temp.parse::<f32>()) {
                    println!("🌡️ Temperature: Relay {} = {}°C", id, temp);
                    
                    // Simular control automático
                    if temp > 80.0 {
                        let _ = controller.off(id, backend).await;
                        println!("   Heating OFF - Too hot!");
                    } else if temp < 60.0 {
                        let _ = controller.on(id, backend).await;
                        println!("   Heating ON - Too cold!");
                    }
                }
            }
            ["emergency"] => {
                println!("🚨 EMERGENCY STOP ALL");
                for id in 1..=8 {
                    let _ = controller.off(id, backend).await;
                }
            }
            _ => println!("Unknown command. Type 'help' for available commands."),
        }
    }
    
    Ok(())
}

pub async fn run_simulation() {
    println!("🖥️  Iniciando simulación PC...");
    
    // Crear controlador simulado
    let mut relay_controller = SimulatedRelay::new();
    
    // Configurar relés de ejemplo
    for i in 1..=4 {
        let config = RelayConfig {
            id: i,
            name: String::from_str(&format!("PC Relay {}", i)).unwrap_or_default(),
            inverted: i % 2 == 0, // Alternar lógica invertida
        };
        relay_controller.add_relay(config).unwrap();
    }
    
    // Usar RelayManager para tracking de eventos
    let mut manager = RelayManager::new(relay_controller);
    
    println!("📡 Relés configurados. Iniciando demo...");
    
    // Demo de control de relés
    for cycle in 1..=10 {
        println!("\n🔄 Ciclo {}", cycle);
        
        // Alternar cada relé
        for relay_id in 1..=4 {
            let new_state = if cycle % 2 == 0 { RelayState::On } else { RelayState::Off };
            
            if let Err(e) = manager.set_relay_with_event(relay_id, new_state) {
                eprintln!("❌ Error controlando relay {}: {}", relay_id, e);
            } else {
                println!("✅ Relay {} -> {}", relay_id, new_state);
            }
        }
        
        // Mostrar estados actuales
        let states = manager.controller().get_all_states();
        println!("📊 Estados actuales:");
        for (id, state) in states.iter() {
            println!("   Relay {}: {}", id, state);
        }
        
        // Mostrar eventos recientes
        let events = manager.get_recent_events();
        if !events.is_empty() {
            println!("📝 Eventos recientes: {} eventos", events.len());
        }
        
        sleep(Duration::from_secs(1)).await;
    }
    
    println!("\n🏁 Demo completado!");
}

#[cfg(feature = "pc-sim")]
#[tokio::main]
async fn main() -> Result<()> {
    if let Err(e) = run().await {
        eprintln!("Error: {}", e);
        std::process::exit(1);
    }
    Ok(())
}
