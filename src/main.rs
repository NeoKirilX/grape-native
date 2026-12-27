mod ast;
mod codegen;
mod codegen_xtensa;
mod esp_image;
mod lexer;
mod m3_gui;
mod m3_platform;
mod parser;
mod rv32;
mod xtensa;

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use codegen::{BuildArtifacts, Codegen};
use codegen_xtensa::XtensaCodegen;
use esp_image::{Arch, Chip, ChipSpec, ALL_CHIPS};
use lexer::tokenize;
use m3_gui::{GuiApp, TargetChip};
use parser::Parser;

fn print_chips() {
    println!("All 14 Espressif ESP32 chips (esptool v5.7.0 registry) — ALL 14 SUPPORTED:");
    println!(
        "{:<10} {:>3}  {:<10} {:<10} {:<10} {}",
        "CLI", "ID", "NAME", "IRAM", "DRAM", "BACKEND / STATUS"
    );
    println!("{}", "-".repeat(92));
    for c in ALL_CHIPS {
        let s = c.spec();
        println!(
            "{:<10} {:>3}  {:<10} 0x{:08X} 0x{:08X} {}",
            s.cli_name, s.chip_id, s.name, s.iram_base, s.dram_base, s.status
        );
    }
}

fn usage() -> ! {
    eprintln!(
        "grape-esp32 0.3.0 — GrapeLang (.manda) -> ALL 14 ESP32 Chips (RV32IM + Xtensa LX6/LX7)\n\
         Zero external dependencies, zero GCC/LLVM/ESP-IDF required.\n\
         Launch with no arguments (or --gui-tool) for the Material 3 Expressive GUI.\n\n\
         CLI Usage:\n  \
           grape-esp32 build <input.manda> [-o <out.bin>] [--elf <out.elf>] [--chip <target>] [--verbose]\n  \
           grape-esp32 check <input.manda>\n  \
           grape-esp32 chips\n  \
           grape-esp32 --gui-tool\n\n\
         Xtensa targets (LX6/LX7 CALL0):\n  \
           esp32, esp32s2, esp32s3\n\
         RISC-V targets (RV32IM):\n  \
           esp32c3, esp32c2 (esp8684), esp32c6, esp32h2, esp32p4,\n  \
           esp32c61, esp32c5, esp32h21, esp32h4, esp32e22, esp32s31"
    );
    std::process::exit(1);
}

fn compile_source(src: &str, spec: &ChipSpec) -> Result<BuildArtifacts, String> {
    let tokens = tokenize(src).map_err(|e| format!("lexer error: {}", e))?;
    let mut parser = Parser::new(tokens);
    let prog = parser
        .parse_program()
        .map_err(|e| format!("parser error: {}", e))?;
    match spec.arch {
        Arch::Rv32im => Codegen::compile(&prog, spec).map_err(|e| format!("codegen error: {}", e)),
        Arch::XtensaLx6 | Arch::XtensaLx7 => {
            XtensaCodegen::compile(&prog, spec).map_err(|e| format!("xtensa codegen error: {}", e))
        }
    }
}

