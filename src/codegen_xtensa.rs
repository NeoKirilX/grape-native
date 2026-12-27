//! GrapeLang (GL-26, .manda) -> Xtensa LX6/LX7 (CALL0 ABI) bare-metal codegen
//! for ESP32 (chip_id=0), ESP32-S2 (chip_id=2), and ESP32-S3 (chip_id=9).

use std::collections::HashMap;

use crate::ast::*;
use crate::codegen::BuildArtifacts;
use crate::esp_image::{align_up, build_elf32_xtensa, build_esp_bin, ChipSpec, Segment};
use crate::xtensa::*;

#[derive(Clone, Copy)]
struct LoopCtx {
    break_lbl: usize,
    cont_lbl: usize,
}

pub struct XtensaCodegen<'a> {
    spec: &'a ChipSpec,
    asm: XtensaAsm,
    data: Vec<u8>,
    str_cache: HashMap<String, u32>,
    globals: HashMap<String, (u32, Ty)>,
    fn_labels: HashMap<String, usize>,
    fn_rets: HashMap<String, Ty>,
    locals: HashMap<String, (u32, Ty)>, // positive offset from A15 (frame base)
    cur_frame: u32,
    loop_stack: Vec<LoopCtx>,
    cur_ret_lbl: usize,
    tmp_counter: usize,
    // Runtime helpers
    rt_udivmod: usize,
    rt_uart_putc: usize,
    rt_uart_puts: usize,
    rt_uart_print_i32: usize,
    rt_uart_print_bool: usize,
    rt_uart_getc: usize,
    rt_delay_us: usize,
    rt_assert_fail: usize,
    rt_halt: usize,
    // Data constants
    str_true: u32,
    str_false: u32,
    str_assert_fail: u32,
    str_crlf: u32,
    itoa_buf: u32,
}

