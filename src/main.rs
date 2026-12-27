mod ast;
mod audio;
mod codegen;
mod codegen32;
mod lexer;
mod m3_gui;
mod m3_platform;
mod parser;
mod pe;
mod x64;
mod x86;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use codegen::Codegen;
use codegen32::Codegen32;
use lexer::tokenize;
use m3_gui::{GuiApp, TargetChip};
use parser::Parser;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetArch {
    X64,
    X86,
}

fn host_is_64() -> bool {
    cfg!(target_pointer_width = "64")
}

fn parse_arch(s: &str) -> Option<TargetArch> {
    match s.to_ascii_lowercase().as_str() {
        "x64" | "x86_64" | "x86-64" | "amd64" | "win64" | "64" => Some(TargetArch::X64),
        "x86" | "x86_32" | "x86-32" | "i686" | "i386" | "win32" | "32" => Some(TargetArch::X86),
        _ => None,
    }
}

fn compile_source(
    src: &str,
    arch: TargetArch,
    gui: bool,
) -> Result<(Vec<u8>, codegen::CompileStats, &'static str), String> {
    let tokens = tokenize(src).map_err(|e| format!("lexer error: {}", e))?;
    let mut parser = Parser::new(tokens);
    let prog = parser
        .parse_program()
        .map_err(|e| format!("parser error: {}", e))?;
    match arch {
        TargetArch::X64 => Codegen::compile(&prog, gui)
            .map(|(b, s)| (b, s, "PE32+ x86-64"))
            .map_err(|e| format!("codegen error: {}", e)),
        TargetArch::X86 => Codegen32::compile(&prog, gui)
            .map(|(b, s)| (b, s, "PE32 x86-32"))
            .map_err(|e| format!("codegen error: {}", e)),
    }
}

