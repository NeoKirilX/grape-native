//! GrapeLang (GL-26, .manda) -> RV32IM bare-metal code generator for ESP32-C3/C2/C6/H2.

use std::collections::HashMap;

use crate::ast::*;
use crate::esp_image::{align_up, build_elf32, build_esp_bin, ChipSpec, Segment};
use crate::rv32::*;

pub struct BuildArtifacts {
    pub bin: Vec<u8>,
    pub elf: Vec<u8>,
    pub entry_addr: u32,
    pub text_addr: u32,
    pub data_addr: u32,
    pub text_bytes: usize,
    pub data_bytes: usize,
    pub functions: usize,
    pub globals: usize,
}

#[derive(Clone, Copy)]
struct LoopCtx {
    break_lbl: usize,
    cont_lbl: usize,
}

struct DataFixup {
    code_off: usize,
    data_off: u32,
    rd: u8,
}

pub struct Codegen<'a> {
    spec: &'a ChipSpec,
    asm: Rv32Asm,
    data: Vec<u8>,
    data_fixups: Vec<DataFixup>,
    str_cache: HashMap<String, u32>,
    globals: HashMap<String, (u32, Ty)>,
    fn_labels: HashMap<String, usize>,
    fn_rets: HashMap<String, Ty>,
    locals: HashMap<String, (i32, Ty)>,
    loop_stack: Vec<LoopCtx>,
    cur_ret_lbl: usize,
    // Runtime helper labels
    rt_uart_putc: usize,
    rt_uart_puts: usize,
    rt_uart_print_i32: usize,
    rt_uart_print_bool: usize,
    rt_uart_getc: usize,
    rt_delay_us: usize,
    rt_assert_fail: usize,
    rt_halt: usize,
    // Pre-allocated constant strings in .data
    str_true: u32,
    str_false: u32,
    str_assert_fail: u32,
    str_crlf: u32,
    // Runtime scratch buffer for integer printing (16 bytes)
    itoa_buf: u32,
    // Used to generate unique temp local names for for-range bounds
    tmp_counter: usize,
}

impl<'a> Codegen<'a> {
    pub fn compile(prog: &Program, spec: &'a ChipSpec) -> Result<BuildArtifacts, String> {
        let mut cg = Self {
            spec,
            asm: Rv32Asm::new(),
            data: Vec::new(),
            data_fixups: Vec::new(),
            str_cache: HashMap::new(),
            globals: HashMap::new(),
            fn_labels: HashMap::new(),
            fn_rets: HashMap::new(),
            locals: HashMap::new(),
            loop_stack: Vec::new(),
            cur_ret_lbl: 0,
            rt_uart_putc: 0,
            rt_uart_puts: 0,
            rt_uart_print_i32: 0,
            rt_uart_print_bool: 0,
            rt_uart_getc: 0,
            rt_delay_us: 0,
            rt_assert_fail: 0,
            rt_halt: 0,
            str_true: 0,
            str_false: 0,
            str_assert_fail: 0,
            str_crlf: 0,
            itoa_buf: 0,
            tmp_counter: 0,
        };
        cg.emit_program(prog)
    }

    fn alloc_str(&mut self, s: &str) -> u32 {
        if let Some(&off) = self.str_cache.get(s) {
            return off;
        }
        let off = self.data.len() as u32;
        self.data.extend_from_slice(s.as_bytes());
        self.data.push(0);
        self.str_cache.insert(s.to_string(), off);
        off
    }

    fn alloc_data_word(&mut self) -> u32 {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let off = self.data.len() as u32;
        self.data.extend_from_slice(&0u32.to_le_bytes());
        off
    }

    fn alloc_data_bytes(&mut self, len: usize) -> u32 {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let off = self.data.len() as u32;
        self.data.resize(self.data.len() + len, 0);
        off
    }

    fn emit_la_data(&mut self, rd: u8, data_off: u32) {
        let code_off = self.asm.pos();
        self.asm.lui(rd, 0);
        self.asm.addi(rd, rd, 0);
        self.data_fixups.push(DataFixup {
            code_off,
            data_off,
            rd,
        });
    }

    fn push_reg(&mut self, reg: u8) {
        self.asm.addi(SP, SP, -4);
        self.asm.sw(reg, SP, 0);
    }

    fn pop_reg(&mut self, reg: u8) {
        self.asm.lw(reg, SP, 0);
        self.asm.addi(SP, SP, 4);
    }