impl<'a> XtensaCodegen<'a> {
    pub fn compile(prog: &Program, spec: &'a ChipSpec) -> Result<BuildArtifacts, String> {
        let mut cg = Self {
            spec,
            asm: XtensaAsm::new(),
            data: Vec::new(),
            str_cache: HashMap::new(),
            globals: HashMap::new(),
            fn_labels: HashMap::new(),
            fn_rets: HashMap::new(),
            locals: HashMap::new(),
            cur_frame: 0,
            loop_stack: Vec::new(),
            cur_ret_lbl: 0,
            tmp_counter: 0,
            rt_udivmod: 0,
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

    fn push_reg(&mut self, reg: u8) {
        self.asm.addi(A1, A1, -4);
        self.asm.s32i(reg, A1, 0);
    }

    fn pop_reg(&mut self, reg: u8) {
        self.asm.l32i(reg, A1, 0);
        self.asm.addi(A1, A1, 4);
    }

    fn add_imm32(&mut self, dst: u8, src: u8, imm: i32) {
        if (-128..=127).contains(&imm) {
            self.asm.addi(dst, src, imm);
        } else {
            self.asm.movi32(A11, imm as u32);
            self.asm.add(dst, src, A11);
        }
    }

    fn emit_program(&mut self, prog: &Program) -> Result<BuildArtifacts, String> {
        self.str_true = self.alloc_str("true");
        self.str_false = self.alloc_str("false");
        self.str_assert_fail = self.alloc_str("ASSERT FAIL\r\n");
        self.str_crlf = self.alloc_str("\r\n");
        self.itoa_buf = self.alloc_data_bytes(16);

        for g in &prog.globals {
            let off = self.alloc_data_word();
            self.globals.insert(g.name.clone(), (off, g.ty));
        }

        self.rt_udivmod = self.asm.new_label();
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

        self.emit_startup(prog)?;
        self.emit_runtime_helpers();

        for f in &prog.functions {
            self.emit_function(f)?;
        }

        let text_addr = self.spec.iram_base;
        let est = self.asm.estimated_total_bytes() as u32;
        let data_addr = if self.spec.alias_iram_dram {
            self.spec.dram_base + align_up(est, 4096)
        } else {
            self.spec.dram_base
        };

        let text = std::mem::take(&mut self.asm).finalize(data_addr)?;
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }

        let mut segments = vec![Segment {
            load_addr: text_addr,
            data: text.clone(),
        }];
        if !self.data.is_empty() {
            segments.push(Segment {
                load_addr: data_addr,
                data: self.data.clone(),
            });
        }

        let bin = build_esp_bin(self.spec, text_addr, &segments);
        let elf = build_elf32_xtensa(text_addr, text_addr, &text, data_addr, &self.data);

        Ok(BuildArtifacts {
            bin,
            elf,
            entry_addr: text_addr,
            text_addr,
            data_addr,
            text_bytes: text.len(),
            data_bytes: self.data.len(),
            functions: prog.functions.len(),
            globals: prog.globals.len(),
        })
    }

    fn emit_startup(&mut self, prog: &Program) -> Result<(), String> {
        // Mask interrupts and initialize stack pointer
        self.asm.rsil(A8, 15);
        self.asm.movi32(A1, self.spec.sp_top);
        self.asm.mov(A15, A1);

        // Disable RTC Watchdog + Super Watchdog (exact offsets differ slightly between ESP32 / S2 / S3)
        if self.spec.rtc_cntl_base != 0 {
            let rtc = self.spec.rtc_cntl_base;
            let (wdt_cfg0, wdt_prot, swd_conf, swd_prot) = match self.spec.chip_id {
                9 => (0x98u32, 0xB0u32, 0xB4u32, 0xB8u32), // ESP32-S3
                2 => (0x94u32, 0xACu32, 0xB0u32, 0xB4u32), // ESP32-S2
                _ => (0x8Cu32, 0xA4u32, 0x00u32, 0x00u32), // ESP32 (LX6, no SWD)
            };
            self.asm.movi32(A8, rtc);
            self.asm.movi32(A9, 0x50D8_3AA1);
            self.asm.s32i(A9, A8, wdt_prot);
            self.asm.movi(A9, 0);
            self.asm.s32i(A9, A8, wdt_cfg0);
            self.asm.s32i(A9, A8, wdt_prot);

            if swd_prot != 0 {
                self.asm.movi32(A9, 0x8F1D_312A);
                self.asm.s32i(A9, A8, swd_prot);
                self.asm.l32i(A9, A8, swd_conf);
                self.asm.movi32(A10, 1 << 30); // SWD_DISABLE
                self.asm.or(A9, A9, A10);
                self.asm.s32i(A9, A8, swd_conf);
                self.asm.movi(A9, 0);
                self.asm.s32i(A9, A8, swd_prot);
            }
        }

        // Disable TIMG0 Watchdog
        if self.spec.timg0_base != 0 {
            self.asm.movi32(A8, self.spec.timg0_base);
            self.asm.movi32(A9, 0x50D8_3AA1);
            self.asm.s32i(A9, A8, 0x64);
            self.asm.movi(A9, 0);
            self.asm.s32i(A9, A8, 0x48);
            self.asm.s32i(A9, A8, 0x64);
        }

        // Initialize globals
        self.locals.clear();
        for g in &prog.globals {
            self.emit_expr(&g.init, A2)?;
            let off = self.globals[&g.name].0;
            self.asm.la_data(A8, off);
            self.asm.s32i(A2, A8, 0);
        }

        // Call main()
        let main_lbl = self.fn_labels["main"];
        self.asm.call0(main_lbl);

        // Idle loop
        self.asm.bind(self.rt_halt);
        self.asm.waiti(0);
        self.asm.j(self.rt_halt);
        Ok(())
    }

    fn emit_runtime_helpers(&mut self) {
        let uart = self.spec.uart0_base;

        // rt_udivmod(a2 = num, a3 = den) -> a2 = quot, a3 = rem
        // Works on ALL Xtensa chips (including ESP32-S2 without hardware DIV32!)
        self.asm.align4_code();
        self.asm.bind(self.rt_udivmod);
        let div_zero = self.asm.new_label();
        let div_loop = self.asm.new_label();
        let div_skip = self.asm.new_label();
        self.asm.beqz(A3, div_zero);
        self.asm.movi(A8, 0); // quot
        self.asm.movi(A9, 0); // rem
        self.asm.movi(A10, 32); // bit count
        self.asm.bind(div_loop);
        // rem = (rem << 1) | ((num >> 31) & 1)
        self.asm.slli(A9, A9, 1);
        self.asm.srli(A11, A2, 15);
        self.asm.srli(A11, A11, 15);
        self.asm.srli(A11, A11, 1);
        self.asm.or(A9, A9, A11);
        self.asm.slli(A2, A2, 1);
        self.asm.slli(A8, A8, 1);
        self.asm.bltu(A9, A3, div_skip);
        self.asm.sub(A9, A9, A3);
        self.asm.addi(A8, A8, 1);
        self.asm.bind(div_skip);
        self.asm.addi(A10, A10, -1);
        self.asm.bnez(A10, div_loop);
        self.asm.mov(A2, A8);
        self.asm.mov(A3, A9);
        self.asm.ret();
        self.asm.bind(div_zero);
        self.asm.movi32(A2, 0xFFFF_FFFF);
        self.asm.movi(A3, 0);
        self.asm.ret();

        // rt_uart_putc(a2 = byte)
        self.asm.align4_code();
        self.asm.bind(self.rt_uart_putc);
        if uart != 0 {
            let wait_tx = self.asm.new_label();
            self.asm.movi32(A8, uart);
            self.asm.bind(wait_tx);
            self.asm.l32i(A9, A8, 0x1C); // UART_STATUS_REG
            self.asm.srli(A9, A9, 15);
            self.asm.srli(A9, A9, 1); // >> 16
            self.asm.movi32(A10, 0xFF);
            self.asm.and(A9, A9, A10);
            self.asm.movi(A10, 120);
            self.asm.bgeu(A9, A10, wait_tx);
            self.asm.movi(A9, 0xFF);
            self.asm.and(A9, A2, A9);
            self.asm.s32i(A9, A8, 0x00);
        }
        self.asm.ret();

        // rt_uart_getc() -> a2 (-1 if empty)
        self.asm.align4_code();
        self.asm.bind(self.rt_uart_getc);
        if uart != 0 {
            let empty = self.asm.new_label();
            self.asm.movi32(A8, uart);
            self.asm.l32i(A9, A8, 0x1C);
            self.asm.movi(A10, 0xFF);
            self.asm.and(A9, A9, A10);
            self.asm.beqz(A9, empty);
            self.asm.l32i(A2, A8, 0x00);
            self.asm.and(A2, A2, A10);
            self.asm.ret();
            self.asm.bind(empty);
        }
        self.asm.movi(A2, -1);
        self.asm.ret();

        // rt_uart_puts(a2 = cstr)
        self.asm.align4_code();
        self.asm.bind(self.rt_uart_puts);
        let puts_loop = self.asm.new_label();
        let puts_done = self.asm.new_label();
        self.push_reg(A0);
        self.push_reg(A12);
        self.asm.mov(A12, A2);
        self.asm.bind(puts_loop);
        self.asm.l8ui(A2, A12, 0);
        self.asm.beqz(A2, puts_done);
        self.asm.call0(self.rt_uart_putc);
        self.asm.addi(A12, A12, 1);
        self.asm.j(puts_loop);
        self.asm.bind(puts_done);
        self.pop_reg(A12);
        self.pop_reg(A0);
        self.asm.ret();

        // rt_uart_print_bool(a2 = bool)
        self.asm.align4_code();
        self.asm.bind(self.rt_uart_print_bool);
        let is_false = self.asm.new_label();
        let go_puts = self.asm.new_label();
        self.asm.beqz(A2, is_false);
        self.asm.la_data(A2, self.str_true);
        self.asm.j(go_puts);
        self.asm.bind(is_false);
        self.asm.la_data(A2, self.str_false);
        self.asm.bind(go_puts);
        self.asm.j(self.rt_uart_puts);

        // rt_uart_print_i32(a2 = signed i32)
        self.asm.align4_code();
        self.asm.bind(self.rt_uart_print_i32);
        let non_neg = self.asm.new_label();
        let digit_loop = self.asm.new_label();
        self.push_reg(A0);
        self.push_reg(A12);
        self.push_reg(A13);
        self.asm.mov(A12, A2);
        self.asm.movi(A8, 0);
        self.asm.bge(A12, A8, non_neg);
        self.asm.movi(A2, b'-' as i32);
        self.asm.call0(self.rt_uart_putc);
        self.asm.neg(A12, A12);
        self.asm.bind(non_neg);
        self.asm.la_data(A13, self.itoa_buf);
        self.asm.addi(A13, A13, 15);
        self.asm.movi(A8, 0);
        self.asm.s8i(A8, A13, 0);
        self.asm.bind(digit_loop);
        self.asm.addi(A13, A13, -1);
        self.asm.mov(A2, A12);
        self.asm.movi(A3, 10);
        self.asm.call0(self.rt_udivmod);
        self.asm.mov(A12, A2);
        self.asm.addi(A3, A3, b'0' as i32);
        self.asm.s8i(A3, A13, 0);
        self.asm.bnez(A12, digit_loop);
        self.asm.mov(A2, A13);
        self.asm.call0(self.rt_uart_puts);
        self.pop_reg(A13);
        self.pop_reg(A12);
        self.pop_reg(A0);
        self.asm.ret();

        // rt_delay_us(a2 = us)
        self.asm.align4_code();
        self.asm.bind(self.rt_delay_us);
        let d_loop = self.asm.new_label();
        let d_done = self.asm.new_label();
        self.asm.beqz(A2, d_done);
        let per_us = (self.spec.cpu_mhz / 4).max(1);
        self.asm.movi32(A8, per_us);
        self.asm.mull(A9, A2, A8);
        self.asm.beqz(A9, d_done);
        self.asm.bind(d_loop);
        self.asm.addi(A9, A9, -1);
        self.asm.bnez(A9, d_loop);
        self.asm.bind(d_done);
        self.asm.ret();

        // rt_assert_fail
        self.asm.align4_code();
        self.asm.bind(self.rt_assert_fail);
        self.asm.la_data(A2, self.str_assert_fail);
        self.asm.call0(self.rt_uart_puts);
        self.asm.break_(0, 0);
        self.asm.j(self.rt_halt);
    }

    fn emit_function(&mut self, f: &Function) -> Result<(), String> {
        if f.params.len() > 6 {
            return Err(format!(
                "function '{}' has {} params (max 6 on Xtensa CALL0)",
                f.name,
                f.params.len()
            ));
        }

        self.locals.clear();
        let mut local_count = 0u32;
        for p in &f.params {
            local_count += 1;
            self.locals.insert(p.name.clone(), (local_count * 4, p.ty));
        }
        let mut tmp_id = 0usize;
        Self::collect_locals(&f.body, &mut self.locals, &mut local_count, &mut tmp_id);

        // Layout relative to A15 (saved frame pointer):
        // [A15 + 0]       saved A0
        // [A15 + 4]       saved A15
        // [A15 + 8..]     locals (shifted by +4 relative to map entry above)
        let mut shifted = HashMap::new();
        for (k, (off, ty)) in &self.locals {
            shifted.insert(k.clone(), (off + 4, *ty));
        }
        self.locals = shifted;

        let raw = 8 + local_count * 4;
        let frame = (raw + 15) & !15;
        self.cur_frame = frame;

        let fn_lbl = self.fn_labels[&f.name];
        let ret_lbl = self.asm.new_label();
        self.cur_ret_lbl = ret_lbl;
        self.tmp_counter = 0;

        self.asm.align4_code();
        self.asm.bind(fn_lbl);
        self.add_imm32(A1, A1, -(frame as i32));
        self.asm.s32i(A0, A1, 0);
        self.asm.s32i(A15, A1, 4);
        self.asm.mov(A15, A1);

        for (i, p) in f.params.iter().enumerate() {
            let off = self.locals[&p.name].0;
            self.asm.s32i(A2 + (i as u8), A15, off);
        }

        for s in &f.body {
            self.emit_stmt(s)?;
        }

        self.asm.movi(A2, 0);
        self.asm.bind(ret_lbl);
        self.asm.mov(A1, A15);
        self.asm.l32i(A0, A1, 0);
        self.asm.l32i(A15, A1, 4);
        self.add_imm32(A1, A1, frame as i32);
        self.asm.ret();
        Ok(())
    }

    fn collect_locals(
        stmts: &[Stmt],
        map: &mut HashMap<String, (u32, Ty)>,
        count: &mut u32,
        tmp_id: &mut usize,
    ) {
        for s in stmts {
            match s {
                Stmt::VarDecl { name, ty, init, .. } => {
                    if !map.contains_key(name) {
                        *count += 1;
                        let inferred = ty.unwrap_or_else(|| match init {
                            Expr::Bool(_) => Ty::Bool,
                            Expr::Str(_) | Expr::FStr(_) => Ty::Str,
                            _ => Ty::I64,
                        });
                        map.insert(name.clone(), (*count * 4, inferred));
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
                Stmt::While { body, .. } => Self::collect_locals(body, map, count, tmp_id),
                Stmt::ForRange { var, body, .. } => {
                    if !map.contains_key(var) {
                        *count += 1;
                        map.insert(var.clone(), (*count * 4, Ty::I64));
                    }
                    let ename = format!("$for_end_{}", *tmp_id);
                    *tmp_id += 1;
                    *count += 1;
                    map.insert(ename, (*count * 4, Ty::I64));
                    Self::collect_locals(body, map, count, tmp_id);
                }
                _ => {}
            }
        }
    }

    fn expr_ty(&self, expr: &Expr) -> Ty {
        match expr {
            Expr::Bool(_) => Ty::Bool,
            Expr::Str(_) | Expr::FStr(_) => Ty::Str,
            Expr::Var(n) => self
                .locals
                .get(n)
                .map(|v| v.1)
                .or_else(|| self.globals.get(n).map(|v| v.1))
                .unwrap_or(Ty::I64),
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
            Expr::Call { name, .. } => self.fn_rets.get(name).copied().unwrap_or(Ty::I64),
            Expr::Ternary { then_e, .. } => self.expr_ty(then_e),
            _ => Ty::I64,
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        match stmt {
            Stmt::Pass => Ok(()),
            Stmt::VarDecl { name, ty, init, .. } => {
                self.emit_expr(init, A2)?;
                let off = self.locals[name].0;
                let final_ty = ty.unwrap_or_else(|| self.expr_ty(init));
                self.locals.insert(name.clone(), (off, final_ty));
                self.asm.s32i(A2, A15, off);
                Ok(())
            }
            Stmt::Assign { name, expr } => {
                self.emit_expr(expr, A2)?;
                if let Some(&(off, _)) = self.locals.get(name) {
                    self.asm.s32i(A2, A15, off);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(name) {
                    self.asm.la_data(A8, doff);
                    self.asm.s32i(A2, A8, 0);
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
                self.emit_expr(cond, A2)?;
                self.asm.beqz_far(A2, next_lbl);
                for s in then_body {
                    self.emit_stmt(s)?;
                }
                self.asm.j(end_lbl);
                self.asm.bind(next_lbl);

                for (ec, eb) in elifs {
                    next_lbl = self.asm.new_label();
                    self.emit_expr(ec, A2)?;
                    self.asm.beqz_far(A2, next_lbl);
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
                self.emit_expr(cond, A2)?;
                self.asm.beqz_far(A2, end_lbl);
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
                let ename = format!("$for_end_{}", self.tmp_counter);
                self.tmp_counter += 1;
                let end_off = self.locals[&ename].0;

                self.emit_expr(start, A2)?;
                self.asm.s32i(A2, A15, var_off);
                self.emit_expr(end, A2)?;
                self.asm.s32i(A2, A15, end_off);

                let cond_lbl = self.asm.new_label();
                let step_lbl = self.asm.new_label();
                let end_lbl = self.asm.new_label();
                let cont_ok = self.asm.new_label();
                self.loop_stack.push(LoopCtx {
                    break_lbl: end_lbl,
                    cont_lbl: step_lbl,
                });

                self.asm.bind(cond_lbl);
                self.asm.l32i(A8, A15, var_off);
                self.asm.l32i(A9, A15, end_off);
                if *inclusive {
                    // continue while var <= end  (i.e., exit if end < var)
                    self.asm.bge(A9, A8, cont_ok);
                    self.asm.j(end_lbl);
                } else {
                    self.asm.blt(A8, A9, cont_ok);
                    self.asm.j(end_lbl);
                }
                self.asm.bind(cont_ok);

                for s in body {
                    self.emit_stmt(s)?;
                }
                self.asm.bind(step_lbl);
                self.asm.l32i(A8, A15, var_off);
                self.asm.addi(A8, A8, 1);
                self.asm.s32i(A8, A15, var_off);
                self.asm.j(cond_lbl);
                self.asm.bind(end_lbl);
                self.loop_stack.pop();
                Ok(())
            }
            Stmt::Return(expr) => {
                if let Some(e) = expr {
                    self.emit_expr(e, A2)?;
                } else {
                    self.asm.movi(A2, 0);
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
                self.emit_expr(cond, A2)?;
                self.asm.bnez_far(A2, ok_lbl);
                self.asm.j(self.rt_assert_fail);
                self.asm.bind(ok_lbl);
                Ok(())
            }
            Stmt::Expr(e) => self.emit_expr(e, A2),
        }
    }

    fn emit_print_value(&mut self, expr: &Expr) -> Result<(), String> {
        match expr {
            Expr::FStr(parts) => {
                for p in parts {
                    match p {
                        FStrPart::Lit(s) => {
                            let off = self.alloc_str(s);
                            self.asm.la_data(A2, off);
                            self.asm.call0(self.rt_uart_puts);
                        }
                        FStrPart::Expr(inner) => self.emit_print_value(inner)?,
                    }
                }
                Ok(())
            }
            _ => {
                let ty = self.expr_ty(expr);
                self.emit_expr(expr, A2)?;
                match ty {
                    Ty::Str => self.asm.call0(self.rt_uart_puts),
                    Ty::Bool => self.asm.call0(self.rt_uart_print_bool),
                    _ => self.asm.call0(self.rt_uart_print_i32),
                }
                Ok(())
            }
        }
    }

    fn emit_signed_divrem(&mut self, num_reg: u8, den_reg: u8, want_rem: bool, dst: u8) {
        let num_pos = self.asm.new_label();
        let den_pos = self.asm.new_label();
        let no_neg = self.asm.new_label();
        self.push_reg(A12);
        self.push_reg(A13);
        self.asm.mov(A12, num_reg);
        self.asm.mov(A13, den_reg);
        // sign flag in A11
        self.asm.movi(A8, 0);
        let tmp_sign = A11;
        self.asm.movi(tmp_sign, 0);
        self.asm.bge(A12, A8, num_pos);
        self.asm.neg(A12, A12);
        self.asm.addi(tmp_sign, tmp_sign, 1);
        self.asm.bind(num_pos);
        if !want_rem {
            self.asm.bge(A13, A8, den_pos);
            self.asm.neg(A13, A13);
            self.asm.addi(tmp_sign, tmp_sign, 1);
            self.asm.bind(den_pos);
        } else {
            self.asm.bge(A13, A8, den_pos);
            self.asm.neg(A13, A13);
            self.asm.bind(den_pos);
        }
        self.push_reg(tmp_sign);
        self.asm.mov(A2, A12);
        self.asm.mov(A3, A13);
        self.asm.call0(self.rt_udivmod);
        self.pop_reg(tmp_sign);
        if want_rem {
            self.asm.mov(A8, A3);
        } else {
            self.asm.mov(A8, A2);
        }
        self.asm.movi(A9, 1);
        self.asm.and(tmp_sign, tmp_sign, A9);
        self.asm.beqz(tmp_sign, no_neg);
        self.asm.neg(A8, A8);
        self.asm.bind(no_neg);
        self.asm.mov(dst, A8);
        self.pop_reg(A13);
        self.pop_reg(A12);
    }

    fn emit_cmp(&mut self, op: BinOp, lhs: u8, rhs: u8, dst: u8) {
        let t_lbl = self.asm.new_label();
        let done_lbl = self.asm.new_label();
        match op {
            BinOp::Eq => self.asm.beq(lhs, rhs, t_lbl),
            BinOp::Neq => self.asm.bne(lhs, rhs, t_lbl),
            BinOp::Lt => self.asm.blt(lhs, rhs, t_lbl),
            BinOp::Ge => self.asm.bge(lhs, rhs, t_lbl),
            BinOp::Gt => self.asm.blt(rhs, lhs, t_lbl),
            BinOp::Le => self.asm.bge(rhs, lhs, t_lbl),
            _ => unreachable!(),
        }
        self.asm.movi(dst, 0);
        self.asm.j(done_lbl);
        self.asm.bind(t_lbl);
        self.asm.movi(dst, 1);
        self.asm.bind(done_lbl);
    }

    fn emit_expr(&mut self, expr: &Expr, dst: u8) -> Result<(), String> {
        match expr {
            Expr::Int(v) => {
                self.asm.movi32(dst, (*v as i32) as u32);
                Ok(())
            }
            Expr::Bool(b) => {
                self.asm.movi(dst, if *b { 1 } else { 0 });
                Ok(())
            }
            Expr::Str(s) => {
                let off = self.alloc_str(s);
                self.asm.la_data(dst, off);
                Ok(())
            }
            Expr::FStr(parts) => {
                let mut off = self.alloc_str("");
                for p in parts {
                    if let FStrPart::Lit(s) = p {
                        off = self.alloc_str(s);
                    }
                }
                self.asm.la_data(dst, off);
                Ok(())
            }
            Expr::Var(name) => {
                if let Some(&(off, _)) = self.locals.get(name) {
                    self.asm.l32i(dst, A15, off);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(name) {
                    self.asm.la_data(A8, doff);
                    self.asm.l32i(dst, A8, 0);
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", name))
                }
            }
            Expr::Unary { op, expr: inner } => {
                self.emit_expr(inner, dst)?;
                match op {
                    UnOp::Neg => self.asm.neg(dst, dst),
                    UnOp::Not => {
                        let z = self.asm.new_label();
                        let e = self.asm.new_label();
                        self.asm.beqz(dst, z);
                        self.asm.movi(dst, 0);
                        self.asm.j(e);
                        self.asm.bind(z);
                        self.asm.movi(dst, 1);
                        self.asm.bind(e);
                    }
                    UnOp::BitNot => {
                        self.asm.movi(A8, -1);
                        self.asm.xor(dst, dst, A8);
                    }
                }
                Ok(())
            }
            Expr::Ternary {
                cond,
                then_e,
                else_e,
            } => {
                let e_lbl = self.asm.new_label();
                let done_lbl = self.asm.new_label();
                self.emit_expr(cond, A2)?;
                self.asm.beqz_far(A2, e_lbl);
                self.emit_expr(then_e, dst)?;
                self.asm.j(done_lbl);
                self.asm.bind(e_lbl);
                self.emit_expr(else_e, dst)?;
                self.asm.bind(done_lbl);
                Ok(())
            }
            Expr::Bin { op, lhs, rhs } => {
                if *op == BinOp::And {
                    let f_lbl = self.asm.new_label();
                    let t_lbl = self.asm.new_label();
                    let end_lbl = self.asm.new_label();
                    self.emit_expr(lhs, A2)?;
                    self.asm.beqz_far(A2, f_lbl);
                    self.emit_expr(rhs, A2)?;
                    self.asm.bnez_far(A2, t_lbl);
                    self.asm.bind(f_lbl);
                    self.asm.movi(dst, 0);
                    self.asm.j(end_lbl);
                    self.asm.bind(t_lbl);
                    self.asm.movi(dst, 1);
                    self.asm.bind(end_lbl);
                    return Ok(());
                }
                if *op == BinOp::Or {
                    let t_lbl = self.asm.new_label();
                    let f_lbl = self.asm.new_label();
                    let end_lbl = self.asm.new_label();
                    self.emit_expr(lhs, A2)?;
                    self.asm.bnez_far(A2, t_lbl);
                    self.emit_expr(rhs, A2)?;
                    self.asm.beqz_far(A2, f_lbl);
                    self.asm.bind(t_lbl);
                    self.asm.movi(dst, 1);
                    self.asm.j(end_lbl);
                    self.asm.bind(f_lbl);
                    self.asm.movi(dst, 0);
                    self.asm.bind(end_lbl);
                    return Ok(());
                }

                self.emit_expr(lhs, A2)?;
                self.push_reg(A2);
                self.emit_expr(rhs, A9)?;
                self.pop_reg(A8);
                match op {
                    BinOp::Add => self.asm.add(dst, A8, A9),
                    BinOp::Sub => self.asm.sub(dst, A8, A9),
                    BinOp::Mul => self.asm.mull(dst, A8, A9),
                    BinOp::Div => self.emit_signed_divrem(A8, A9, false, dst),
                    BinOp::Rem => self.emit_signed_divrem(A8, A9, true, dst),
                    BinOp::BitAnd => self.asm.and(dst, A8, A9),
                    BinOp::BitOr => self.asm.or(dst, A8, A9),
                    BinOp::BitXor => self.asm.xor(dst, A8, A9),
                    BinOp::Shl => {
                        self.asm.ssl(A9);
                        self.asm.sll(dst, A8);
                    }
                    BinOp::Shr => {
                        self.asm.ssr(A9);
                        self.asm.sra(dst, A8);
                    }
                    BinOp::UShr => {
                        self.asm.ssr(A9);
                        self.asm.srl(dst, A8);
                    }
                    BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.emit_cmp(*op, A8, A9, dst);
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
                        self.asm.movi(A2, b' ' as i32);
                        self.asm.call0(self.rt_uart_putc);
                    }
                    self.emit_print_value(a)?;
                }
                if name.ends_with("println") {
                    self.asm.la_data(A2, self.str_crlf);
                    self.asm.call0(self.rt_uart_puts);
                }
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "uart_write" | "uart_putc" => {
                if args.len() != 1 {
                    return Err(format!("{}() expects 1 argument", name));
                }
                self.emit_expr(&args[0], A2)?;
                self.asm.call0(self.rt_uart_putc);
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "uart_read" | "uart_getc" => {
                self.asm.call0(self.rt_uart_getc);
                self.asm.mov(dst, A2);
                return Ok(());
            }
            "gpio_mode" => {
                if args.len() != 2 {
                    return Err("gpio_mode(pin, is_output) expects 2 arguments".to_string());
                }
                self.emit_expr(&args[0], A2)?;
                self.push_reg(A2);
                self.emit_expr(&args[1], A9)?; // mode
                self.pop_reg(A8); // pin

                if self.spec.gpio_base != 0 {
                    // Use bank 0 (pins 0..31)
                    let set_lbl = self.asm.new_label();
                    let done_lbl = self.asm.new_label();
                    self.asm.movi(A10, 1);
                    self.asm.ssl(A8);
                    self.asm.sll(A10, A10);
                    self.asm.movi32(A11, self.spec.gpio_base);
                    self.asm.bnez(A9, set_lbl);
                    self.asm.s32i(A10, A11, 0x28); // ENABLE_W1TC
                    self.asm.j(done_lbl);
                    self.asm.bind(set_lbl);
                    self.asm.s32i(A10, A11, 0x24); // ENABLE_W1TS
                    self.asm.bind(done_lbl);
                }
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "gpio_write" => {
                if args.len() != 2 {
                    return Err("gpio_write(pin, level) expects 2 arguments".to_string());
                }
                self.emit_expr(&args[0], A2)?;
                self.push_reg(A2);
                self.emit_expr(&args[1], A9)?; // level
                self.pop_reg(A8); // pin

                if self.spec.gpio_base != 0 {
                    let hi_lbl = self.asm.new_label();
                    let done_lbl = self.asm.new_label();
                    self.asm.movi(A10, 1);
                    self.asm.ssl(A8);
                    self.asm.sll(A10, A10);
                    self.asm.movi32(A11, self.spec.gpio_base);
                    self.asm.bnez(A9, hi_lbl);
                    self.asm.s32i(A10, A11, 0x0C); // OUT_W1TC
                    self.asm.j(done_lbl);
                    self.asm.bind(hi_lbl);
                    self.asm.s32i(A10, A11, 0x08); // OUT_W1TS
                    self.asm.bind(done_lbl);
                }
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "gpio_read" => {
                if args.len() != 1 {
                    return Err("gpio_read(pin) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], A8)?;
                if self.spec.gpio_base != 0 {
                    self.asm.movi32(A9, self.spec.gpio_base);
                    self.asm.l32i(A10, A9, 0x3C); // GPIO_IN
                    self.asm.ssr(A8);
                    self.asm.srl(A10, A10);
                    self.asm.movi(A11, 1);
                    self.asm.and(dst, A10, A11);
                } else {
                    self.asm.movi(dst, 0);
                }
                return Ok(());
            }
            "delay_ms" => {
                if args.len() != 1 {
                    return Err("delay_ms(ms) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], A2)?;
                self.asm.movi(A8, 1000);
                self.asm.mull(A2, A2, A8);
                self.asm.call0(self.rt_delay_us);
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "delay_us" => {
                if args.len() != 1 {
                    return Err("delay_us(us) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], A2)?;
                self.asm.call0(self.rt_delay_us);
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "mmio_read" => {
                if args.len() != 1 {
                    return Err("mmio_read(addr) expects 1 argument".to_string());
                }
                self.emit_expr(&args[0], A8)?;
                self.asm.l32i(dst, A8, 0);
                return Ok(());
            }
            "mmio_write" => {
                if args.len() != 2 {
                    return Err("mmio_write(addr, value) expects 2 arguments".to_string());
                }
                self.emit_expr(&args[0], A2)?;
                self.push_reg(A2);
                self.emit_expr(&args[1], A9)?;
                self.pop_reg(A8);
                self.asm.s32i(A9, A8, 0);
                self.asm.movi(dst, 0);
                return Ok(());
            }
            "abs" => {
                if args.len() != 1 {
                    return Err("abs(x) expects 1 argument".to_string());
                }
                let done = self.asm.new_label();
                self.emit_expr(&args[0], A2)?;
                self.asm.movi(A8, 0);
                self.asm.bge(A2, A8, done);
                self.asm.neg(A2, A2);
                self.asm.bind(done);
                self.asm.mov(dst, A2);
                return Ok(());
            }
            "min" => {
                if args.len() != 2 {
                    return Err("min(a, b) expects 2 arguments".to_string());
                }
                let done = self.asm.new_label();
                self.emit_expr(&args[0], A2)?;
                self.push_reg(A2);
                self.emit_expr(&args[1], A9)?;
                self.pop_reg(A8);
                self.asm.mov(A2, A8);
                self.asm.blt(A8, A9, done);
                self.asm.mov(A2, A9);
                self.asm.bind(done);
                self.asm.mov(dst, A2);
                return Ok(());
            }
            "max" => {
                if args.len() != 2 {
                    return Err("max(a, b) expects 2 arguments".to_string());
                }
                let done = self.asm.new_label();
                self.emit_expr(&args[0], A2)?;
                self.push_reg(A2);
                self.emit_expr(&args[1], A9)?;
                self.pop_reg(A8);
                self.asm.mov(A2, A8);
                self.asm.bge(A8, A9, done);
                self.asm.mov(A2, A9);
                self.asm.bind(done);
                self.asm.mov(dst, A2);
                return Ok(());
            }
            "assert" => {
                if args.len() != 1 {
                    return Err("assert(cond) expects 1 argument".to_string());
                }
                let ok = self.asm.new_label();
                self.emit_expr(&args[0], A2)?;
                self.asm.bnez_far(A2, ok);
                self.asm.j(self.rt_assert_fail);
                self.asm.bind(ok);
                self.asm.movi(dst, 0);
                return Ok(());
            }
            _ => {}
        }

        let target_lbl = *self
            .fn_labels
            .get(name)
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        if args.len() > 6 {
            return Err(format!("call to '{}' has {} args (max 6 on Xtensa CALL0)", name, args.len()));
        }
        for a in args {
            self.emit_expr(a, A2)?;
            self.push_reg(A2);
        }
        for i in (0..args.len()).rev() {
            self.pop_reg(A2 + (i as u8));
        }
        self.asm.call0(target_lbl);
        self.asm.mov(dst, A2);
        Ok(())
    }
}
