# relay_esp32

Firmware para ESP32 + simulador en PC para control y orquestación de relés con panel web embebido, API HTTP y (opcional) integración MQTT.

---
## Tabla de contenidos
- [Resumen rápido](#resumen-rápido)
- [Características](#características)
- [Estructura del proyecto](#estructura-del-proyecto)
- [Features de Cargo](#features-de-cargo)
- [Compilación y ejecución](#compilación-y-ejecución)
  - [Firmware ESP32 (ESP-IDF)](#firmware-esp32-esp-idf)
  - [Simulador PC / CLI / Web](#simulador-pc--cli--web)
- [Panel Web Embebido](#panel-web-embebido)
- [API HTTP](#api-http)
- [MQTT (opcional STA)](#mqtt-opcional-sta)
- [Módulos principales](#módulos-principales)
- [Escenarios y ejemplos](#escenarios-y-ejemplos)
- [Personalización](#personalización)
- [Roadmap breve](#roadmap-breve)
- [Licencia](#licencia)

---
## Resumen rápido
- En modo firmware intenta conectarse como **STA** (SSID/PASS en `secrets/`); si falla, levanta **AP fallback** `dtrelaySN` (pass `dtpassword`) con IP estática `192.168.7.1`.
- Sirve un **panel HTML** y API REST en el puerto 80.
- Controla 2 relés (GPIO 2 y 4 por defecto, con inversión configurable por constantes).
- Mantiene un **log circular** de eventos (ON/OFF + duración encendido).
- Simulador PC reproduce la lógica y ofrece CLI + servidor web alternativo (Axum) si se desea.

---
## Características
- Conmutación individual, pulsos temporizados, secuencias y activación simultánea con desfase.
- API JSON simple y estable para automatización externa.
- Diseño preparado para extender a más relés (mapas `FnvIndexMap`/`heapless`).
- Capa de red: intento STA → fallback AP; estado expuesto en `/api/status`.
- MQTT (sólo cuando se logra STA) para recibir comandos del tipo `home/relay/<id>/set` con payload `{ "state": "on", "duration_ms": 5000 }`.
- Panel web ligero (sin frameworks) con actualización periódica.

---
## Estructura del proyecto
```
├── Cargo.toml            # Definición de features y dependencias
├── build.rs              # Integración esp-idf (embuild)
├── src/
│   ├── firmware.rs       # Binario firmware (feature=firmware)
│   ├── pc.rs             # Binario simulador (feature=pc-sim)
│   ├── lib.rs            # Exporta traits y selección de backend
│   ├── net.rs            # Conectividad (WiFi/MQTT) + utilidades
│   ├── relay.rs          # Abstracción / controlador de relés
│   ├── gpio.rs           # Implementación GPIO (firmware)
│   ├── sim.rs            # Implementación simulada (PC)
│   └── web*_rs           # Servidores web PC (Axum) opcionales
└── secrets/              # (Ignorado en VCS) SSID / PASS / MQTT_URL
```

---
## Features de Cargo
| Feature      | Efecto principal |
|--------------|------------------|
| `firmware`   | Habilita crates ESP-IDF y bin `firmware` |
| `pc-sim`     | Activa Tokio, Axum, Clap y bin `pc` |
| `async`      | Hace que el trait `Relay` sea asíncrono |
| `full`       | Combina `firmware + pc-sim + async` |

Ejemplos:
- Sólo firmware: `--features firmware`
- Simulador asíncrono: `--features "pc-sim,async"`
- Todo: `--features full`

---
## Compilación y ejecución
### Firmware ESP32 (ESP-IDF)
1. Instala toolchain esp-idf y exporta variables (según documentación del `esp-idf` + `esp-idf-sys`).
2. Añade el target correspondiente si usas `ldproxy`/`cargo-espflash` (ej.: `xtensa-esp32-espidf`).
3. Compila:
```bash
cargo build --release --features firmware --bin firmware
```
4. Flashea (ejemplo con `espflash`):
```bash
espflash flash target/xtensa-esp32-espidf/release/firmware
```
5. Conecta al puerto serie para logs (`minicom`, `screen`, etc.).

Secrets: crea `src/secrets/SSID.txt`, `WIFI_PASS.txt`, `MQTT_URL.txt` (cada uno con una línea). Si faltan o fallan → AP fallback.

### Simulador PC / CLI / Web
```bash
# Ejecutar CLI por defecto (4 relés):
cargo run --features pc-sim --bin pc -- --relays 4

# Desactivar servidor web
cargo run --features pc-sim --bin pc -- --web=false

# Comando puntual (ej.: encender relé 2)
cargo run --features pc-sim --bin pc -- on --id 2
```

---
## Panel Web Embebido
- Disponible en `http://<ip-esp32>/` (AP: `http://192.168.7.1/`).
- Actualiza cada segundo estado de relés y logs.
- Controles: Encender/Apagar/Toggle, ON temporizado, pulsos repetidos, activación de ambos con opciones de loop, escenario de barrera (`/api/scenario`).

---
## API HTTP
Base: `http://<ip-esp32>`

| Método | Ruta             | Descripción | Body (JSON) | Respuesta |
|--------|------------------|-------------|-------------|-----------|
| GET    | `/health`        | Liveness    | —           | `ok` texto |
| GET    | `/api/status`    | Estado relés + modo (STA/AP) | — | `{ state, relays:[{id,name,on}] }` |
| GET    | `/api/logs`      | Últimos eventos (limit fijo 100) | — | `[{ts_ms,id,on,duration_ms}]` |
| POST   | `/api/relay`     | Set ON/OFF inmediato | `{id,on}` | `{ok:true}` |
| POST   | `/api/relay_timed` | ON por duración y auto-OFF | `{id,on_ms}` | `{accepted:true}` |
| POST   | `/api/pulse`     | Serie de pulsos ON/OFF | `{id,on_ms,off_ms,count}` | `{accepted:true}` |
| POST   | `/api/both`      | Activa ambos con desfase y loop opcional | `{delay_ms, loop_off?:{off_ms,count}}` | `{accepted:true}` |
| POST   | `/api/both_off`  | Apaga ambos tras retardo | `{delay_ms}` | `{accepted:true}` |
| POST   | `/api/scenario`  | Escenario barrera/puerta | `{action:"abrir"|"cerrar"}` | `{accepted:true}` |

Ejemplo `curl`:
```bash
curl -X POST http://192.168.7.1/api/relay -H 'Content-Type: application/json' \
  -d '{"id":1,"on":true}'
```

---
## MQTT (opcional STA)
- Activado sólo en modo `STA` (cuando WiFi conecta a red externa).
- Tópico esperado: `home/relay/<id>/set`.
- Payload ejemplo: `{ "state":"on", "duration_ms": 3000 }`.
- Publicación de estado (`publish_state`) es actualmente no‑op (plantilla para extender).
- URL del broker se lee desde `secrets/MQTT_URL.txt` (admite saneado básico de esquema y puerto).

---
## Módulos principales
| Módulo | Propósito | Notas |
|--------|-----------|-------|
| `relay.rs` | Abstracción, configuración y estado de relés (sim y futuro GPIO) | Usa `heapless` para no_std |
| `gpio.rs`  | Backend GPIO real (PinDriver) | Requiere `firmware` |
| `sim.rs`   | Backend simulado (vector booleano) | PC / pruebas |
| `net.rs`   | WiFi STA/AP + fallback + MQTT + utilidades | Ajusta IP AP 192.168.7.1 |
| `firmware.rs` | Entrypoint embebido, HTTP server, API, logs | Log circular `VecDeque` |
| `pc.rs`    | CLI simulada + arranque servidor web Axum | Clap subcommands |

---
## Escenarios y ejemplos
1. Encender relé 1 durante 2s:
   - HTTP: POST `/api/relay_timed` `{ "id":1, "on_ms":2000 }`
2. Pulsar relé 2 (5 veces, 300ms ON / 300ms OFF):
   - POST `/api/pulse` `{ "id":2, "on_ms":300, "off_ms":300, "count":5 }`
3. Activar ambos con desfase 1s y luego 3 ciclos OFF/ON (0.5s OFF):
   - POST `/api/both` `{ "delay_ms":1000, "loop_off": { "off_ms":500, "count":3 } }`
4. Escenario barrera abrir:
   - POST `/api/scenario` `{ "action":"abrir" }`

---
## Personalización
- GPIO: editar constantes `RELAY1_GPIO`, `RELAY2_GPIO`, e inversión en `firmware.rs`.
- SSID/PASS preferentes: archivos en `secrets/` (si SSID vacío o fallo → AP fallback).
- Cambiar IP AP: modificar bloques en `net.rs` que llaman a `esp_netif_set_ip_info`.
- Ampliar número de relés: extender arrays / mapas y lógica de handlers.
- Añadir publicación MQTT real: guardar el cliente en un `static` y exponer método en `MqttHandle`.

---
## Roadmap breve
- [ ] Persistencia de configuración (NVS)
- [ ] TLS para MQTT / autenticación básica HTTP
- [ ] WebSocket o SSE para eventos en tiempo real
- [ ] Tests de integración sobre simulador (PC)
- [ ] Refactor a tasks FreeRTOS para temporizaciones sin `std::thread`

---
## Licencia
Dual-licensed bajo **MIT OR Apache-2.0**. Escoge la que prefieras.

MIT License: ver `LICENSE-MIT`  •  Apache License 2.0: ver `LICENSE-APACHE`

---
## Descargo
Proyecto educativo / base: No se garantiza robustez para entornos críticos. Revisa límites de corriente, aislamientos y seguridad eléctrica antes de usar hardware real.