    fn emit_program(&mut self, prog: &Program) -> Result<BuildArtifacts, String> {
        // Reserve data constants & globals
        self.str_true = self.alloc_str("true");
        self.str_false = self.alloc_str("false");
        self.str_assert_fail = self.alloc_str("ASSERT FAIL\r\n");
        self.str_crlf = self.alloc_str("\r\n");
        self.itoa_buf = self.alloc_data_bytes(16);

        for g in &prog.globals {
            let off = self.alloc_data_word();
            self.globals.insert(g.name.clone(), (off, g.ty));
        }

        // Pre-allocate labels for runtime helpers and user functions
        self.rt_uart_putc = self.asm.new_label();
        self.rt_uart_puts = self.asm.new_label();
        self.rt_uart_print_i32 = self.asm.new_label();
        self.rt_uart_print_bool = self.asm.new_label();
        self.rt_uart_getc = self.asm.new_label();
        self.rt_delay_us = self.asm.new_label();
        self.rt_assert_fail = self.asm.new_label();
        self.rt_halt = self.asm.new_label();

        for f in &prog.functions {
            let lbl = self.asm.new_label();
            self.fn_labels.insert(f.name.clone(), lbl);
            self.fn_rets.insert(f.name.clone(), f.ret);
        }

        if !self.fn_labels.contains_key("main") {
            return Err("missing entry function `fn main():`".to_string());
        }

        // 1. Bare-metal startup (_start) at iram_base
        self.emit_startup(prog)?;

        // 2. Runtime helpers
        self.emit_runtime_helpers();

        // 3. User functions
        for f in &prog.functions {
            self.emit_function(f)?;
        }

        // Pad .text to 4-byte alignment
        self.asm.align4();

        // Finalize code-relative labels
        let text_addr = self.spec.iram_base;
        self.asm.finalize(text_addr)?;

        // Compute non-overlapping DRAM address for .data/.rodata
        let data_addr = if self.spec.alias_iram_dram {
            self.spec.dram_base + align_up(self.asm.code.len() as u32, 4096)
        } else {
            self.spec.dram_base
        };

        // Patch all data address relocations (`lui rd, %hi; addi rd, rd, %lo`)
        for fx in &self.data_fixups {
            let addr = data_addr.wrapping_add(fx.data_off);
            let hi = addr.wrapping_add(0x800) >> 12;
            let lo = addr.wrapping_sub(hi << 12) as i32;
            self.asm.patch_u32(fx.code_off, enc_lui(fx.rd, hi));
            self.asm
                .patch_u32(fx.code_off + 4, enc_addi(fx.rd, fx.rd, lo));
        }

        // Pad data to 4-byte alignment
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }

        // Build ESP32 .bin image and RV32IM ELF32 executable
        let mut segments = vec![Segment {
            load_addr: text_addr,
            data: self.asm.code.clone(),
        }];
        if !self.data.is_empty() {
            segments.push(Segment {
                load_addr: data_addr,
                data: self.data.clone(),
            });
        }

        let bin = build_esp_bin(self.spec, text_addr, &segments);
        let elf = build_elf32(text_addr, text_addr, &self.asm.code, data_addr, &self.data);

