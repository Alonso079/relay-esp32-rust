![banner](arduino/pn_barrera/diagram.png "PN + Barrera + Semáforo")

# relay_esp32

Firmware 100 % Rust para orquestar un paso a nivel (PN), barrera abatible y semáforo de tres luces (sin sirena dedicada) usando un ESP32 o el simulador para PC. Incluye panel web, API REST, control por Bluetooth y ganchos MQTT.

---
## Tabla de contenidos
- [Resumen exprés](#resumen-exprés)
- [Arquitectura y módulos](#arquitectura-y-módulos)
- [Flujo automático PN + barrera + semáforo](#flujo-automático-pn--barrera--semáforo)
- [Requisitos y preparación](#requisitos-y-preparación)
   - [Toolchain esp-hal](#toolchain-esp-hal)
   - [Archivos `config.json` y `secrets/`](#archivos-configjson-y-secrets)
- [Mapeo de relés, selector DPDT y entradas](#mapeo-de-relés-selector-dpdt-y-entradas)
- [Modos de ejecución](#modos-de-ejecución)
   - [Firmware ESP32](#firmware-esp32)
   - [Simulador PC / CLI / Web](#simulador-pc--cli--web)
- [Panel web embebido](#panel-web-embebido)
- [API HTTP](#api-http)
- [Bluetooth y app móvil](#bluetooth-y-app-móvil)
- [MQTT (opcional STA)](#mqtt-opcional-sta)
- [Estructura del proyecto](#estructura-del-proyecto)
- [Personalización](#personalización)
- [Roadmap](#roadmap)
- [Licencia y descargo](#licencia-y-descargo)

---
## Resumen exprés
- Boot como **STA** (credenciales en `secrets/`). Si falla, levanta AP `dtrelaySN` (pass `dtpassword`, IP `192.168.7.1`).
- Sirve **panel HTML**, API REST y CLI MQTT sobre el mismo binario.
- Gestiona 7 relés activos en LOW: PN↑, PN↓, barrera↑, barrera↓ y semáforo verde/rojo/amarillo. Selector DPDT on-on-on con 4 combinaciones (Ambos, Solo PN, Solo Barrera, Falla 1/1 que bloquea la automatización).
- FSM de automatización con fases **Pre-Open → PnDown → BarreraUp → Verde → Pre-Close → Rojo → BarreraDown → PnUp**, respetando cierres forzados y fail-safe en rojo.
- Bluetooth expone comandos JSON (`MotorDrop`, `RelayToggle`, `CycleStart`, `SetScenario`, `RequestClose`, `Get/SetPreClose`).
- Simulador Axum replica el panel en PC para pruebas sin hardware.

---
## Arquitectura y módulos

| Capa | Archivo(s) | Rol |
|------|------------|-----|
| Control de relés | `src/relay.rs` | API común (firmware/sim) + mapas `heapless` |
| Automatización PN/Barrera | `src/web.rs` (`AutomationController`) | FSM asincrónica, fases y temporizadores |
| Panel / API web | `src/web.rs` | Axum + UI bootstrap + auth por header |
| Bluetooth | `src/bluetooth.rs` | Registro de comandos y snapshots para UI |
| Firmware ESP32 (esp-hal) | `src/firmware.rs` | Entrypoint embebido, WiFi AP/STA, HTTP server clásico |
| Simulador PC | `src/pc.rs` | CLI `clap` + servidor web Axum |

> `build.rs` copia `memory.x` al `OUT_DIR` para que `ldproxy` encuentre el linker script correcto del ESP32.

---
## Flujo automático PN + barrera + semáforo

La FSM refleja el diseño Arduino original pero ahora está escrita íntegramente en Rust. Fases:

1. **PreOpen**: semáforo amarillo antes de habilitar la apertura (`pre_open_yellow_ms`).
2. **PnDown**: el PN baja si la combinación DPDT lo habilita.
3. **BarreraUp**: la barrera abatible sube (si aplica).
4. **Verde (max_open)**: ventana abierta (`max_open_ms`). Se puede forzar cierre vía Bluetooth/API (`request_close`).
5. **PreClose**: amarillo configurable previo al cierre (`pre_close_yellow_ms`, editable desde la UI y BLE).
6. **Rojo**: se corta el paso vehicular.
7. **BarreraDown**: la barrera baja si el escenario la incluye.
8. **PnUp** → `Completed` → `Idle`.

> Si el selector DPDT cae en la combinación **1/1** (estado “Fallo”), el sistema fuerza semáforo rojo, detiene cualquier ciclo y marca `scenario_blocked` hasta que vuelva a una combinación válida.

Diagrama temporal (ejemplo):

```
PreOpen   PN↓   Barr↑   Verde(max_open)   PreClose   Rojo   Barr↓   PN↑
   |        |       |          |                |        |      |      |
   2s      3s      4s        15s (máx)        5s       4s     4s     3s
```

`/api/automation/status` expone:
- `phase` / `active` / `last_origin` / `last_error`
- `phase_total_ms`, `phase_elapsed_ms`, `phase_remaining_ms`
- `pre_close_config_ms` (valor editable)
- `timeline` (pn/barrera/semaforo) para graficar la cuenta regresiva.

---
## Requisitos y preparación

- **Rust** ≥ 1.75 + `cargo`.
- Toolchain `esp-hal`: instala el toolchain `esp` con [`espup`](https://github.com/esp-rs/espup) para obtener `ldproxy`, `xtensa-esp32-elf-gcc` y las libs de soporte.
- Exporta el entorno generado por `espup` (p. ej. `source ~/export-esp.sh`).
- Define `LDPROXY_LINKER` si tu `xtensa-esp32-elf-gcc` no está en el PATH (el repo ya lo fija a `/usr/bin/xtensa-esp32-elf-gcc` en `.cargo/config.toml`).
- `node`/`npm` **no** requerido (UI es HTML puro).

### Toolchain esp-hal
1. Instala `espup` y corre `espup install` para descargar el toolchain recomendado.
2. Cada nueva shell debe `source ~/export-esp.sh` (o el script equivalente que muestre `espup`).
3. Verifica que `xtensa-esp32-elf-gcc` exista (lo usa `ldproxy` como linker real).
4. No necesitas ESP-IDF: el firmware usa `esp-hal` puro y `build.rs` ya proporciona `memory.x`.

### Archivos `config.json` y `secrets/`
- `config.json` define relés, web server, automation y roles (se carga en el simulador web Axum).
- `secrets/SSID.txt`, `secrets/WIFI_PASS.txt`, `secrets/MQTT_URL.txt` (una línea cada uno). Si faltan → modo AP.

---
## Mapeo de relés, selector DPDT y entradas

| Relé | GPIO devkit | Rol por defecto | Nota |
|------|-------------|-----------------|------|
| R1 | GPIO4  | `pn_up` | Pulso para elevar el PN |
| R2 | GPIO16 | `pn_down` | Pulso para bajar el PN |
| R3 | GPIO17 | `barrera_up` | Abre la barrera abatible |
| R4 | GPIO18 | `barrera_down` | Cierra la barrera abatible |
| R5 | GPIO19 | `semaforo_verde` | Paso habilitado (ventana verde) |
| R6 | GPIO21 | `semaforo_rojo` | Todo detenido / bloqueo |
| R7 | GPIO22 | `semaforo_amarillo` | Aviso tanto en pre-open como pre-close |
| R8 | GPIO23 | `auxiliar` | Libre para sirena, luz de servicio o futuras funciones |

### Control remoto GE-RCV1

El receptor GE-RCV1 entrega 4 canales (CH1–CH4) que ahora se leen en los GPIO `13, 12, 14, 27` con `pull-down` interno y flanco de subida. Cada canal ejecuta una acción definida en `src/firmware.rs → REMOTE_CHANNEL_BINDINGS`:

```rust
const REMOTE_CHANNEL_BINDINGS: [ChannelBinding; 4] = [
   ChannelBinding {
      name: "CH1",
      gpio_label: "GPIO13",
      action: ButtonAction::Toggle { relay_index: 0 },
   },
   // ...
];
```

- `relay_index` apunta al arreglo de 8 relés (0 = R1, 7 = R8).
- Cambia la acción a `ButtonAction::Pulse { relay_index, duration_ms }` si prefieres un pulso temporizado en lugar de un toggle.
- Si conectas más canales sólo duplica el binding y agrega la entrada correspondiente en `RemoteInput` (usa los GPIO disponibles del ESP32).

Cada vez que llega la señal del control remoto, el firmware registra qué canal se activó y enciende el relé asignado (o invoca el pulso configurado). Puedes ver los logs por `espflash monitor` para verificar el mapeo.

> Nota: para evitar dobles disparos involuntarios, CH1 y CH2 funcionan con interbloqueo. Después de presionar CH1 queda bloqueado hasta que se presione CH2, y viceversa.

- **Comportamiento especial CH1:** además del pulso conjunto sobre los relés 1 y 2, apaga inmediatamente el relé 8 (auxiliar) y al transcurrir 3 s enciende el relé 7 (semáforo amarillo), que permanece encendido hasta que se presione CH2.
- **Comportamiento especial CH2:** al presionarse apaga el relé 7 (semáforo amarillo) y enciende el relé 8 (auxiliar) de inmediato; además, el relé 3 pulsa al instante durante 1 s y, exactamente 3 s después del disparo, el relé 1 se enciende por 1 s.

Selector DPDT on-on-on (Type I): `GPIO34` y `GPIO35` leen los polos A/B. Las combinaciones quedan así:

| A | B | Escenario | Acción |
|---|---|-----------|--------|
| 0 | 0 | Ambos | PN y barrera participan del ciclo |
| 0 | 1 | Solo PN | Sólo mueve el PN (sin barrera) |
| 1 | 0 | Solo Barrera | Sólo mueve la barrera |
| 1 | 1 | Fallo | Semáforo rojo fijo, bloquea la automatización |

Entradas de disparo: `GPIO32` (botón local) y `GPIO33` (receptor Apacom), ambos con `INPUT_PULLUP` y activo en LOW.

---
## Modos de ejecución

### Firmware ESP32
```bash
cargo build --release --features firmware --bin firmware
espflash flash target/xtensa-esp32-espidf/release/firmware
```

#### Diagnóstico rápido (panic + logging serie)
- Activa el perfil minimalista sin red para aislar fallos tempranos: `cargo build --release --no-default-features --features firmware-minimal`.
- Flashea el binario resultante (`target/xtensa-esp32-none-elf/release/relay_esp32`) y abre `espflash monitor` para ver los logs `esp-println`.
- Si ocurre un `panic!`, `esp-backtrace` mostrará el backtrace completo en la consola, lo que ayuda a ubicar el origen antes de volver al firmware completo.

### Simulador PC / CLI / Web
```bash
# CLI interactiva + servidor web Axum en http://127.0.0.1:3000
cargo run --features pc-sim --bin pc

# Ejecutar panel web Axum directamente (usa config.json)
cargo run --bin web
```

---
## Panel web embebido
- Bootstrap 5 + Font Awesome.
- Requiere `X-App-Password` (valor en `config.json → web_server.password`, default `relaypass2025`).
- Nuevos controles: selector DPDT con los 4 estados (incluye modo *Fallo*), indicador de fase, timeline con Pre-Open/Verde/Pre-Close y edición del tiempo **Pre-Cierre** + botón "Solicitar cierre".
- Actualiza estado general cada 6 s y relés bajo demanda.

---
## API HTTP
Todas las rutas bajo `/api` exigen `X-App-Password` cuando `auth_enabled = true`.

| Método | Ruta | Descripción |
|--------|------|-------------|
| GET | `/health` | alive check |
| GET | `/api/relays` | Snapshot de los 7 relés |
| POST | `/api/relay/set` | Cambia estado inmediato `{ id, state:"On"|"Off" }` |
| POST | `/api/motor/drop` | Programa bajadas repetidas `{ id, down_ms, hold_ms?, repeat? }` |
| GET | `/api/automation/status` | Estado completo de la FSM |
| GET | `/api/automation/timing` | Tiempos calculados (pn/barrera/semaforo) |
| POST | `/api/automation/cycle` | Inicia ciclo `{ source, scenario? }` |
| POST | `/api/automation/scenario` | Fuerza escenario actual `{ scenario }` |
| GET/POST | `/api/automation/pre_close` | Lee / actualiza `pre_close_yellow_ms` |
| POST | `/api/automation/request_close` | Solicita el cierre inmediato (pasa a `PreClose`) |
| GET | `/api/bluetooth/status` | Snapshot BLE |
| POST | `/api/bluetooth/command` | Proxy para comandos BLE (ver abajo) |

Respuesta `AutomationStatus`:
```json
{
   "scenario": "ambos",
   "active": true,
   "phase": "verde",
   "phase_total_ms": 15000,
   "phase_remaining_ms": 6200,
   "timeline": {
      "pn_down_ms": 3000,
      "semaforo_verde_ms": 15000,
      "pre_close_yellow_ms": 5000
   },
   "pre_close_config_ms": 5000
}
```

---
## Bluetooth y app móvil

### Perfiles temporizados por relé

La app móvil edita una configuración global con dos piezas:

```json
{
   "relays": [
      { "relay_id": 1, "on_ms": 1500 },
      { "relay_id": 2, "on_ms": 2000 },
      { "relay_id": 3, "on_ms": 1000 },
      { "relay_id": 4, "on_ms": 500 }
   ],
   "sequence_delay_ms": 750
}
```

- Cada `relay_id` define cuánto tiempo permanecerá encendido al recibir un comando (BLE, HTTP o el control físico GE‑RCV1). Si no existe un perfil se usa el valor por defecto (3 s).
- `sequence_delay_ms` es el retardo entre pasos consecutivos al ejecutar una secuencia 1→4.
- La app edita estos valores con `set_relay_timings`; los botones siguen mandando acciones simples (`relay_toggle`, `run_relay_sequence`). El firmware consulta este perfil antes de ejecutar cualquier pulso, así que “lo viejo” sigue funcionando pero ahora respeta los tiempos configurables.

### Endpoints expuestos

| Método | Ruta | Descripción |
|--------|------|-------------|
| `GET` | `/api/bluetooth/status` | Snapshot del stack BLE (`BluetoothStatusSnapshot`). |
| `POST` | `/api/bluetooth/command` | Encola/ejecuta un `BluetoothCommand` igual que si viniera desde la app BLE. |

> Ambas rutas respetan la cabecera `X-App-Password` cuando `web_server.auth_enabled = true`.

#### `GET /api/bluetooth/status`

Respuesta:

```json
{
   "enabled": true,
   "advertising": true,
   "connected_devices": [
      { "name": "Pixel 8", "rssi": -42 }
   ],
   "last_command": {
      "origin": "Pixel 8",
      "action": { "action": "set_pre_close", "millis": 4500 }
   }
}
```

#### `POST /api/bluetooth/command`

Cuerpo esperado (`BluetoothCommand`):

```json
{
   "origin": "Pixel 8",
   "action": { "action": "relay_toggle", "relay_id": 1, "state": "on" }
}
```

- `origin` es opcional (`String` ≤ 32 chars) pero ayuda a identificar quién envió el comando y se usa para poblar `connected_devices`.
- El campo `action` es un objeto etiquetado por `action` (`snake_case`).

Respuesta (`BluetoothCommandResult`):

```json
{
   "status": {
      "enabled": true,
      "advertising": true,
      "connected_devices": [ { "name": "Pixel 8", "rssi": -44 } ],
      "last_command": { ... }
   },
   "pre_close_ms": 4500
}
```

`pre_close_ms` sólo aparece cuando el comando consultó o actualizó ese parámetro (`set_pre_close` / `get_pre_close`).

### Acciones disponibles (`BluetoothAction`)

| Acción | Payload | Uso típico |
|--------|---------|-----------|
| `motor_drop` | `{ relay_id, down_ms, hold_ms?, repeat? }` | Jog remoto de motores. `down_ms/hold_ms` se normalizan contra `config.json → jogging`. |
| `relay_toggle` | `{ relay_id, state:"On"|"Off" }` | Fuerza un relé específico. ON se convierte automáticamente en un pulso del tiempo configurado; OFF apaga inmediatamente. |
| `cycle_start` | `{ scenario? }` | Dispara el ciclo completo PN + barrera; `scenario` (opcional) puede ser `ambos`, `solo_pn`, `solo_barrera` o `fallo`. |
| `set_scenario` | `{ scenario }` | Actualiza el estado lógico del selector DPDT. |
| `request_close` | `{}` | Hace que la FSM salte a `PreClose` como si se presionara el botón físico. |
| `set_pre_close` | `{ millis }` | Cambia el amarillo previo al cierre (0.5 s–60 s típicamente). |
| `get_pre_close` | `{}` | Devuelve el snapshot sin modificar nada. |
| `set_relay_timings` | `{ relays:[{ relay_id, on_ms }...], sequence_delay_ms? }` | Actualiza los perfiles temporizados y (opcionalmente) el delay global entre relés. |
| `get_relay_timings` | `{}` | Obtiene el snapshot completo de perfiles para poblar la UI. |
| `run_relay_sequence` | `{ relays? }` | Ejecuta una secuencia secuencial usando los tiempos configurados; si `relays` viene vacío se usa `[1,2,3,4]`. |

> Cualquier payload inválido (ej. `relay_id` fuera de `1..=8`) provoca `400 BAD_REQUEST`.

### Consumir las APIs desde la app

Ejemplos rápidos con `curl` (recuerda añadir `-H "X-App-Password: …"` si aplica):

```bash
# Toggle del relé 3 a ON
curl -X POST http://esp32.local/api/bluetooth/command \
   -H 'Content-Type: application/json' \
   -d '{"origin":"app","action":{"action":"relay_toggle","relay_id":3,"state":"on"}}'

# Ajustar PreClose a 6 segundos
curl -X POST http://esp32.local/api/bluetooth/command \
   -H 'Content-Type: application/json' \
   -d '{"action":{"action":"set_pre_close","millis":6000}}'

# Guardar perfiles 1→4 y delay global
curl -X POST http://esp32.local/api/bluetooth/command \
   -H 'Content-Type: application/json' \
   -d '{"action":{"action":"set_relay_timings","relays":[{"relay_id":1,"on_ms":1500},{"relay_id":2,"on_ms":2000},{"relay_id":3,"on_ms":1000},{"relay_id":4,"on_ms":500}],"sequence_delay_ms":750}}'

# Ejecutar secuencia usando los tiempos configurados
curl -X POST http://esp32.local/api/bluetooth/command \
   -H 'Content-Type: application/json' \
   -d '{"action":{"action":"run_relay_sequence","relays":[1,2,3,4]}}'

# Leer snapshot BLE (para UI)
curl http://esp32.local/api/bluetooth/status
```

Internamente el servicio BLE registra cada comando (`BluetoothService::record_command`) para que el panel muestre el último remitente y, cuando se ejecute sobre el ESP32 con BLE real, la app móvil pueda reutilizar exactamente el mismo contrato JSON sobre GATT o HTTP según convenga.

> ⚠️ **BLE desactivado por defecto:** el firmware actual mantiene el controlador BLE apagado para evitar resets esporádicos en algunas revisiones del ESP32. Si necesitas volver a emitir anuncios, recompila exportando `RELAY_ENABLE_BLE=1` (por ejemplo `RELAY_ENABLE_BLE=1 cargo espflash flash …`).

---
## MQTT (opcional STA)
- Suscribe `home/relay/<id>/set` y acepta `{ "state":"on", "duration_ms": 5000 }`.
- Publicación de estado pendiente (hook disponible en `net.rs`).
- Sólo se habilita cuando el ESP32 opera como STA.

---
## Estructura del proyecto

```
├── Cargo.toml
├── build.rs
├── config.json
├── src/
│   ├── web.rs        # Panel Axum + FSM + APIs
│   ├── bluetooth.rs  # BLE proxy
│   ├── firmware.rs   # Binario embebido
│   ├── pc.rs         # Simulador CLI + web
│   ├── relay.rs      # Abstracción HW
│   ├── config.rs     # Modelos y carga de config
│   └── proto/        # Clientes HTTP/MQTT/Modbus
└── arduino/pn_barrera/README.md  # Diseño original de referencia
```

---
## Personalización
- **GPIO y roles**: edita `config.json → automation.roles` o recompila `firmware.rs` con tus `Output::new()`.
- **Activos en HIGH**: cambia `automation.relay_active_low` a `false`.
- **Timings**: `config.json → automation` (incluye `pre_open_yellow_ms`, `max_open_ms`, `pre_close_yellow_ms`).
- **Auth panel**: `web_server.auth_enabled` + `web_server.password`.
- **MQTT/SSID**: archivos en `secrets/`.

---
## Roadmap
- [ ] Persistencia de `pre_close_ms` en NVS/Bluetooth Preferences.
- [ ] Streaming SSE/WebSocket para eventos tiempo real.
- [ ] Tests de integración para el simulador PC.
- [ ] TLS / autenticación mutual para MQTT.
- [ ] Separar tareas FreeRTOS para reducir watchdog en firmware real.

---
## Licencia y descargo
Dual MIT/Apache-2.0 (elige la que prefieras). Revisa `LICENSE-MIT` y `LICENSE-APACHE`.

> Proyecto educativo. No se garantiza robustez para entornos críticos. Verifica aislamiento eléctrico y límites de corriente antes de conectar a hardware real.
