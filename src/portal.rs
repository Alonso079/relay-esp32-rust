#![cfg(feature = "firmware-net")]

use core::fmt::Write;
use core::str;

use embassy_net::tcp::{Error as TcpError, TcpSocket};
use embassy_net::Stack;
use embassy_time::{Duration, Timer};
use esp_println::println;
use heapless::String as HeaplessString;
use static_cell::StaticCell;

const PORTAL_HTML: &str = r#"<!DOCTYPE html>
<html lang="es">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>DT Relay - Portal</title>
    <style>
        body { font-family: 'Inter', system-ui, -apple-system, BlinkMacSystemFont, sans-serif; margin: 0; padding: 0; background: linear-gradient(135deg, #667eea 0%, #764ba2 100%); color: #f7f7ff; }
        .card { max-width: 640px; margin: 40px auto; padding: 32px; background: rgba(15, 15, 35, 0.85); border-radius: 24px; box-shadow: 0 25px 60px rgba(7, 7, 15, 0.35); backdrop-filter: blur(6px); }
        h1 { margin-top: 0; font-size: 2rem; }
        .pill { display: inline-flex; align-items: center; gap: 8px; padding: 6px 14px; border-radius: 999px; background: rgba(255, 255, 255, 0.12); font-size: 0.85rem; }
        .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 16px; margin: 24px 0; }
        .tile { border-radius: 16px; padding: 18px; background: rgba(255, 255, 255, 0.08); }
        .tile strong { display: block; margin-bottom: 6px; color: #fdd835; }
        ol { padding-left: 18px; }
        footer { margin-top: 24px; font-size: 0.85rem; opacity: 0.75; }
        code { background: rgba(255, 255, 255, 0.12); padding: 2px 6px; border-radius: 6px; }
    </style>
</head>
<body>
    <div class="card">
        <span class="pill">🚀 Portal de configuración local</span>
        <h1>DT Relay AP 192.168.7.1</h1>
        <p>Conéctate a la red <strong>dtrelaySN</strong> (pass <code>dtpassword</code>). Este portal corre directamente en el ESP32 y sirve para comprobar conectividad mientras se carga el panel completo.</p>
        <div class="grid">
            <div class="tile">
                <strong>IP del portal</strong>
                192.168.7.1
            </div>
            <div class="tile">
                <strong>Rango DHCP</strong>
                192.168.7.100 – 192.168.7.150
            </div>
            <div class="tile">
                <strong>Credenciales</strong>
                WPA2 · canal 6
            </div>
        </div>
        <h2>Siguientes pasos</h2>
        <ol>
            <li>Abre <code>http://192.168.7.1</code> desde cualquier dispositivo conectado al AP.</li>
            <li>Verifica que recibiste una IP en el rango 192.168.7.x (el servidor DHCP está embebido).</li>
            <li>Cuando el firmware principal cargue el panel web, este portal se actualizará automáticamente.</li>
        </ol>
        <footer>
            Endpoint diagnóstico disponible en <code>/health</code>. Firmware Rust · Embassy + esp-hal.
        </footer>
    </div>
</body>
</html>"#;

const HEALTH_PAYLOAD: &str = r#"{"status":"ok","portal":"ready"}"#;

static PORTAL_RX_BUF: StaticCell<[u8; 2048]> = StaticCell::new();
static PORTAL_TX_BUF: StaticCell<[u8; 2048]> = StaticCell::new();

#[embassy_executor::task]
pub async fn http_server_task(stack: Stack<'static>) -> ! {
    let rx_buf = PORTAL_RX_BUF.init([0; 2048]);
    let tx_buf = PORTAL_TX_BUF.init([0; 2048]);
    let mut socket = TcpSocket::new(stack, rx_buf, tx_buf);
    socket.set_timeout(Some(Duration::from_secs(10)));

    loop {
        if let Err(err) = socket.accept(80).await
        {
            println!("⚠️ Portal HTTP: error aceptando conexión: {:?}", err);
            Timer::after(Duration::from_millis(200)).await;
            socket.abort();
            continue;
        }

        println!("🌐 Portal HTTP: cliente {:?}", socket.remote_endpoint());

        if let Err(err) = serve_client(&mut socket).await {
            println!("⚠️ Portal HTTP: error atendiendo cliente: {:?}", err);
        }

        socket.close();
        // Pequeña pausa para liberar recursos antes de volver a escuchar.
        Timer::after(Duration::from_millis(50)).await;
    }
}

async fn serve_client(socket: &mut TcpSocket<'_>) -> Result<(), TcpError> {
    let mut buf = [0u8; 512];
    let read = socket.read(&mut buf).await?;
    if read == 0 {
        return Ok(());
    }

    let request = match str::from_utf8(&buf[..read]) {
        Ok(text) => text,
        Err(_) => {
            send_response(socket, "400 Bad Request", "text/plain; charset=utf-8", "Solicitud inválida").await?;
            return Ok(());
        }
    };

    let mut parts = request.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    if method != "GET" {
        send_response(
            socket,
            "405 Method Not Allowed",
            "text/plain; charset=utf-8",
            "Solo se aceptan peticiones GET",
        )
        .await?;
        return Ok(());
    }

    match path {
        "/" | "/index.html" => {
            send_response(socket, "200 OK", "text/html; charset=utf-8", PORTAL_HTML).await?
        }
        "/health" => {
            send_response(socket, "200 OK", "application/json", HEALTH_PAYLOAD).await?
        }
        _ => {
            send_response(socket, "404 Not Found", "text/plain; charset=utf-8", "Ruta no encontrada").await?
        }
    }

    Ok(())
}

async fn send_response(
    socket: &mut TcpSocket<'_>,
    status_line: &str,
    content_type: &str,
    body: &str,
) -> Result<(), TcpError> {
    let mut header = HeaplessString::<512>::new();
    let _ = write!(
        header,
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status_line,
        content_type,
        body.as_bytes().len()
    );
    write_all(socket, header.as_bytes()).await?;
    write_all(socket, body.as_bytes()).await?;
    socket.flush().await?;
    Ok(())
}

async fn write_all(socket: &mut TcpSocket<'_>, data: &[u8]) -> Result<(), TcpError> {
    let mut offset = 0;
    while offset < data.len() {
        let written = socket.write(&data[offset..]).await?;
        if written == 0 {
            return Err(TcpError::ConnectionReset);
        }
        offset += written;
    }
    Ok(())
}