        Ok(BuildArtifacts {
            bin,
            elf,
            entry_addr: text_addr,
            text_addr,
            data_addr,
            text_bytes: self.asm.code.len(),
            data_bytes: self.data.len(),
            functions: prog.functions.len(),
            globals: prog.globals.len(),
        })
    }

    fn emit_startup(&mut self, prog: &Program) -> Result<(), String> {
        // Initialize stack pointer
        self.asm.li(SP, self.spec.sp_top);
        self.asm.mv(S0, SP);

        // Disable RTC Watchdog + Super Watchdog (ESP32-C3 / C2)
        if self.spec.rtc_cntl_base != 0 {
            let rtc = self.spec.rtc_cntl_base;
            self.asm.li(T0, rtc);
            // RTC_CNTL_WDTWPROTECT (+0xA8) = 0x50D83AA1
            self.asm.li(T1, 0x50D8_3AA1);
            self.asm.sw(T1, T0, 0xA8);
            // RTC_CNTL_WDTCONFIG0 (+0x90) = 0
            self.asm.sw(ZERO, T0, 0x90);
            // Lock RTC WDT
            self.asm.sw(ZERO, T0, 0xA8);

            // RTC_CNTL_SWD_WPROTECT (+0xB0) = 0x8F1D312A
            self.asm.li(T1, 0x8F1D_312A);
            self.asm.sw(T1, T0, 0xB0);
            // RTC_CNTL_SWD_CONF (+0xAC) |= SWD_DISABLE (bit 30)
            self.asm.lw(T1, T0, 0xAC);
            self.asm.li(T2, 1 << 30);
            self.asm.or(T1, T1, T2);
            self.asm.sw(T1, T0, 0xAC);
            // Lock SWD
            self.asm.sw(ZERO, T0, 0xB0);
        }

        // Disable TIMG0 Watchdog
        if self.spec.timg0_base != 0 {
            self.asm.li(T0, self.spec.timg0_base);
            // WDTWPROTECT (+0x64) = 0x50D83AA1
            self.asm.li(T1, 0x50D8_3AA1);
            self.asm.sw(T1, T0, 0x64);
            // WDTCONFIG0 (+0x48) = 0
            self.asm.sw(ZERO, T0, 0x48);
            // Lock TIMG0 WDT
            self.asm.sw(ZERO, T0, 0x64);
        }

        // Initialize global variables (evaluated with empty local scope)
        self.locals.clear();
        for g in &prog.globals {
            self.emit_expr(&g.init, A0)?;
            let off = self.globals[&g.name].0;
            self.emit_la_data(T0, off);
            self.asm.sw(A0, T0, 0);
        }

        // Call main()
        let main_lbl = self.fn_labels["main"];
        self.asm.call(main_lbl);

        // Clean halt / idle loop after main() returns
        self.asm.bind(self.rt_halt);
        self.asm.wfi();
        self.asm.j(self.rt_halt);
        Ok(())
    }

    fn emit_runtime_helpers(&mut self) {
        let uart = self.spec.uart0_base;

        // rt_uart_putc(a0 = byte): waits until TXFIFO_CNT < 120, then writes UART_FIFO_REG
        self.asm.bind(self.rt_uart_putc);
        if uart != 0 {
            let wait_tx = self.asm.new_label();
            self.asm.li(T0, uart);
            self.asm.bind(wait_tx);
            self.asm.lw(T1, T0, 0x1C); // UART_STATUS_REG
            self.asm.srli(T1, T1, 16); // TXFIFO_CNT in bits [25:16]
            self.asm.andi(T1, T1, 0x3FF);
            self.asm.li(T2, 120);
            self.asm.bgeu(T1, T2, wait_tx);
            self.asm.andi(T1, A0, 0xFF);
            self.asm.sw(T1, T0, 0x00); // UART_FIFO_REG
        }
        self.asm.ret();

        // rt_uart_getc() -> a0 (0..255 byte, or -1 if RX FIFO empty or UART unmapped)
        self.asm.bind(self.rt_uart_getc);
        if uart != 0 {
            let empty = self.asm.new_label();
            self.asm.li(T0, uart);
            self.asm.lw(T1, T0, 0x1C); // UART_STATUS_REG
            self.asm.andi(T1, T1, 0x3FF); // RXFIFO_CNT in bits [9:0]
            self.asm.beqz(T1, empty);
            self.asm.lw(A0, T0, 0x00);
            self.asm.andi(A0, A0, 0xFF);
            self.asm.ret();
            self.asm.bind(empty);
        }
        self.asm.li(A0, (-1i32) as u32);
        self.asm.ret();

        // rt_uart_puts(a0 = cstr ptr)
        self.asm.bind(self.rt_uart_puts);
        let puts_loop = self.asm.new_label();
        let puts_done = self.asm.new_label();
        self.asm.addi(SP, SP, -8);
        self.asm.sw(RA, SP, 4);
        self.asm.sw(S1, SP, 0);
        self.asm.mv(S1, A0);
        self.asm.bind(puts_loop);
        self.asm.lbu(A0, S1, 0);
        self.asm.beqz(A0, puts_done);
        self.asm.call(self.rt_uart_putc);
        self.asm.addi(S1, S1, 1);
        self.asm.j(puts_loop);
        self.asm.bind(puts_done);
        self.asm.lw(S1, SP, 0);
        self.asm.lw(RA, SP, 4);
        self.asm.addi(SP, SP, 8);
        self.asm.ret();

        // rt_uart_print_bool(a0 = bool)
        self.asm.bind(self.rt_uart_print_bool);
        let is_false = self.asm.new_label();
        let bool_go = self.asm.new_label();
        self.asm.beqz(A0, is_false);
        self.emit_la_data(A0, self.str_true);
        self.asm.j(bool_go);
        self.asm.bind(is_false);
        self.emit_la_data(A0, self.str_false);
        self.asm.bind(bool_go);
        self.asm.j(self.rt_uart_puts);

        // rt_uart_print_i32(a0 = signed 32-bit int)
        self.asm.bind(self.rt_uart_print_i32);
        let non_neg = self.asm.new_label();
        let digit_loop = self.asm.new_label();
        let emit_loop = self.asm.new_label();
        let emit_done = self.asm.new_label();
        self.asm.addi(SP, SP, -8);
        self.asm.sw(RA, SP, 4);
        self.asm.sw(S1, SP, 0);
        self.asm.mv(S1, A0);
        // Handle negative (including INT32_MIN using unsigned negation)
        self.asm.bge(S1, ZERO, non_neg);
        self.asm.li(A0, b'-' as u32);
        self.asm.call(self.rt_uart_putc);
        self.asm.neg(S1, S1);
        self.asm.bind(non_neg);
        // Build digits backwards in itoa_buf[0..16]
        self.emit_la_data(T3, self.itoa_buf);
        self.asm.addi(T4, T3, 15);
        self.asm.sb(ZERO, T4, 0); // NUL terminator
        self.asm.li(T5, 10);
        self.asm.bind(digit_loop);
        self.asm.addi(T4, T4, -1);
        self.asm.remu(T6, S1, T5);
        self.asm.addi(T6, T6, b'0' as i32);
        self.asm.sb(T6, T4, 0);
        self.asm.divu(S1, S1, T5);
        self.asm.bnez(S1, digit_loop);
        self.asm.mv(A0, T4);
        self.asm.bind(emit_loop);
        self.asm.call(self.rt_uart_puts);
        self.asm.bind(emit_done);
        self.asm.lw(S1, SP, 0);
        self.asm.lw(RA, SP, 4);
        self.asm.addi(SP, SP, 8);
        self.asm.ret();

        // rt_delay_us(a0 = microseconds)
        // Roughly calibrated busy loop (3 cycles/iter -> ~cpu_mhz/3 iters per us)
        self.asm.bind(self.rt_delay_us);
        let d_loop = self.asm.new_label();
        let d_done = self.asm.new_label();
        self.asm.beqz(A0, d_done);
        let per_us = (self.spec.cpu_mhz / 3).max(1);
        self.asm.li(T0, per_us);
        self.asm.mul(T1, A0, T0);
        self.asm.beqz(T1, d_done);
        self.asm.bind(d_loop);
        self.asm.addi(T1, T1, -1);
        self.asm.bnez(T1, d_loop);
        self.asm.bind(d_done);
        self.asm.ret();

        // rt_assert_fail(): prints message and hits ebreak + halt loop
        self.asm.bind(self.rt_assert_fail);
        self.emit_la_data(A0, self.str_assert_fail);
        self.asm.call(self.rt_uart_puts);
        self.asm.ebreak();
        self.asm.j(self.rt_halt);
    }

    fn emit_function(&mut self, f: &Function) -> Result<(), String> {
        if f.params.len() > 8 {
            return Err(format!(
                "function '{}' has {} params (max 8 on RV32IM)",
                f.name,
                f.params.len()
            ));
        }

        // Collect all local variables (params + declared vars + for-range vars/bounds)
        self.locals.clear();
        let mut local_count: i32 = 0;
        let mut alloc_local = |name: String, ty: Ty, map: &mut HashMap<String, (i32, Ty)>| {
            if !map.contains_key(&name) {
                local_count += 1;
                let off = -8 - (local_count * 4);
                map.insert(name, (off, ty));
            }
        };

        for p in &f.params {
            alloc_local(p.name.clone(), p.ty, &mut self.locals);
        }
        let mut tmp_id = 0usize;
        Self::collect_locals(&f.body, &mut self.locals, &mut local_count, &mut tmp_id);

        let raw_frame = 8 + local_count * 4;
        let frame_size = ((raw_frame + 15) & !15).max(16);

        let fn_lbl = self.fn_labels[&f.name];
        let ret_lbl = self.asm.new_label();
        self.cur_ret_lbl = ret_lbl;
        self.tmp_counter = 0;

        self.asm.bind(fn_lbl);
        // Prologue
        self.asm.addi(SP, SP, -frame_size);
        self.asm.sw(RA, SP, frame_size - 4);
        self.asm.sw(S0, SP, frame_size - 8);
        self.asm.addi(S0, SP, frame_size);

        // Save incoming register params into stack slots
        for (i, p) in f.params.iter().enumerate() {
            let off = self.locals[&p.name].0;
            self.asm.sw(A0 + (i as u8), S0, off);
        }

        // Emit function body
        for stmt in &f.body {
            self.emit_stmt(stmt)?;
        }

        // Default return value 0 if fallthrough
        self.asm.li(A0, 0);

        // Epilogue
        self.asm.bind(ret_lbl);
        self.asm.addi(SP, S0, -frame_size);
        self.asm.lw(S0, SP, frame_size - 8);
        self.asm.lw(RA, SP, frame_size - 4);
        self.asm.addi(SP, SP, frame_size);
        self.asm.ret();
        Ok(())
    }

    fn collect_locals(
        stmts: &[Stmt],
        map: &mut HashMap<String, (i32, Ty)>,
        count: &mut i32,
        tmp_id: &mut usize,
    ) {
        for s in stmts {
            match s {
                Stmt::VarDecl { name, ty, init, .. } => {
                    if !map.contains_key(name) {
                        *count += 1;
                        let off = -8 - (*count * 4);
                        let inferred = ty.unwrap_or_else(|| Self::guess_ty_shallow(init));
                        map.insert(name.clone(), (off, inferred));
                    }
                }
                Stmt::If {
                    then_body,
                    elifs,
                    else_body,
                    ..
                } => {
                    Self::collect_locals(then_body, map, count, tmp_id);
                    for (_, b) in elifs {
                        Self::collect_locals(b, map, count, tmp_id);
                    }
                    Self::collect_locals(else_body, map, count, tmp_id);
                }
                Stmt::While { body, .. } => {
                    Self::collect_locals(body, map, count, tmp_id);
                }
                Stmt::ForRange { var, body, .. } => {
                    if !map.contains_key(var) {
                        *count += 1;
                        map.insert(var.clone(), (-8 - (*count * 4), Ty::I64));
                    }
                    let end_name = format!("$for_end_{}", *tmp_id);
                    *tmp_id += 1;
                    *count += 1;
                    map.insert(end_name, (-8 - (*count * 4), Ty::I64));
                    Self::collect_locals(body, map, count, tmp_id);
                }
                _ => {}
            }
        }
    }

    fn guess_ty_shallow(expr: &Expr) -> Ty {
        match expr {
            Expr::Bool(_) => Ty::Bool,
            Expr::Str(_) | Expr::FStr(_) => Ty::Str,
            _ => Ty::I64,
        }
    }

    fn expr_ty(&self, expr: &Expr) -> Ty {
        match expr {
            Expr::Bool(_) => Ty::Bool,
            Expr::Str(_) | Expr::FStr(_) => Ty::Str,
            Expr::Int(_) => Ty::I64,
            Expr::Var(name) => {
                if let Some(&(_, ty)) = self.locals.get(name) {
                    ty
                } else if let Some(&(_, ty)) = self.globals.get(name) {
                    ty
                } else {
                    Ty::I64
                }
            }
            Expr::Unary { op: UnOp::Not, .. } => Ty::Bool,
            Expr::Bin { op, .. } => match op {
                BinOp::Eq
                | BinOp::Neq
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => Ty::Bool,
                _ => Ty::I64,
            },
            Expr::Call { name, .. } => {
                if let Some(&ty) = self.fn_rets.get(name) {
                    ty
                } else {
                    Ty::I64
                }
            }
            Expr::Ternary { then_e, .. } => self.expr_ty(then_e),
            _ => Ty::I64,
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        match stmt {
            Stmt::Pass => Ok(()),
            Stmt::VarDecl { name, ty, init, .. } => {
                self.emit_expr(init, A0)?;
                let off = self.locals[name].0;
                let final_ty = ty.unwrap_or_else(|| self.expr_ty(init));
                self.locals.insert(name.clone(), (off, final_ty));
                self.asm.sw(A0, S0, off);
                Ok(())
            }
            Stmt::Assign { name, expr } => {
                self.emit_expr(expr, A0)?;
                if let Some(&(off, _)) = self.locals.get(name) {
                    self.asm.sw(A0, S0, off);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(name) {
                    self.emit_la_data(T0, doff);
                    self.asm.sw(A0, T0, 0);
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", name))
                }
            }
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
            } => {
                let end_lbl = self.asm.new_label();
                let mut next_lbl = self.asm.new_label();
                self.emit_expr(cond, A0)?;
                self.asm.beqz_far(A0, next_lbl);
                for s in then_body {
                    self.emit_stmt(s)?;
                }
                self.asm.j(end_lbl);
                self.asm.bind(next_lbl);

                for (ec, eb) in elifs {
                    next_lbl = self.asm.new_label();
                    self.emit_expr(ec, A0)?;
                    self.asm.beqz_far(A0, next_lbl);
                    for s in eb {
                        self.emit_stmt(s)?;
                    }
                    self.asm.j(end_lbl);
                    self.asm.bind(next_lbl);
                }

                for s in else_body {
                    self.emit_stmt(s)?;
                }
                self.asm.bind(end_lbl);
                Ok(())
            }
            Stmt::While { cond, body } => {
                let loop_lbl = self.asm.new_label();
                let end_lbl = self.asm.new_label();
                self.loop_stack.push(LoopCtx {
                    break_lbl: end_lbl,
                    cont_lbl: loop_lbl,
                });
                self.asm.bind(loop_lbl);
                self.emit_expr(cond, A0)?;
                self.asm.beqz_far(A0, end_lbl);
                for s in body {
                    self.emit_stmt(s)?;
                }
                self.asm.j(loop_lbl);
                self.asm.bind(end_lbl);
                self.loop_stack.pop();
                Ok(())
            }
            Stmt::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let var_off = self.locals[var].0;
                let end_name = format!("$for_end_{}", self.tmp_counter);
                self.tmp_counter += 1;
                let end_off = self.locals[&end_name].0;

                self.emit_expr(start, A0)?;
                self.asm.sw(A0, S0, var_off);
                self.emit_expr(end, A0)?;
                self.asm.sw(A0, S0, end_off);

                let cond_lbl = self.asm.new_label();
                let step_lbl = self.asm.new_label();
                let end_lbl = self.asm.new_label();
                self.loop_stack.push(LoopCtx {
                    break_lbl: end_lbl,
                    cont_lbl: step_lbl,
                });

                self.asm.bind(cond_lbl);
                self.asm.lw(T0, S0, var_off);
                self.asm.lw(T1, S0, end_off);
                if *inclusive {
                    self.asm.slt(T2, T1, T0); // T2 = (end < var)
                    self.asm.bnez_far(T2, end_lbl);
                } else {
                    self.asm.slt(T2, T0, T1); // T2 = (var < end)
                    self.asm.beqz_far(T2, end_lbl);
                }

                for s in body {
                    self.emit_stmt(s)?;
                }

                self.asm.bind(step_lbl);
                self.asm.lw(T0, S0, var_off);
                self.asm.addi(T0, T0, 1);
                self.asm.sw(T0, S0, var_off);
                self.asm.j(cond_lbl);

                self.asm.bind(end_lbl);
                self.loop_stack.pop();
                Ok(())
            }
            Stmt::Return(expr) => {
                if let Some(e) = expr {
                    self.emit_expr(e, A0)?;
                } else {
                    self.asm.li(A0, 0);
                }
                self.asm.j(self.cur_ret_lbl);
                Ok(())
            }
            Stmt::Break => {
                let lbl = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| "'break' outside loop".to_string())?
                    .break_lbl;
                self.asm.j(lbl);
                Ok(())
            }
            Stmt::Continue => {
                let lbl = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| "'continue' outside loop".to_string())?
                    .cont_lbl;
                self.asm.j(lbl);
                Ok(())
            }
            Stmt::Assert { cond, .. } => {
                let ok_lbl = self.asm.new_label();
                self.emit_expr(cond, A0)?;
                self.asm.bnez(A0, ok_lbl);
                self.asm.j(self.rt_assert_fail);
                self.asm.bind(ok_lbl);
                Ok(())
            }
            Stmt::Expr(e) => self.emit_expr(e, A0),
        }
    }

    fn emit_print_value(&mut self, expr: &Expr) -> Result<(), String> {
        match expr {
            Expr::FStr(parts) => {
                for p in parts {
                    match p {
                        FStrPart::Lit(s) => {
                            let off = self.alloc_str(s);
                            self.emit_la_data(A0, off);
                            self.asm.call(self.rt_uart_puts);
                        }
                        FStrPart::Expr(inner) => {
                            self.emit_print_value(inner)?;
                        }
                    }
                }
                Ok(())
            }
            _ => {
                let ty = self.expr_ty(expr);
                self.emit_expr(expr, A0)?;
                match ty {
                    Ty::Str => self.asm.call(self.rt_uart_puts),
                    Ty::Bool => self.asm.call(self.rt_uart_print_bool),
                    _ => self.asm.call(self.rt_uart_print_i32),
                }
                Ok(())
            }
        }
    }

    fn emit_expr(&mut self, expr: &Expr, dst: u8) -> Result<(), String> {
        match expr {
            Expr::Int(v) => {
                self.asm.li(dst, (*v as i32) as u32);
                Ok(())
            }
            Expr::Bool(b) => {
                self.asm.li(dst, if *b { 1 } else { 0 });
                Ok(())
            }
            Expr::Str(s) => {
                let off = self.alloc_str(s);
                self.emit_la_data(dst, off);
                Ok(())
            }
            Expr::FStr(parts) => {
                // Outside print/println, evaluate last expression or return empty string
                let mut last_off = self.alloc_str("");
                for p in parts {
                    if let FStrPart::Lit(s) = p {
                        last_off = self.alloc_str(s);
                    }
                }
                self.emit_la_data(dst, last_off);
                Ok(())
            }
            Expr::Var(name) => {
                if let Some(&(off, _)) = self.locals.get(name) {
                    self.asm.lw(dst, S0, off);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(name) {
                    self.emit_la_data(T0, doff);
                    self.asm.lw(dst, T0, 0);
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", name))
                }
            }
            Expr::Unary { op, expr: inner } => {
                self.emit_expr(inner, dst)?;
                match op {
                    UnOp::Neg => self.asm.neg(dst, dst),
                    UnOp::Not => self.asm.seqz(dst, dst),
                    UnOp::BitNot => self.asm.not(dst, dst),
                }
                Ok(())
            }
            Expr::Ternary {
                cond,
                then_e,
                else_e,
            } => {
                let else_lbl = self.asm.new_label();
                let end_lbl = self.asm.new_label();
                self.emit_expr(cond, A0)?;
                self.asm.beqz_far(A0, else_lbl);
                self.emit_expr(then_e, dst)?;
                self.asm.j(end_lbl);
                self.asm.bind(else_lbl);
                self.emit_expr(else_e, dst)?;
                self.asm.bind(end_lbl);
                Ok(())
            }
            Expr::Bin { op, lhs, rhs } => {
                if *op == BinOp::And {
                    let false_lbl = self.asm.new_label();
                    let end_lbl = self.asm.new_label();
                    self.emit_expr(lhs, A0)?;
                    self.asm.beqz_far(A0, false_lbl);
                    self.emit_expr(rhs, A0)?;
                    self.asm.snez(dst, A0);
                    self.asm.j(end_lbl);
                    self.asm.bind(false_lbl);
                    self.asm.li(dst, 0);
                    self.asm.bind(end_lbl);
                    return Ok(());
                }
                if *op == BinOp::Or {
                    let true_lbl = self.asm.new_label();
                    let end_lbl = self.asm.new_label();
                    self.emit_expr(lhs, A0)?;
                    self.asm.bnez_far(A0, true_lbl);
                    self.emit_expr(rhs, A0)?;
                    self.asm.snez(dst, A0);
                    self.asm.j(end_lbl);
                    self.asm.bind(true_lbl);
                    self.asm.li(dst, 1);
                    self.asm.bind(end_lbl);
                    return Ok(());
                }

                self.emit_expr(lhs, A0)?;
                self.push_reg(A0);
                self.emit_expr(rhs, T1)?;
                self.pop_reg(T0);
                match op {
                    BinOp::Add => self.asm.add(dst, T0, T1),
                    BinOp::Sub => self.asm.sub(dst, T0, T1),
                    BinOp::Mul => self.asm.mul(dst, T0, T1),
                    BinOp::Div => self.asm.div(dst, T0, T1),
                    BinOp::Rem => self.asm.rem(dst, T0, T1),
                    BinOp::BitAnd => self.asm.and(dst, T0, T1),
                    BinOp::BitOr => self.asm.or(dst, T0, T1),
                    BinOp::BitXor => self.asm.xor(dst, T0, T1),
                    BinOp::Shl => self.asm.sll(dst, T0, T1),
                    BinOp::Shr => self.asm.sra(dst, T0, T1),
                    BinOp::UShr => self.asm.srl(dst, T0, T1),
                    BinOp::Eq => {
                        self.asm.sub(dst, T0, T1);
                        self.asm.seqz(dst, dst);
                    }
                    BinOp::Neq => {
                        self.asm.sub(dst, T0, T1);
                        self.asm.snez(dst, dst);
                    }
                    BinOp::Lt => self.asm.slt(dst, T0, T1),
                    BinOp::Gt => self.asm.slt(dst, T1, T0),
                    BinOp::Le => {
                        self.asm.slt(dst, T1, T0);
                        self.asm.seqz(dst, dst);
                    }
                    BinOp::Ge => {
                        self.asm.slt(dst, T0, T1);
                        self.asm.seqz(dst, dst);
                    }
                    BinOp::And | BinOp::Or => unreachable!(),
                }
                Ok(())
            }
            Expr::Call { name, args } => self.emit_call(name, args, dst),
        }
    }

    fn emit_call(&mut self, name: &str, args: &[Expr], dst: u8) -> Result<(), String> {
        match name {
            "println" | "print" | "System.out.println" | "System.out.print" => {
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.asm.li(A0, b' ' as u32);
                        self.asm.call(self.rt_uart_putc);
                    }
                    self.emit_print_value(a)?;
                }
                if name.ends_with("println") {
                    self.emit_la_data(A0, self.str_crlf);
                    self.asm.call(self.rt_uart_puts);
                }
                self.asm.li(dst, 0);
                return Ok(());
            }
            "uart_write" | "uart_putc" => {
                if args.len() != 1 {
                    return Err(format!("{}() expects 1 argument", name));
                }
                self.emit_expr(&args[0], A0)?;
                self.asm.call(self.rt_uart_putc);
                self.asm.li(dst, 0);
                return Ok(());
            }
            "uart_read" | "uart_getc" => {
                self.asm.call(self.rt_uart_getc);
                self.asm.mv(dst, A0);
                return Ok(());
            }
            "gpio_mode" => {
                if args.len() != 2 {
                    return Err("gpio_mode(pin, is_output) expects 2 arguments".to_string());
                }
                self.emit_expr(&args[0], A0)?;
                self.push_reg(A0);
                self.emit_expr(&args[1], T1)?; // mode
                self.pop_reg(T0); // pin

                // Configure IO_MUX pad for GPIO function (MCU_SEL=1, FUN_DRV=2, FUN_IE=1 => 0x1A00)
                if self.spec.io_mux_base != 0 {
                    self.asm.li(T2, self.spec.io_mux_base);
                    self.asm.slli(T3, T0, 2);
                    self.asm.add(T2, T2, T3);
                    self.asm.li(T3, 0x1A00);
                    self.asm.sw(T3, T2, 0x04); // IO_MUX_GPIO0_REG starts at +0x04
                }

                // Atomic GPIO_ENABLE_W1TS (+0x24) or GPIO_ENABLE_W1TC (+0x28)
                if self.spec.gpio_base != 0 {
                    let set_lbl = self.asm.new_label();
                    let done_lbl = self.asm.new_label();
                    self.asm.li(T2, 1);
                    self.asm.sll(T2, T2, T0); // bit mask = 1 << pin
                    self.asm.li(T3, self.spec.gpio_base);
                    self.asm.bnez(T1, set_lbl);
                    self.asm.sw(T2, T3, 0x28); // W1TC
                    self.asm.j(done_lbl);
                    self.asm.bind(set_lbl);
                    self.asm.sw(T2, T3, 0x24); // W1TS
                    self.asm.bind(done_lbl);
                }
                self.asm.li(dst, 0);
                return Ok(());
            }
            "gpio_write" => {
                if args.len() != 2 {
                    return Err("gpio_write(pin, level) expects 2 arguments".to_string());
                }
                self.emit_expr(&args[0], A0)?;
                self.push_reg(A0);
                self.emit_expr(&args[1], T1)?; // level
                self.pop_reg(T0); // pin

                if self.spec.gpio_base != 0 {
                    let high_lbl = self.asm.new_label();
                    let done_lbl = self.asm.new_label();
                    self.asm.li(T2, 1);
                    self.asm.sll(T2, T2, T0);
                    self.asm.li(T3, self.spec.gpio_base);
                    self.asm.bnez(T1, high_lbl);
                    self.asm.sw(T2, T3, 0x0C); // GPIO_OUT_W1TC_REG
                    self.asm.j(done_lbl);
                    self.asm.bind(high_lbl);
                    self.asm.sw(T2, T3, 0x08); // GPIO_OUT_W1TS_REG
                    self.asm.bind(done_lbl);
                }
                self.asm.li(dst, 0);
                return Ok(());
            }
            "gpio_read" => {
                if args.len() != 1 {
                    return Err("gpio_read(pin) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], T0)?;
                if self.spec.gpio_base != 0 {
                    self.asm.li(T1, self.spec.gpio_base);
                    self.asm.lw(T2, T1, 0x3C); // GPIO_IN_REG
                    self.asm.srl(T2, T2, T0);
                    self.asm.andi(dst, T2, 1);
                } else {
                    self.asm.li(dst, 0);
                }
                return Ok(());
            }
            "delay_ms" => {
                if args.len() != 1 {
                    return Err("delay_ms(ms) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], A0)?;
                self.asm.li(T0, 1000);
                self.asm.mul(A0, A0, T0);
                self.asm.call(self.rt_delay_us);
                self.asm.li(dst, 0);
                return Ok(());
            }
            "delay_us" => {
                if args.len() != 1 {
                    return Err("delay_us(us) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], A0)?;
                self.asm.call(self.rt_delay_us);
                self.asm.li(dst, 0);
                return Ok(());
            }
            "mmio_read" => {
                if args.len() != 1 {
                    return Err("mmio_read(addr) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], T0)?;
                self.asm.lw(dst, T0, 0);
                return Ok(());
            }
            "mmio_write" => {
                if args.len() != 2 {
                    return Err("mmio_write(addr, value) expects 2 arguments".to_string());
                }
                self.emit_expr(&args[0], A0)?;
                self.push_reg(A0);
                self.emit_expr(&args[1], T1)?;
                self.pop_reg(T0);
                self.asm.sw(T1, T0, 0);
                self.asm.li(dst, 0);
                return Ok(());
            }
            "abs" => {
                if args.len() != 1 {
                    return Err("abs(x) expects 1 argument".to_string());
                }
                let done = self.asm.new_label();
                self.emit_expr(&args[0], dst)?;
                self.asm.bge(dst, ZERO, done);
                self.asm.neg(dst, dst);
                self.asm.bind(done);
                return Ok(());
            }
            "min" => {
                if args.len() != 2 {
                    return Err("min(a, b) expects 2 arguments".to_string());
                }
                let done = self.asm.new_label();
                self.emit_expr(&args[0], A0)?;
                self.push_reg(A0);
                self.emit_expr(&args[1], T1)?;
                self.pop_reg(T0);
                self.asm.mv(A0, T0);
                self.asm.blt(T0, T1, done);
                self.asm.mv(A0, T1);
                self.asm.bind(done);
                self.asm.mv(dst, A0);
                return Ok(());
            }
            "max" => {
                if args.len() != 2 {
                    return Err("max(a, b) expects 2 arguments".to_string());
                }
                let done = self.asm.new_label();
                self.emit_expr(&args[0], A0)?;
                self.push_reg(A0);
                self.emit_expr(&args[1], T1)?;
                self.pop_reg(T0);
                self.asm.mv(A0, T0);
                self.asm.bge(T0, T1, done);
                self.asm.mv(A0, T1);
                self.asm.bind(done);
                self.asm.mv(dst, A0);
                return Ok(());
            }
            "assert" => {
                if args.len() != 1 {
                    return Err("assert(cond) expects 1 argument".to_string());
                }
                let ok = self.asm.new_label();
                self.emit_expr(&args[0], A0)?;
                self.asm.bnez(A0, ok);
                self.asm.j(self.rt_assert_fail);
                self.asm.bind(ok);
                self.asm.li(dst, 0);
                return Ok(());
            }
            _ => {}
        }

        // User-defined function call
        let target_lbl = *self
            .fn_labels
            .get(name)
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        if args.len() > 8 {
            return Err(format!("call to '{}' has {} args (max 8)", name, args.len()));
        }

        // Push args right-to-left or evaluate left-to-right onto stack, then pop into a0..aN
        for a in args {
            self.emit_expr(a, A0)?;
            self.push_reg(A0);
        }
        for i in (0..args.len()).rev() {
            self.pop_reg(A0 + (i as u8));
        }
        self.asm.call(target_lbl);
        self.asm.mv(dst, A0);
        Ok(())
    }
}

fn enc_lui(rd: u8, imm20: u32) -> u32 {
    ((imm20 & 0xFFFFF) << 12) | ((rd as u32) << 7) | 0x37
}

fn enc_addi(rd: u8, rs1: u8, imm12: i32) -> u32 {
    (((imm12 as u32) & 0xFFF) << 20) | ((rs1 as u32) << 15) | ((rd as u32) << 7) | 0x13
}
