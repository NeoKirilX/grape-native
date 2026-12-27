# `grape-esp32` — Компилятор GrapeLang (`.manda`) → ALL 14 ESP32 Chips (`Xtensa LX6/LX7` + `RISC-V RV32IM`)

[![Branch: esp32](https://img.shields.io/badge/Branch-esp32-6750A4?style=for-the-badge)](https://github.com/NeoKirilX/grape-native/tree/esp32)
[![UI: Material 3 Expressive](https://img.shields.io/badge/UI-Material%203%20Expressive-D0BCFF?style=for-the-badge)](https://m3.material.io/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

Прямой компилятор **GrapeLang (`GL-26`, `.manda`) → bare-metal прошивка ESP32 (`.bin` + `.elf`)** на чистом Rust (**0 внешних крейтов, 0 GCC/LLVM/ESP-IDF**):

- Поддерживает **все 14 существующих чипов ESP32** из реестра **`esptool v5.7.0`** (**3 Xtensa** + **11 RISC-V**).
- Генерирует готовый образ с **ESP32 header + extended header (`chip_id`) + сегментами IRAM/DRAM + XOR checksum + SHA-256 (FIPS 180-4)** и **ELF32** (`EM_XTENSA = 94` / `EM_RISCV = 243`).
- **Dual-mode Material 3 Expressive GUI + CLI:**
  - Без аргументов (или `--gui-tool`) — окно **Material 3 Expressive** (чипы всех 14 ESP32, `ESP32-S3` выбран по умолчанию, Light/Dark тема, Drag & Drop, опция `--elf`).
  - С аргументами — полноценный CLI (`build`, `check`, `chips`, `--chip`, `--elf`, `-o`).

## Все 14 поддерживаемых чипов (`esptool v5.7.0`)

| `--chip` | `chip_id` | Архитектура | IRAM | DRAM | Статус |
| :--- | :---: | :---: | :---: | :---: | :--- |
| `esp32` | `0` | **Xtensa LX6** | `0x40080000` | `0x3FFB0000` | `CALL0` + UART0 / GPIO / WDT |
| `esp32s2` | `2` | **Xtensa LX7** | `0x40020000` | `0x3FFB0000` | `CALL0` + UART0 / GPIO / WDT |
| `esp32s3` | `9` | **Xtensa LX7** | `0x40370000` | `0x3FC88000` | `CALL0` + UART0 / GPIO / WDT |
| `esp32c3` *(default CLI)* | `5` | **RV32IM** | `0x40380000` | `0x3FC80000` | UART0 / GPIO / IO_MUX / WDT |
| `esp32c2` (`esp8684`) | `12` | **RV32IM** | `0x40380000` | `0x3FCA0000` | UART0 / GPIO / IO_MUX / WDT |
| `esp32c6` | `13` | **RV32IM** | `0x40800000` | `0x40800000` | UART0 / GPIO / TIMG0 |
| `esp32h2` | `16` | **RV32IM** | `0x40800000` | `0x40800000` | UART0 / GPIO / TIMG0 |
| `esp32p4` | `18` | **RV32IM** | `0x4FF00000` | `0x4FF00000` | Образ + `mmio_read` / `mmio_write` |
| `esp32c61` | `20` | **RV32IM** | `0x40800000` | `0x40800000` | Образ + `mmio_read` / `mmio_write` |
| `esp32c5` | `23` | **RV32IM** | `0x40800000` | `0x40800000` | Образ + `mmio_read` / `mmio_write` |
| `esp32h21` | `25` | **RV32IM** | `0x40800000` | `0x40800000` | Образ + `mmio_read` / `mmio_write` |
| `esp32h4` | `28` | **RV32IM** | `0x40810000` | `0x40810000` | Образ + `mmio_read` / `mmio_write` |
| `esp32e22` | `31` | **RV32IM** | `0x31000000` | `0x31000000` | Образ + `mmio_read` / `mmio_write` (Wi-Fi 6E RCP) |
| `esp32s31` | `32` | **RV32IM** | `0x2F000000` | `0x2F000000` | Образ + `mmio_read` / `mmio_write` |

## Использование

```powershell
# GUI Material 3 Expressive:
.\grape-esp32.exe

# Сборка под ESP32-S3 (Xtensa LX7):
.\grape-esp32.exe build examples\blink.manda -o blink_s3.bin --elf blink_s3.elf --chip esp32s3 -v
esptool image-info blink_s3.bin

# Сборка под ESP32-C3 (RISC-V RV32IM):
.\grape-esp32.exe build examples\blink.manda -o blink_c3.bin --chip esp32c3 -v

# Список всех 14 чипов:
.\grape-esp32.exe chips
```

## Лицензия
MIT — `Copyright (c) 2026 NeoKirilX`.
