# Control PN + Barrera + Semáforo (ESP32 + 7 relés)

Este firmware Arduino implementa el objetivo actual del proyecto:

- **MCU**: ESP32 con módulo de 7 relés activos en LOW.
- **Actuadores**: PN subir/bajar, barrera subir/bajar, semáforo rojo/amarillo/verde.
- **Entradas**: selector On-On-On (MODE_A/MODE_B), botón de abrir, botón de cerrar/emergencia.
- **Máquina de estados**: `ST_CERRADO → ST_PRE_ABRIR_AMARILLO → ST_ABIERTO → ST_PRE_CERRAR_AMARILLO → ST_CERRADO`, más `ST_FALLO`.
- **Tiempos**:
  - `T_AMARILLO_APERTURA` (amarillo antes de abrir).
  - `T_PASO_MAX` (máximo tiempo abierto).
  - `tiempoPreCierreMs` (amarillo antes de cerrar), configurable vía Bluetooth.
- **BluetoothSerial (SPP)** con comandos de texto `GET TPREC` / `SET TPREC <ms>` para leer/escribir el tiempo previo al cierre. El valor se guarda en `Preferences` (NVS) bajo la clave `tprec`.

> Copia `pn_barrera.ino` al Arduino IDE o PlatformIO, ajusta los pines si es necesario y flashea el ESP32. Empareja el dispositivo `ACCESO_PN_BARRERA` desde la app móvil para modificar el tiempo de pre-cierre.
