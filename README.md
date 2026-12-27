# `grape-linux` — Компилятор GrapeLang (`.manda`) → Static Linux `ELF64` (`x86-64` & `AArch64`)

[![Branch: linux](https://img.shields.io/badge/Branch-linux-6750A4?style=for-the-badge)](https://github.com/NeoKirilX/grape-native/tree/linux)
[![UI: Material 3 Expressive](https://img.shields.io/badge/UI-Material%203%20Expressive-D0BCFF?style=for-the-badge)](https://m3.material.io/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

Прямой компилятор **GrapeLang (`GL-26`, `.manda`) → статический Linux `ELF64`** на чистом Rust (**0 внешних крейтов, 0 libc, 0 GCC/LLVM/ld**):

- **Два бэкенда на прямых Linux syscall'ах:**
  - **`x86-64` (`EM_X86_64 = 62`)** — `write`, `exit`, `nanosleep`, `getpid`, `clock_gettime`.
  - **`AArch64 / ARM64` (`EM_AARCH64 = 183`)** — `svc #0` с ARM64-номерами сисколов.
- **Портативный по всем популярным дистрибутивам** — готовый статический `musl` бинарник и **`.AppImage`** запускаются на **Ubuntu, Debian, Fedora, Arch, Mint, openSUSE, EndeavourOS, Alpine** без зависимостей.
- **Material 3 Expressive GUI + CLI:**
  - Без аргументов (или `--gui-tool`) открывает окно **Material 3 Expressive** (на Windows через Win32, на Linux через чистый **raw X11 Unix-socket** без `libX11.so`).
  - С аргументами работает на 100% как обычный CLI (`build`, `check`, `--arch x64|arm64`, `-o`).

## Использование

```bash
# CLI (x86-64 и ARM64):
./grape-linux build examples/hello.manda -o hello-x64 --arch x64 -v
./grape-linux build examples/hello.manda -o hello-arm64 --arch arm64 -v
./grape-linux check examples/fibonacci.manda

# Portable AppImage:
chmod +x grape-linux-x86_64.AppImage
./grape-linux-x86_64.AppImage                    # откроет Material 3 Expressive GUI
./grape-linux-x86_64.AppImage build app.manda -o app --arch x64
```

## Лицензия
MIT — `Copyright (c) 2026 NeoKirilX`.