fn launch_gui() {
    let targets: Vec<TargetChip> = ALL_CHIPS
        .iter()
        .map(|c| {
            let s = c.spec();
            TargetChip {
                id: s.cli_name.to_string(),
                label: s.name.replace("ESP32-", "").replace("ESP32", "ESP32"),
                group: if s.arch == Arch::Rv32im {
                    "primary"
                } else {
                    "alt"
                },
            }
        })
        .collect();
    // Default to ESP32-S3 (index 2) — highlighted in Expressive tertiary container
    let default_idx = ALL_CHIPS
        .iter()
        .position(|c| *c == Chip::Esp32S3)
        .unwrap_or(0);
    let default_in = "examples/blink.manda";
    let default_out = "blink_esp32s3.bin";

    let app = GuiApp::new(
        "grape-esp32",
        "GrapeLang (.manda) -> 14 ESP32 Chips (RV32IM + Xtensa LX6/LX7)",
        "14 CHIPS",
        targets,
        default_idx,
        default_in,
        default_out,
        Some("ELF"),
        false,
    );

    let res = m3_platform::run_gui(app, |app, act| {
        if act == "input_changed" || act.starts_with("target_changed:") {
            let p = PathBuf::from(&app.input_path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("firmware");
            app.output_path = format!("{}_{}.bin", stem, app.current_target_id());
            return;
        }
        if act == "check" {
            let t0 = Instant::now();
            match fs::read_to_string(&app.input_path) {
                Ok(src) => match tokenize(&src).and_then(|t| Parser::new(t).parse_program()) {
                    Ok(prog) => app.log_result(
                        true,
                        &format!("CHECK OK ({:.1}ms)", t0.elapsed().as_secs_f64() * 1000.0),
                        vec![
                            format!("Source valid: {}", app.input_path),
                            format!("Functions: {}   Globals: {}", prog.functions.len(), prog.globals.len()),
                        ],
                    ),
                    Err(e) => app.log_result(false, "CHECK ERROR", vec![e]),
                },
                Err(e) => app.log_result(false, "READ ERROR", vec![format!("{}", e)]),
            }
            return;
        }
        if act == "build" {
            let t0 = Instant::now();
            let chip = match Chip::parse(app.current_target_id()) {
                Some(c) => c,
                None => return,
            };
            let spec = chip.spec();
            let src = match fs::read_to_string(&app.input_path) {
                Ok(s) => s,
                Err(e) => {
                    app.log_result(false, "READ ERROR", vec![format!("{}: {}", app.input_path, e)]);
                    return;
                }
            };
            match compile_source(&src, &spec) {
                Ok(art) => {
                    if let Err(e) = fs::write(&app.output_path, &art.bin) {
                        app.log_result(false, "WRITE ERROR", vec![format!("{}", e)]);
                        return;
                    }
                    let mut lines = vec![
                        format!("Built: {} ({} bytes)", app.output_path, art.bin.len()),
                        format!("Target: {} (chip_id={}, {})", spec.name, spec.chip_id, spec.status),
                        format!(
                            "entry=0x{:08X}  .text=0x{:08X} ({}B)  .data=0x{:08X} ({}B)",
                            art.entry_addr, art.text_addr, art.text_bytes, art.data_addr, art.data_bytes
                        ),
                    ];
                    if app.opt_enabled {
                        let elf_path = PathBuf::from(&app.output_path).with_extension("elf");
                        let _ = fs::write(&elf_path, &art.elf);
                        lines.push(format!("ELF32: {} ({} bytes)", elf_path.display(), art.elf.len()));
                    }
                    lines.push(format!(
                        "Flash: esptool --chip {} write-flash 0x10000 {}",
                        spec.cli_name, app.output_path
                    ));
                    app.log_result(
                        true,
                        &format!("OK {}B ({:.1}ms)", art.bin.len(), t0.elapsed().as_secs_f64() * 1000.0),
                        lines,
                    );
                }
                Err(e) => app.log_result(false, "BUILD ERROR", vec![e]),
            }
        }
    });

    if let Err(e) = res {
        eprintln!("GUI error: {}", e);
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 || (args.len() == 2 && args[1] == "--gui-tool") {
        launch_gui();
        return;
    }
    if matches!(args[1].as_str(), "-h" | "--help" | "help") {
        usage();
    }
    if matches!(args[1].as_str(), "chips" | "list-chips" | "--list-chips") {
        print_chips();
        return;
    }
    if args.len() < 3 {
        usage();
    }

    let cmd = args[1].as_str();
    let input_path = PathBuf::from(&args[2]);
    let mut out_bin: Option<PathBuf> = None;
    let mut out_elf: Option<PathBuf> = None;
    let mut chip = Chip::Esp32C3;
    let mut verbose = false;

    let mut i = 3usize;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing path after {}", args[i]);
                    std::process::exit(1);
                }
                out_bin = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--elf" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing path after --elf");
                    std::process::exit(1);
                }
                out_elf = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--chip" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing chip after --chip");
                    std::process::exit(1);
                }
                chip = match Chip::parse(&args[i + 1]) {
                    Some(c) => c,
                    None => {
                        eprintln!(
                            "error: unknown chip '{}' (run `grape-esp32 chips` to list all 14 ESP32 targets)",
                            args[i + 1]
                        );
                        std::process::exit(1);
                    }
                };
                i += 2;
            }
            "-v" | "--verbose" => {
                verbose = true;
                i += 1;
            }
            other => {
                eprintln!("error: unknown flag '{}'", other);
                std::process::exit(1);
            }
        }
    }

    let src = match fs::read_to_string(&input_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read '{}': {}", input_path.display(), e);
            std::process::exit(1);
        }
    };

    let t0 = Instant::now();
    if cmd == "check" {
        let tokens = match tokenize(&src) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("lexer error: {}", e);
                std::process::exit(1);
            }
        };
        let mut parser = Parser::new(tokens);
        let prog = match parser.parse_program() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("parser error: {}", e);
                std::process::exit(1);
            }
        };
        println!(
            "OK: {} ({} fn, {} global, {:.2} ms)",
            input_path.display(),
            prog.functions.len(),
            prog.globals.len(),
            t0.elapsed().as_secs_f64() * 1000.0
        );
        return;
    }

    if cmd != "build" {
        eprintln!("error: unknown command '{}'", cmd);
        usage();
    }

    let spec = chip.spec();
    let arch_lbl = match spec.arch {
        Arch::Rv32im => "RV32IM",
        Arch::XtensaLx6 => "Xtensa LX6",
        Arch::XtensaLx7 => "Xtensa LX7",
    };

    let art = match compile_source(&src, &spec) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    };

    let bin_path = out_bin.unwrap_or_else(|| input_path.with_extension("bin"));
    if let Err(e) = fs::write(&bin_path, &art.bin) {
        eprintln!("error: cannot write '{}': {}", bin_path.display(), e);
        std::process::exit(1);
    }
    if let Some(ref elf_path) = out_elf {
        if let Err(e) = fs::write(elf_path, &art.elf) {
            eprintln!("error: cannot write '{}': {}", elf_path.display(), e);
            std::process::exit(1);
        }
    }

    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Built {} ({} bytes, {} chip_id={}, {}, SHA-256) in {:.2} ms",
        bin_path.display(),
        art.bin.len(),
        spec.name,
        spec.chip_id,
        arch_lbl,
        ms
    );
    if let Some(ref elf_path) = out_elf {
        println!("  ELF32: {} ({} bytes)", elf_path.display(), art.elf.len());
    }
    if verbose {
        println!(
            "  entry=0x{:08X}  .text=0x{:08X} ({}B)  .data=0x{:08X} ({}B)  fns={}  globals={}",
            art.entry_addr,
            art.text_addr,
            art.text_bytes,
            art.data_addr,
            art.data_bytes,
            art.functions,
            art.globals
        );
    }
}
