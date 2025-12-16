//! Protocolo HTTP simplificado para entornos embebidos (`no_std`).

use heapless::{FnvIndexMap, String as HeaplessString, Vec as HeaplessVec};

pub type HttpString = HeaplessString<256>;
pub type HttpVec<T> = HeaplessVec<T, 16>;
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
pub struct HttpClient;

impl HttpClient {
    pub fn new() -> Self {
        Self
    }

    pub async fn send_request(&self, _request: HttpRequest) -> Result<HttpResponse, &'static str> {
        let headers = HttpMap::new();
        let mut body = HttpString::new();
        body.push_str("OK")
            .map_err(|_| "String capacity exceeded")?;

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
                let mut method = HttpString::new();
                let _ = method.push_str("GET");
                method
            },
            path: {
                let mut path = HttpString::new();
                let _ = path.push_str("/");
                path
            },
            headers: HttpMap::new(),
            body: HttpString::new(),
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
            body: HttpString::new(),
        }
    }
}

impl Default for HttpResponse {
    fn default() -> Self {
        Self::new()
    }
}
