//! Protocolo HTTP para comunicación con relés
//! Optimizado para funcionar tanto en `std` como `no_std`

#[cfg(feature = "std")]
use std::collections::HashMap;

#[cfg(not(feature = "std"))]
use heapless::{FnvIndexMap, String, Vec};

#[cfg(feature = "std")]
pub type HttpString = std::string::String;
#[cfg(feature = "std")]
pub type HttpVec<T> = std::vec::Vec<T>;
#[cfg(feature = "std")]
pub type HttpMap<K, V> = HashMap<K, V>;

#[cfg(not(feature = "std"))]
pub type HttpString = String<256>;
#[cfg(not(feature = "std"))]
pub type HttpVec<T> = Vec<T, 16>;
#[cfg(not(feature = "std"))]
pub type HttpMap<K, V> = FnvIndexMap<K, V, 16>;

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: HttpString,
    pub path: HttpString,
    pub headers: HttpMap<HttpString, HttpString>,
    pub body: HttpString,
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: HttpMap<HttpString, HttpString>,
    pub body: HttpString,
}

#[derive(Debug)]
pub struct HttpClient {
    // Eliminamos el campo problemático que causaba el warning
    // pub base_url: String<128>,
}

impl HttpClient {
    pub fn new() -> Self {
        Self {
            // Inicialización simplificada
        }
    }

    #[cfg(feature = "std")]
    pub async fn send_request(&self, _request: HttpRequest) -> Result<HttpResponse, Box<dyn std::error::Error>> {
        // Implementación std con reqwest o similar
        Ok(HttpResponse {
            status: 200,
            headers: HttpMap::new(),
            body: "OK".to_string(),
        })
    }

    #[cfg(not(feature = "std"))]
    pub async fn send_request(&self, _request: HttpRequest) -> Result<HttpResponse, &'static str> {
        // Implementación no_std simplificada
        let headers = HttpMap::new();
        let mut body = HttpString::new();
        body.push_str("OK").map_err(|_| "String capacity exceeded")?;
        
        Ok(HttpResponse {
            status: 200,
            headers,
            body,
        })
    }
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

// Funciones auxiliares para construcción de requests
impl HttpRequest {
    pub fn new() -> Self {
        Self {
            method: {
                #[cfg(feature = "std")]
                { "GET".to_string() }
                #[cfg(not(feature = "std"))]
                { 
                    let mut method = HttpString::new();
                    method.push_str("GET").unwrap_or(());
                    method
                }
            },
            path: {
                #[cfg(feature = "std")]
                { "/".to_string() }
                #[cfg(not(feature = "std"))]
                { 
                    let mut path = HttpString::new();
                    path.push_str("/").unwrap_or(());
                    path
                }
            },
            headers: HttpMap::new(),
            body: {
                #[cfg(feature = "std")]
                { String::new() }
                #[cfg(not(feature = "std"))]
                { HttpString::new() }
            },
        }
    }
}

impl Default for HttpRequest {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpResponse {
    pub fn new() -> Self {
        Self {
            status: 200,
            headers: HttpMap::new(),
            body: {
                #[cfg(feature = "std")]
                { String::new() }
                #[cfg(not(feature = "std"))]
                { HttpString::new() }
            },
        }
    }
}

impl Default for HttpResponse {
    fn default() -> Self {
        Self::new()
    }
}