fn launch_gui() {
    let mut targets = Vec::new();
    if host_is_64() {
        targets.push(TargetChip {
            id: "x64".to_string(),
            label: "x86-64 (PE32+)".to_string(),
            group: "primary",
        });
    }
    targets.push(TargetChip {
        id: "x86".to_string(),
        label: "x86-32 (PE32)".to_string(),
        group: "alt",
    });

    let app = GuiApp::new(
        "grape-win",
        "GrapeLang (.manda) -> Native Windows PE32+ / PE32 (.exe)",
        if host_is_64() { "x64 | x86" } else { "x86" },
        targets,
        0,
        "examples/hello.manda",
        "hello.exe",
        Some("GUI"),
        cfg!(windows),
    );

    let res = m3_platform::run_gui(app, |app, act| {
        if act == "input_changed" || act.starts_with("target_changed:") {
            let p = PathBuf::from(&app.input_path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("app");
            app.output_path = format!("{}-{}.exe", stem, app.current_target_id());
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
        if act == "build" || act == "run" {
            let t0 = Instant::now();
            let arch = parse_arch(app.current_target_id()).unwrap_or(TargetArch::X86);
            let src = match fs::read_to_string(&app.input_path) {
                Ok(s) => s,
                Err(e) => {
                    app.log_result(false, "READ ERROR", vec![format!("{}: {}", app.input_path, e)]);
                    return;
                }
            };
            match compile_source(&src, arch, app.opt_enabled) {
                Ok((bytes, stats, label)) => {
                    if let Err(e) = fs::write(&app.output_path, &bytes) {
                        app.log_result(false, "WRITE ERROR", vec![format!("{}", e)]);
                        return;
                    }
                    let mut lines = vec![
                        format!("Built: {} ({} bytes, {}, zero-CRT)", app.output_path, bytes.len(), label),
                        format!(
                            ".text={}B  .rdata={}B  .data={}B  fns={}  globals={}",
                            stats.text_bytes, stats.rdata_bytes, stats.data_bytes, stats.functions, stats.globals
                        ),
                    ];
                    if act == "run" {
                        match Command::new(&app.output_path).output() {
                            Ok(o) => {
                                lines.push(format!("Run exit code: {}", o.status.code().unwrap_or(-1)));
                                let out_s = String::from_utf8_lossy(&o.stdout);
                                for l in out_s.lines().take(6) {
                                    lines.push(format!("> {}", l));
                                }
                            }
                            Err(e) => lines.push(format!("Run failed: {}", e)),
                        }
                    }
                    app.log_result(
                        true,
                        &format!("OK {}B ({:.1}ms)", bytes.len(), t0.elapsed().as_secs_f64() * 1000.0),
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

fn print_usage() {
    let edition = if host_is_64() {
        "x64 host (targets: x64, x86)"
    } else {
        "x86 host (targets: x86)"
    };
    let arch_hint = if host_is_64() {
        "[--arch x64|x86]"
    } else {
        "[--arch x86]"
    };
    eprintln!(
        "grape-win 0.3.0 [{}] — GrapeLang (.manda) -> Native Windows PE (.exe) Compiler\n\
         Launch with no arguments (or --gui-tool) for the Material 3 Expressive GUI.\n\n\
         CLI Usage:\n  \
           grape-win build <input.manda> [-o <out.exe>] {} [--gui] [--verbose]\n  \
           grape-win run   <input.manda> {} [--gui] [--verbose]\n  \
           grape-win check <input.manda>\n  \
           grape-win --gui-tool",
        edition, arch_hint, arch_hint
    );
}

fn main() {
    let default_arch = if host_is_64() {
        TargetArch::X64
    } else {
        TargetArch::X86
    };
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 || (args.len() == 2 && args[1] == "--gui-tool") {
        launch_gui();
        return;
    }
    if matches!(args[1].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return;
    }
    if args.len() < 3 {
        print_usage();
        std::process::exit(1);
    }

    let cmd = args[1].as_str();
    let input_path = PathBuf::from(&args[2]);
    let mut out_path: Option<PathBuf> = None;
    let mut verbose = false;
    let mut gui = false;
    let mut arch = default_arch;
    let mut i = 3usize;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing path after -o");
                    std::process::exit(1);
                }
                out_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--arch" | "--target" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing arch after {}", args[i]);
                    std::process::exit(1);
                }
                arch = match parse_arch(&args[i + 1]) {
                    Some(a) => a,
                    None => {
                        eprintln!("error: unknown arch '{}' (use x64 or x86)", args[i + 1]);
                        std::process::exit(1);
                    }
                };
                i += 2;
            }
            "--verbose" | "-v" => {
                verbose = true;
                i += 1;
            }
            "--gui" => {
                gui = true;
                i += 1;
            }
            other => {
                eprintln!("error: unknown flag '{}'", other);
                std::process::exit(1);
            }
        }
    }

    if !host_is_64() && arch == TargetArch::X64 {
        eprintln!("error: 32-bit grape-win build only targets x86 (32-bit). Use grape-win-x64.exe for x64.");
        std::process::exit(1);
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

    let (exe_bytes, stats, pe_label) = match compile_source(&src, arch, gui) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    };

    let final_out = match cmd {
        "build" => out_path.unwrap_or_else(|| input_path.with_extension("exe")),
        "run" => out_path.unwrap_or_else(|| std::env::temp_dir().join("grape_win_run.exe")),
        other => {
            eprintln!("error: unknown command '{}'", other);
            std::process::exit(1);
        }
    };

    if let Err(e) = fs::write(&final_out, &exe_bytes) {
        eprintln!("error: cannot write '{}': {}", final_out.display(), e);
        std::process::exit(1);
    }

    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    if verbose || cmd == "build" {
        println!(
            "Built {} ({} bytes, {}, zero-CRT) in {:.2} ms",
            final_out.display(),
            exe_bytes.len(),
            pe_label,
            ms
        );
        if verbose {
            println!(
                "  .text={}B  .rdata={}B  .data={}B  fns={}  globals={}",
                stats.text_bytes, stats.rdata_bytes, stats.data_bytes, stats.functions, stats.globals
            );
        }
    }

    if cmd == "run" {
        let status = match Command::new(&final_out).status() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: failed launching '{}': {}", final_out.display(), e);
                std::process::exit(1);
            }
        };
        std::process::exit(status.code().unwrap_or(1));
    }
}
