mod arm64_linux;
mod ast;
mod elf64;
mod lexer;
mod m3_gui;
mod m3_platform;
mod parser;
mod x64_linux;

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use arm64_linux::Arm64LinuxCodegen;
use lexer::tokenize;
use m3_gui::{GuiApp, TargetChip};
use parser::Parser;
use x64_linux::{LinuxBuild, X64LinuxCodegen};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arch {
    X64,
    Arm64,
}

fn parse_arch(s: &str) -> Option<Arch> {
    match s.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
        "x64" | "x8664" | "amd64" | "64" => Some(Arch::X64),
        "arm64" | "aarch64" => Some(Arch::Arm64),
        _ => None,
    }
}

fn usage() -> ! {
    eprintln!(
        "grape-linux 0.1.0 — GrapeLang (.manda) -> Static Linux ELF64 (x86-64 & AArch64)\n\
         Zero libc, zero GCC/LLVM/ld required. Portable static musl + AppImage.\n\
         Launch with no arguments (or --gui-tool) for the Material 3 Expressive GUI.\n\n\
         CLI Usage:\n  \
           grape-linux build <input.manda> [-o <out>] [--arch x64|arm64] [--verbose]\n  \
           grape-linux check <input.manda>\n  \
           grape-linux --gui-tool"
    );
    std::process::exit(1);
}

fn compile_source(src: &str, arch: Arch) -> Result<LinuxBuild, String> {
    let tokens = tokenize(src).map_err(|e| format!("lexer error: {}", e))?;
    let mut parser = Parser::new(tokens);
    let prog = parser
        .parse_program()
        .map_err(|e| format!("parser error: {}", e))?;
    match arch {
        Arch::X64 => X64LinuxCodegen::compile(&prog).map_err(|e| format!("codegen error: {}", e)),
        Arch::Arm64 => Arm64LinuxCodegen::compile(&prog).map_err(|e| format!("codegen error: {}", e)),
    }
}

#[cfg(unix)]
fn set_executable(path: &PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(0o755);
        let _ = fs::set_permissions(path, perms);
    }
}

#[cfg(not(unix))]
fn set_executable(_path: &PathBuf) {}

fn launch_gui() {
    let targets = vec![
        TargetChip {
            id: "x64".to_string(),
            label: "x86-64 ELF64".to_string(),
            group: "primary",
        },
        TargetChip {
            id: "arm64".to_string(),
            label: "ARM64 (AArch64) ELF64".to_string(),
            group: "alt",
        },
    ];
    let app = GuiApp::new(
        "grape-linux",
        "GrapeLang (.manda) -> Static Linux ELF64 (zero libc, raw syscalls)",
        "ELF64",
        targets,
        0,
        "examples/hello.manda",
        "hello-linux-x64",
        None,
        false,
    );

    let res = m3_platform::run_gui(app, |app, act| {
        if act == "input_changed" || act.starts_with("target_changed:") {
            let p = PathBuf::from(&app.input_path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("app");
            app.output_path = format!("{}-linux-{}", stem, app.current_target_id());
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
            let arch = parse_arch(app.current_target_id()).unwrap_or(Arch::X64);
            let src = match fs::read_to_string(&app.input_path) {
                Ok(s) => s,
                Err(e) => {
                    app.log_result(false, "READ ERROR", vec![format!("{}: {}", app.input_path, e)]);
                    return;
                }
            };
            match compile_source(&src, arch) {
                Ok(art) => {
                    let outp = PathBuf::from(&app.output_path);
                    if let Err(e) = fs::write(&outp, &art.elf) {
                        app.log_result(false, "WRITE ERROR", vec![format!("{}", e)]);
                        return;
                    }
                    set_executable(&outp);
                    let arch_name = if arch == Arch::X64 { "x86-64" } else { "AArch64" };
                    app.log_result(
                        true,
                        &format!("OK {}B ({:.1}ms)", art.elf.len(), t0.elapsed().as_secs_f64() * 1000.0),
                        vec![
                            format!("Built: {} ({} bytes, static ELF64 {})", app.output_path, art.elf.len(), arch_name),
                            format!(".text={}B  .data={}B  fns={}  globals={}", art.text_bytes, art.data_bytes, art.functions, art.globals),
                            "Zero libc, raw Linux syscalls (portable across Ubuntu/Debian/Fedora/Arch/Alpine).".to_string(),
                        ],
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
    if args.len() < 3 {
        usage();
    }

    let cmd = args[1].as_str();
    let input_path = PathBuf::from(&args[2]);
    let mut out_path: Option<PathBuf> = None;
    let mut arch = Arch::X64;
    let mut verbose = false;

    let mut i = 3usize;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing path after {}", args[i]);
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
                        eprintln!("error: unknown arch '{}' (use x64 or arm64)", args[i + 1]);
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

    let art = match compile_source(&src, arch) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    };

    let final_out = out_path.unwrap_or_else(|| input_path.with_extension(""));
    if let Err(e) = fs::write(&final_out, &art.elf) {
        eprintln!("error: cannot write '{}': {}", final_out.display(), e);
        std::process::exit(1);
    }
    set_executable(&final_out);

    let arch_lbl = match arch {
        Arch::X64 => "ELF64 x86-64",
        Arch::Arm64 => "ELF64 AArch64",
    };
    println!(
        "Built {} ({} bytes, {}, static zero-libc) in {:.2} ms",
        final_out.display(),
        art.elf.len(),
        arch_lbl,
        t0.elapsed().as_secs_f64() * 1000.0
    );
    if verbose {
        println!(
            "  .text={}B  .data={}B  fns={}  globals={}",
            art.text_bytes, art.data_bytes, art.functions, art.globals
        );
    }
}
