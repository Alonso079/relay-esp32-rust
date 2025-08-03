use serde::{Deserialize, Serialize};
use std::{fs, sync::{Arc, RwLock}};
use notify::{Watcher, RecursiveMode, watcher};
use std::sync::mpsc::channel;
use std::time::Duration;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NetworkConfig {
    pub ip_address: String,
    pub port: u16,
    pub gateway: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RelayConfig {
    pub id: u8,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppConfig {
    pub app_name: String,
    pub network: NetworkConfig,
    pub relays: Vec<RelayConfig>,
}

pub struct ConfigManager {
    pub config: Arc<RwLock<AppConfig>>,
    path: String,
}

impl ConfigManager {
    pub fn new(path: &str) -> Self {
        let config = Self::load_from_file(path).unwrap();
        Self {
            config: Arc::new(RwLock::new(config)),
            path: path.to_string(),
        }
    }

    pub fn load_from_file(path: &str) -> Result<AppConfig, Box<dyn std::error::Error>> {
        let data = fs::read_to_string(path)?;
        let config: AppConfig = serde_json::from_str(&data)?;
        Ok(config)
    }

    pub fn reload(&self) {
        if let Ok(new_config) = Self::load_from_file(&self.path) {
            let mut cfg = self.config.write().unwrap();
            *cfg = new_config;
        }
    }

    pub fn start_hot_reload(&self) {
        let path = self.path.clone();
        let config = Arc::clone(&self.config);
        std::thread::spawn(move || {
            let (tx, rx) = channel();
            let mut watcher = watcher(tx, Duration::from_secs(2)).unwrap();
            watcher.watch(&path, RecursiveMode::NonRecursive).unwrap();
            loop {
                match rx.recv() {
                    Ok(_) => {
                        if let Ok(new_config) = ConfigManager::load_from_file(&path) {
                            let mut cfg = config.write().unwrap();
                            *cfg = new_config;
                            println!("Config recargada en caliente.");
                        }
                    }
                    Err(e) => println!("watch error: {:?}", e),
                }
            }
        });
    }
}
