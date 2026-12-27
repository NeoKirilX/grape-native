# `grape-native` — Семейство компиляторов GrapeLang (`.manda`) → Native (`Windows` / `Linux` / `ESP32`)

[![Target Language: GrapeLang](https://img.shields.io/badge/Target-GrapeLang-722F37?style=for-the-badge&logoColor=white)](https://github.com/GrapeS-T/GrapeLang)
[![Compiler Language: Rust](https://img.shields.io/badge/Compiler-Rust-DEA584?style=for-the-badge&logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![UI: Material 3 Expressive](https://img.shields.io/badge/UI-Material%203%20Expressive-6750A4?style=for-the-badge)](https://m3.material.io/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

Набор самостоятельных компиляторов на **чистом Rust** (**0 внешних зависимостей, 0 GCC/MSVC/LLVM/ESP-IDF/линкеров**) с единым **Material 3 Expressive GUI** и полноценным **CLI-режимом**: запускаешь без аргументов (или `--gui-tool`) — открывается окно GUI; передаёшь аргументы (`build`, `run`, `check`, `chips`, …) — работает как строгий CLI.

## Ветки репозитория — что, куда и чем компилируется

| Ветка | Компилятор | Целевая платформа | Что генерит | Бэкенды |
| :--- | :--- | :--- | :--- | :--- |
| **[`windows`](https://github.com/NeoKirilX/grape-native/tree/windows)** | **`grape-win`** | Windows `.exe` (zero-CRT) | `PE32+` / `PE32` | **`x86-64`**, **`x86-32`** (`KERNEL32`, `USER32`, `GDI32`, `WINMM`) |
| **[`linux`](https://github.com/NeoKirilX/grape-native/tree/linux)** | **`grape-linux`** | Static Linux binary (zero-libc) | `ELF64` (`ET_EXEC`) | **`x86-64`**, **`AArch64` (`ARM64`)** (прямые Linux syscall'ы) |
| **[`esp32`](https://github.com/NeoKirilX/grape-native/tree/esp32)** | **`grape-esp32`** | Прошивки для **всех 14 ESP32** | `.bin` (SHA-256) + `.elf` (`ELF32`) | **Xtensa LX6/LX7** (`esp32`, `esp32s2`, **`esp32s3`**) + **RISC-V RV32IM** (`c3`, `c2`, `c6`, `h2`, `p4`, `c61`, `c5`, `h21`, `h4`, `e22`, `s31`) |
| **[`main`](https://github.com/NeoKirilX/grape-native/tree/main)** | — | Обзор + CI сборки всех веток | — | GitHub Actions: Windows (`x64`/`x86`/`arm64`) + Linux `musl` + `.AppImage` |

## Material 3 Expressive GUI (во всех 3 компиляторах)

- **0 внешних UI-библиотек** — собственный SDF-рендерер скруглённых карточек, пилюль-чипов, tonal elevation палитрой (**Dark / Light** переключение прямо в шапке) и квадратно-скруглённой FAB-кнопкой **`BUILD`**.
- На **Windows** — нативное окно Win32 (`StretchDIBits`, `GetOpenFileNameW`, **Drag & Drop** `.manda` файлов).
- На **Linux** — прямой **raw X11 Unix-socket** клиент (без `libX11.so`), работает в статическом `musl` бинарнике и **`.AppImage`** на **Ubuntu, Debian, Fedora, Arch, Mint, openSUSE, EndeavourOS** (X11 и XWayland).

## Портативные сборки (Linux & Windows)

- **Linux:** собирается в статический **`musl`** бинарник и **`.AppImage`** (`x86_64` и `aarch64`) — работает на всех популярных дистрибутивах без установки библиотек.
- **Windows:** `x64` (`PE32+`), `x86` (`PE32`, работает и на 32-бит, и на 64-бит Windows) и `ARM64`.
- **ESP32-S3 и все 14 ESP32:** прошиваются напрямую через `esptool --chip esp32s3 write-flash 0x10000 firmware.bin`.

## Быстрый старт (CLI)

```bash
# Windows branch (grape-win):
grape-win build examples/hello.manda -o hello-x64.exe --arch x64 -v
grape-win build examples/hello.manda -o hello-x86.exe --arch x86 -v
grape-win run   examples/fibonacci.manda

# Linux branch (grape-linux):
grape-linux build examples/hello.manda -o hello-x64 --arch x64 -v
grape-linux build examples/hello.manda -o hello-arm64 --arch arm64 -v

# ESP32 branch (grape-esp32 — все 14 чипов, включая ESP32-S3!):
grape-esp32 chips
grape-esp32 build examples/blink.manda -o blink_s3.bin --elf blink_s3.elf --chip esp32s3 -v
grape-esp32 build examples/blink.manda -o blink_c3.bin --elf blink_c3.elf --chip esp32c3 -v
```

*(Запуск любого из трёх бинарников **без аргументов** или с **`--gui-tool`** откроет окно Material 3 Expressive GUI.)*

## Лицензия
[**MIT**](LICENSE) — `Copyright (c) 2026 NeoKirilX`.
