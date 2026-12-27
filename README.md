# `grape-win` — Компилятор GrapeLang (`.manda`) → Windows `PE32+` / `PE32` (`.exe`)

[![Branch: windows](https://img.shields.io/badge/Branch-windows-6750A4?style=for-the-badge)](https://github.com/NeoKirilX/grape-native/tree/windows)
[![UI: Material 3 Expressive](https://img.shields.io/badge/UI-Material%203%20Expressive-D0BCFF?style=for-the-badge)](https://m3.material.io/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

Прямой компилятор **GrapeLang (`GL-26`, `.manda`) → Windows `.exe` (`x86-64` & `x86-32`)** на чистом Rust (**0 внешних крейтов, 0 GCC/MSVC/LLVM/линкера**):

- **`x64` (`PE32+`)** — Win64 ABI, zero-CRT, multi-DLL (`KERNEL32`, `USER32`, `GDI32`, `WINMM` `waveOut`).
- **`x86` (`PE32`)** — `cdecl`/`stdcall`, работает на **32-бит** и **64-бит (WOW64)** Windows.
- **Material 3 Expressive GUI + CLI:**
  - Без аргументов (или `--gui-tool`) открывает окно **Material 3 Expressive** (Dark/Light тема, Drag & Drop `.manda`, `BROWSE`, переключатель `x64`/`x86` и `GUI`, кнопки `BUILD` / `CHECK` / `RUN`).
  - С аргументами работает на 100% как обычный CLI (`build`, `run`, `check`, `--arch x64|x86`, `--gui`).

## Использование

```powershell
# Material 3 Expressive GUI:
.\grape-win.exe

# CLI:
.\grape-win.exe build examples\hello.manda -o hello-x64.exe --arch x64 -v
.\grape-win.exe build examples\hello.manda -o hello-x86.exe --arch x86 -v
.\grape-win.exe run   examples\fibonacci.manda --arch x64
.\grape-win.exe check examples\hello.manda
```

## Лицензия
MIT — `Copyright (c) 2026 NeoKirilX`.
