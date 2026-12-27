//! Direct GrapeLang (GL-26, .manda) -> static Linux AArch64 (ARM64) ELF64 codegen.
//! Zero libc, zero external linker — raw Linux syscalls (`svc #0`).

use std::collections::HashMap;

use crate::ast::*;
use crate::elf64::{align_up, build_elf64, BASE_VADDR, EM_AARCH64};
use crate::x64_linux::LinuxBuild;

// AArch64 register numbers
const X0: u8 = 0;
const X1: u8 = 1;
const X2: u8 = 2;
const X8: u8 = 8; // syscall number
const X9: u8 = 9;
const X10: u8 = 10;
const X11: u8 = 11;
const X12: u8 = 12;
const X19: u8 = 19;
const X20: u8 = 20;
const FP: u8 = 29;
const LR: u8 = 30;
const SP: u8 = 31;

struct A64 {
    code: Vec<u8>,
    labels: Vec<Option<usize>>,
    b_fixups: Vec<(usize, usize)>,   // (off, label) for B / BL / CBZ / CBNZ / B.cond
    lit_fixups: Vec<(usize, u32)>,   // (off_of_4_movs, data_off)
}

impl A64 {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            labels: Vec::new(),
            b_fixups: Vec::new(),
            lit_fixups: Vec::new(),
        }
    }
    fn new_label(&mut self) -> usize {
        let id = self.labels.len();
        self.labels.push(None);
        id
    }
    fn bind(&mut self, l: usize) {
        self.labels[l] = Some(self.code.len());
    }
    fn emit32(&mut self, insn: u32) {
        self.code.extend_from_slice(&insn.to_le_bytes());
    }
    fn patch32(&mut self, off: usize, insn: u32) {
        self.code[off..off + 4].copy_from_slice(&insn.to_le_bytes());
    }
    fn read32(&self, off: usize) -> u32 {
        u32::from_le_bytes([
            self.code[off],
            self.code[off + 1],
            self.code[off + 2],
            self.code[off + 3],
        ])
    }
    fn movz(&mut self, rd: u8, imm16: u16, shift: u8) {
        let hw = ((shift / 16) as u32) & 3;
        self.emit32(0xD280_0000 | (hw << 21) | ((imm16 as u32) << 5) | (rd as u32));
    }
    fn movk(&mut self, rd: u8, imm16: u16, shift: u8) {
        let hw = ((shift / 16) as u32) & 3;
        self.emit32(0xF280_0000 | (hw << 21) | ((imm16 as u32) << 5) | (rd as u32));
    }
    fn mov_imm64(&mut self, rd: u8, val: u64) {
        self.movz(rd, val as u16, 0);
        if (val >> 16) & 0xFFFF != 0 { self.movk(rd, (val >> 16) as u16, 16); }
        if (val >> 32) & 0xFFFF != 0 { self.movk(rd, (val >> 32) as u16, 32); }
        if (val >> 48) & 0xFFFF != 0 { self.movk(rd, (val >> 48) as u16, 48); }
    }
    fn mov_data_addr(&mut self, rd: u8, doff: u32) {
        let off = self.code.len();
        self.movz(rd, 0, 0);
        self.movk(rd, 0, 16);
        self.movk(rd, 0, 32);
        self.movk(rd, 0, 48);
        self.lit_fixups.push((off, doff));
    }
    fn mov_rr(&mut self, rd: u8, rm: u8) {
        if rd == SP || rm == SP {
            self.add_imm(rd, rm, 0);
        } else {
            self.emit32(0xAA00_03E0 | ((rm as u32) << 16) | (rd as u32));
        }
    }
    fn add_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x8B00_0000 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn sub_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0xCB00_0000 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn mul_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x9B00_7C00 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn sdiv_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x9AC0_0C00 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn udiv_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x9AC0_0800 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn msub(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
        self.emit32(0x9B00_8000 | ((rm as u32) << 16) | ((ra as u32) << 10) | ((rn as u32) << 5) | (rd as u32));
    }
    fn and_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x8A00_0000 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn orr_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0xAA00_0000 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn eor_rr(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0xCA00_0000 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn lslv(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x9AC0_2000 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn lsrv(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x9AC0_2400 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn asrv(&mut self, rd: u8, rn: u8, rm: u8) {
        self.emit32(0x9AC0_2800 | ((rm as u32) << 16) | ((rn as u32) << 5) | (rd as u32));
    }
    fn add_imm(&mut self, rd: u8, rn: u8, imm12: u16) {
        self.emit32(0x9100_0000 | ((imm12 as u32 & 0xFFF) << 10) | ((rn as u32) << 5) | (rd as u32));
    }
    fn sub_imm(&mut self, rd: u8, rn: u8, imm12: u16) {
        self.emit32(0xD100_0000 | ((imm12 as u32 & 0xFFF) << 10) | ((rn as u32) << 5) | (rd as u32));
    }
    fn cmp_rr(&mut self, rn: u8, rm: u8) {
        self.emit32(0xEB00_001F | ((rm as u32) << 16) | ((rn as u32) << 5));
    }
    fn cset(&mut self, rd: u8, cond: u8) {
        // csinc rd, xzr, xzr, invert(cond)
        let inv = (cond ^ 1) as u32;
        self.emit32(0x9A9F_07E0 | (inv << 12) | (rd as u32));
    }
    fn ldr(&mut self, rt: u8, rn: u8, off_bytes: u32) {
        let imm12 = (off_bytes >> 3) & 0xFFF;
        self.emit32(0xF940_0000 | (imm12 << 10) | ((rn as u32) << 5) | (rt as u32));
    }
    fn str(&mut self, rt: u8, rn: u8, off_bytes: u32) {
        let imm12 = (off_bytes >> 3) & 0xFFF;
        self.emit32(0xF900_0000 | (imm12 << 10) | ((rn as u32) << 5) | (rt as u32));
    }
    fn ldrb(&mut self, rt: u8, rn: u8, off_bytes: u32) {
        self.emit32(0x3940_0000 | ((off_bytes & 0xFFF) << 10) | ((rn as u32) << 5) | (rt as u32));
    }
    fn strb(&mut self, rt: u8, rn: u8, off_bytes: u32) {
        self.emit32(0x3900_0000 | ((off_bytes & 0xFFF) << 10) | ((rn as u32) << 5) | (rt as u32));
    }
    fn stp_pre(&mut self, rt: u8, rt2: u8, rn: u8, off_bytes: i32) {
        let imm7 = ((off_bytes >> 3) as u32) & 0x7F;
        self.emit32(0xA980_0000 | (imm7 << 15) | ((rt2 as u32) << 10) | ((rn as u32) << 5) | (rt as u32));
    }
    fn ldp_post(&mut self, rt: u8, rt2: u8, rn: u8, off_bytes: i32) {
        let imm7 = ((off_bytes >> 3) as u32) & 0x7F;
        self.emit32(0xA8C0_0000 | (imm7 << 15) | ((rt2 as u32) << 10) | ((rn as u32) << 5) | (rt as u32));
    }
    fn push(&mut self, r: u8) {
        self.sub_imm(SP, SP, 16);
        self.str(r, SP, 0);
    }
    fn pop(&mut self, r: u8) {
        self.ldr(r, SP, 0);
        self.add_imm(SP, SP, 16);
    }
    fn b(&mut self, l: usize) {
        let o = self.code.len();
        self.emit32(0x1400_0000);
        self.b_fixups.push((o, l));
    }
    fn bl(&mut self, l: usize) {
        let o = self.code.len();
        self.emit32(0x9400_0000);
        self.b_fixups.push((o, l));
    }
    fn cbz(&mut self, rt: u8, l: usize) {
        let o = self.code.len();
        self.emit32(0xB400_0000 | (rt as u32));
        self.b_fixups.push((o, l));
    }
    fn cbnz(&mut self, rt: u8, l: usize) {
        let o = self.code.len();
        self.emit32(0xB500_0000 | (rt as u32));
        self.b_fixups.push((o, l));
    }
    fn b_cond(&mut self, cond: u8, l: usize) {
        let o = self.code.len();
        self.emit32(0x5400_0000 | (cond as u32 & 0xF));
        self.b_fixups.push((o, l));
    }
    fn ret(&mut self) {
        self.emit32(0xD65F_03C0);
    }
    fn svc(&mut self) {
        self.emit32(0xD400_0001);
    }
    fn finalize(mut self, data_vaddr: u64) -> Result<Vec<u8>, String> {
        for (o, l) in self.b_fixups.clone() {
            let tgt = self.labels[l].ok_or_else(|| format!("unbound a64 label {}", l))?;
            let rel = ((tgt as i64) - (o as i64)) >> 2;
            let insn = self.read32(o);
            if (insn & 0x7C00_0000) == 0x1400_0000 {
                // B / BL (imm26)
                self.patch32(o, (insn & 0xFC00_0000) | ((rel as u32) & 0x03FF_FFFF));
            } else {
                // CBZ / CBNZ / B.cond (imm19 << 5)
                self.patch32(o, (insn & 0xFF00_001F) | (((rel as u32) & 0x7FFFF) << 5));
            }
        }
        for (o, doff) in self.lit_fixups.clone() {
            let addr = data_vaddr.wrapping_add(doff as u64);
            let rd = self.read32(o) & 0x1F;
            self.patch32(o, 0xD280_0000 | (((addr as u16) as u32) << 5) | rd);
            self.patch32(o + 4, 0xF2A0_0000 | ((((addr >> 16) as u16) as u32) << 5) | rd);
            self.patch32(o + 8, 0xF2C0_0000 | ((((addr >> 32) as u16) as u32) << 5) | rd);
            self.patch32(o + 12, 0xF2E0_0000 | ((((addr >> 48) as u16) as u32) << 5) | rd);
        }
        Ok(self.code)
    }
}

pub struct Arm64LinuxCodegen {
    asm: A64,
    data: Vec<u8>,
    str_cache: HashMap<String, u32>,
    globals: HashMap<String, (u32, Ty)>,
    fn_labels: HashMap<String, usize>,
    fn_rets: HashMap<String, Ty>,
    locals: HashMap<String, (u32, Ty)>, // positive offset from FP
    loops: Vec<(usize, usize)>,
    cur_ret: usize,
    tmp_id: usize,
    rt_write_cstr: usize,
    rt_print_i64: usize,
    rt_print_bool: usize,
    rt_assert_fail: usize,
    str_true: u32,
    str_false: u32,
    str_nl: u32,
    str_assert: u32,
    itoa_buf: u32,
    timespec_buf: u32,
}

impl Arm64LinuxCodegen {
    pub fn compile(prog: &Program) -> Result<LinuxBuild, String> {
        let mut cg = Self {
            asm: A64::new(),
            data: Vec::new(),
            str_cache: HashMap::new(),
            globals: HashMap::new(),
            fn_labels: HashMap::new(),
            fn_rets: HashMap::new(),
            locals: HashMap::new(),
            loops: Vec::new(),
            cur_ret: 0,
            tmp_id: 0,
            rt_write_cstr: 0,
            rt_print_i64: 0,
            rt_print_bool: 0,
            rt_assert_fail: 0,
            str_true: 0,
            str_false: 0,
            str_nl: 0,
            str_assert: 0,
            itoa_buf: 0,
            timespec_buf: 0,
        };
        cg.build(prog)
    }

    fn alloc_str(&mut self, s: &str) -> u32 {
        if let Some(&o) = self.str_cache.get(s) {
            return o;
        }
        let o = self.data.len() as u32;
        self.data.extend_from_slice(s.as_bytes());
        self.data.push(0);
        self.str_cache.insert(s.to_string(), o);
        o
    }

    fn alloc_bytes(&mut self, n: usize) -> u32 {
        while self.data.len() % 8 != 0 {
            self.data.push(0);
        }
        let o = self.data.len() as u32;
        self.data.resize(self.data.len() + n, 0);
        o
    }

    fn build(&mut self, prog: &Program) -> Result<LinuxBuild, String> {
        self.str_true = self.alloc_str("true");
        self.str_false = self.alloc_str("false");
        self.str_nl = self.alloc_str("\n");
        self.str_assert = self.alloc_str("ASSERT FAIL\n");
        self.itoa_buf = self.alloc_bytes(32);
        self.timespec_buf = self.alloc_bytes(16);

        for g in &prog.globals {
            let off = self.alloc_bytes(8);
            self.globals.insert(g.name.clone(), (off, g.ty));
        }

        self.rt_write_cstr = self.asm.new_label();
        self.rt_print_i64 = self.asm.new_label();
        self.rt_print_bool = self.asm.new_label();
        self.rt_assert_fail = self.asm.new_label();

        for f in &prog.functions {
            let lbl = self.asm.new_label();
            self.fn_labels.insert(f.name.clone(), lbl);
            self.fn_rets.insert(f.name.clone(), f.ret);
        }
        if !self.fn_labels.contains_key("main") {
            return Err("missing entry function `fn main():`".to_string());
        }

        // _start
        self.asm.mov_rr(FP, SP);
        self.locals.clear();
        for g in &prog.globals {
            self.emit_expr(&g.init)?;
            let off = self.globals[&g.name].0;
            self.asm.mov_data_addr(X9, off);
            self.asm.str(X0, X9, 0);
        }
        let main_lbl = self.fn_labels["main"];
        self.asm.bl(main_lbl);
        self.asm.mov_imm64(X8, 93); // exit
        self.asm.svc();

        self.emit_runtime();
        for f in &prog.functions {
            self.emit_fn(f)?;
        }

        let text_vaddr = BASE_VADDR;
        let data_vaddr = text_vaddr + align_up(self.asm.code.len() as u64, 0x1000);
        let text = std::mem::replace(&mut self.asm, A64::new()).finalize(data_vaddr)?;
        let elf = build_elf64(EM_AARCH64, &text, &self.data, text_vaddr, data_vaddr, 0);

        Ok(LinuxBuild {
            elf,
            text_bytes: text.len(),
            data_bytes: self.data.len(),
            functions: prog.functions.len(),
            globals: prog.globals.len(),
        })
    }

    fn emit_runtime(&mut self) {
        // rt_write_cstr(x0 = ptr)
        self.asm.bind(self.rt_write_cstr);
        let lp = self.asm.new_label();
        let done = self.asm.new_label();
        self.asm.mov_rr(X1, X0);
        self.asm.mov_imm64(X2, 0);
        self.asm.bind(lp);
        self.asm.add_rr(X9, X1, X2);
        self.asm.ldrb(X10, X9, 0);
        self.asm.cbz(X10, done);
        self.asm.add_imm(X2, X2, 1);
        self.asm.b(lp);
        self.asm.bind(done);
        self.asm.mov_imm64(X0, 1); // stdout
        self.asm.mov_imm64(X8, 64); // write
        self.asm.svc();
        self.asm.ret();

        // rt_print_bool(x0 = bool)
        self.asm.bind(self.rt_print_bool);
        let is_f = self.asm.new_label();
        let go = self.asm.new_label();
        self.asm.cbz(X0, is_f);
        self.asm.mov_data_addr(X0, self.str_true);
        self.asm.b(go);
        self.asm.bind(is_f);
        self.asm.mov_data_addr(X0, self.str_false);
        self.asm.bind(go);
        self.asm.b(self.rt_write_cstr);

        // rt_print_i64(x0 = signed i64)
        self.asm.bind(self.rt_print_i64);
        let non_neg = self.asm.new_label();
        let dloop = self.asm.new_label();
        let no_neg = self.asm.new_label();
        self.asm.stp_pre(FP, LR, SP, -16);
        self.asm.stp_pre(X19, X20, SP, -16);
        self.asm.mov_rr(X19, X0);
        self.asm.mov_imm64(X20, 0);
        self.asm.cmp_rr(X19, 31); // xzr
        self.asm.b_cond(10, non_neg); // GE
        self.asm.sub_rr(X19, 31, X19);
        self.asm.mov_imm64(X20, 1);
        self.asm.bind(non_neg);
        self.asm.mov_data_addr(X9, self.itoa_buf);
        self.asm.add_imm(X9, X9, 31);
        self.asm.strb(31, X9, 0);
        self.asm.mov_imm64(X10, 10);
        self.asm.bind(dloop);
        self.asm.sub_imm(X9, X9, 1);
        self.asm.udiv_rr(X11, X19, X10);
        self.asm.msub(X12, X11, X10, X19); // rem
        self.asm.add_imm(X12, X12, b'0' as u16);
        self.asm.strb(X12, X9, 0);
        self.asm.mov_rr(X19, X11);
        self.asm.cbnz(X19, dloop);
        self.asm.cbz(X20, no_neg);
        self.asm.sub_imm(X9, X9, 1);
        self.asm.mov_imm64(X12, b'-' as u64);
        self.asm.strb(X12, X9, 0);
        self.asm.bind(no_neg);
        self.asm.mov_rr(X0, X9);
        self.asm.bl(self.rt_write_cstr);
        self.asm.ldp_post(X19, X20, SP, 16);
        self.asm.ldp_post(FP, LR, SP, 16);
        self.asm.ret();

        // rt_assert_fail
        self.asm.bind(self.rt_assert_fail);
        self.asm.mov_data_addr(X0, self.str_assert);
        self.asm.bl(self.rt_write_cstr);
        self.asm.mov_imm64(X0, 1);
        self.asm.mov_imm64(X8, 93);
        self.asm.svc();
    }

    fn emit_fn(&mut self, f: &Function) -> Result<(), String> {
        if f.params.len() > 8 {
            return Err(format!("function '{}' has {} params (max 8)", f.name, f.params.len()));
        }
        self.locals.clear();
        let mut count = 0u32;
        for p in &f.params {
            count += 1;
            self.locals.insert(p.name.clone(), (16 + (count - 1) * 8, p.ty));
        }
        let mut tid = 0usize;
        Self::collect_locals(&f.body, &mut self.locals, &mut count, &mut tid);
        let frame = ((16 + count * 8 + 15) & !15).max(16) as u16;

        let lbl = self.fn_labels[&f.name];
        let ret_lbl = self.asm.new_label();
        self.cur_ret = ret_lbl;
        self.tmp_id = 0;

        self.asm.bind(lbl);
        self.asm.sub_imm(SP, SP, frame);
        self.asm.str(FP, SP, 0);
        self.asm.str(LR, SP, 8);
        self.asm.mov_rr(FP, SP);

        for (i, p) in f.params.iter().enumerate() {
            let off = self.locals[&p.name].0;
            self.asm.str(i as u8, FP, off);
        }

        for s in &f.body {
            self.emit_stmt(s)?;
        }
        self.asm.mov_imm64(X0, 0);
        self.asm.bind(ret_lbl);
        self.asm.mov_rr(SP, FP);
        self.asm.ldr(FP, SP, 0);
        self.asm.ldr(LR, SP, 8);
        self.asm.add_imm(SP, SP, frame);
        self.asm.ret();
        Ok(())
    }

    fn collect_locals(stmts: &[Stmt], map: &mut HashMap<String, (u32, Ty)>, count: &mut u32, tid: &mut usize) {
        for s in stmts {
            match s {
                Stmt::VarDecl { name, ty, init, .. } => {
                    if !map.contains_key(name) {
                        *count += 1;
                        let inf = ty.unwrap_or_else(|| match init {
                            Expr::Bool(_) => Ty::Bool,
                            Expr::Str(_) | Expr::FStr(_) => Ty::Str,
                            _ => Ty::I64,
                        });
                        map.insert(name.clone(), (16 + (*count - 1) * 8, inf));
                    }
                }
                Stmt::If { then_body, elifs, else_body, .. } => {
                    Self::collect_locals(then_body, map, count, tid);
                    for (_, b) in elifs { Self::collect_locals(b, map, count, tid); }
                    Self::collect_locals(else_body, map, count, tid);
                }
                Stmt::While { body, .. } => Self::collect_locals(body, map, count, tid),
                Stmt::ForRange { var, body, .. } => {
                    if !map.contains_key(var) {
                        *count += 1;
                        map.insert(var.clone(), (16 + (*count - 1) * 8, Ty::I64));
                    }
                    *count += 1;
                    map.insert(format!("$fe_{}", *tid), (16 + (*count - 1) * 8, Ty::I64));
                    *tid += 1;
                    Self::collect_locals(body, map, count, tid);
                }
                _ => {}
            }
        }
    }

    fn expr_ty(&self, e: &Expr) -> Ty {
        match e {
            Expr::Bool(_) => Ty::Bool,
            Expr::Str(_) | Expr::FStr(_) => Ty::Str,
            Expr::Var(n) => self.locals.get(n).map(|v| v.1).or_else(|| self.globals.get(n).map(|v| v.1)).unwrap_or(Ty::I64),
            Expr::Unary { op: UnOp::Not, .. } => Ty::Bool,
            Expr::Bin { op, .. } => match op {
                BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or => Ty::Bool,
                _ => Ty::I64,
            },
            Expr::Call { name, .. } => self.fn_rets.get(name).copied().unwrap_or(Ty::I64),
            Expr::Ternary { then_e, .. } => self.expr_ty(then_e),
            _ => Ty::I64,
        }
    }

    fn emit_stmt(&mut self, s: &Stmt) -> Result<(), String> {
        match s {
            Stmt::Pass => Ok(()),
            Stmt::VarDecl { name, ty, init, .. } => {
                self.emit_expr(init)?;
                let off = self.locals[name].0;
                let t = ty.unwrap_or_else(|| self.expr_ty(init));
                self.locals.insert(name.clone(), (off, t));
                self.asm.str(X0, FP, off);
                Ok(())
            }
            Stmt::Assign { name, expr } => {
                self.emit_expr(expr)?;
                if let Some(&(off, _)) = self.locals.get(name) {
                    self.asm.str(X0, FP, off);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(name) {
                    self.asm.mov_data_addr(X9, doff);
                    self.asm.str(X0, X9, 0);
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", name))
                }
            }
            Stmt::If { cond, then_body, elifs, else_body } => {
                let end = self.asm.new_label();
                let mut nxt = self.asm.new_label();
                self.emit_expr(cond)?;
                self.asm.cbz(X0, nxt);
                for st in then_body { self.emit_stmt(st)?; }
                self.asm.b(end);
                self.asm.bind(nxt);
                for (ec, eb) in elifs {
                    nxt = self.asm.new_label();
                    self.emit_expr(ec)?;
                    self.asm.cbz(X0, nxt);
                    for st in eb { self.emit_stmt(st)?; }
                    self.asm.b(end);
                    self.asm.bind(nxt);
                }
                for st in else_body { self.emit_stmt(st)?; }
                self.asm.bind(end);
                Ok(())
            }
            Stmt::While { cond, body } => {
                let lp = self.asm.new_label();
                let end = self.asm.new_label();
                self.loops.push((end, lp));
                self.asm.bind(lp);
                self.emit_expr(cond)?;
                self.asm.cbz(X0, end);
                for st in body { self.emit_stmt(st)?; }
                self.asm.b(lp);
                self.asm.bind(end);
                self.loops.pop();
                Ok(())
            }
            Stmt::ForRange { var, start, end, inclusive, body } => {
                let voff = self.locals[var].0;
                let eoff = self.locals[&format!("$fe_{}", self.tmp_id)].0;
                self.tmp_id += 1;
                self.emit_expr(start)?;
                self.asm.str(X0, FP, voff);
                self.emit_expr(end)?;
                self.asm.str(X0, FP, eoff);

                let cond = self.asm.new_label();
                let step = self.asm.new_label();
                let done = self.asm.new_label();
                self.loops.push((done, step));
                self.asm.bind(cond);
                self.asm.ldr(X9, FP, voff);
                self.asm.ldr(X10, FP, eoff);
                self.asm.cmp_rr(X9, X10);
                self.asm.b_cond(if *inclusive { 12 } else { 10 }, done); // GT / GE
                for st in body { self.emit_stmt(st)?; }
                self.asm.bind(step);
                self.asm.ldr(X9, FP, voff);
                self.asm.add_imm(X9, X9, 1);
                self.asm.str(X9, FP, voff);
                self.asm.b(cond);
                self.asm.bind(done);
                self.loops.pop();
                Ok(())
            }
            Stmt::Return(e) => {
                if let Some(ex) = e { self.emit_expr(ex)?; } else { self.asm.mov_imm64(X0, 0); }
                self.asm.b(self.cur_ret);
                Ok(())
            }
            Stmt::Break => {
                let l = self.loops.last().ok_or("break outside loop")?.0;
                self.asm.b(l);
                Ok(())
            }
            Stmt::Continue => {
                let l = self.loops.last().ok_or("continue outside loop")?.1;
                self.asm.b(l);
                Ok(())
            }
            Stmt::Assert { cond, .. } => {
                let ok = self.asm.new_label();
                self.emit_expr(cond)?;
                self.asm.cbnz(X0, ok);
                self.asm.b(self.rt_assert_fail);
                self.asm.bind(ok);
                Ok(())
            }
            Stmt::Expr(e) => self.emit_expr(e),
        }
    }

    fn emit_print(&mut self, e: &Expr) -> Result<(), String> {
        match e {
            Expr::FStr(parts) => {
                for p in parts {
                    match p {
                        FStrPart::Lit(s) => {
                            let off = self.alloc_str(s);
                            self.asm.mov_data_addr(X0, off);
                            self.asm.bl(self.rt_write_cstr);
                        }
                        FStrPart::Expr(inner) => self.emit_print(inner)?,
                    }
                }
                Ok(())
            }
            _ => {
                let t = self.expr_ty(e);
                self.emit_expr(e)?;
                match t {
                    Ty::Str => self.asm.bl(self.rt_write_cstr),
                    Ty::Bool => self.asm.bl(self.rt_print_bool),
                    _ => self.asm.bl(self.rt_print_i64),
                }
                Ok(())
            }
        }
    }

    fn emit_expr(&mut self, e: &Expr) -> Result<(), String> {
        match e {
            Expr::Int(v) => { self.asm.mov_imm64(X0, *v as u64); Ok(()) }
            Expr::Bool(b) => { self.asm.mov_imm64(X0, if *b { 1 } else { 0 }); Ok(()) }
            Expr::Str(s) => { let o = self.alloc_str(s); self.asm.mov_data_addr(X0, o); Ok(()) }
            Expr::FStr(parts) => {
                let mut o = self.alloc_str("");
                for p in parts { if let FStrPart::Lit(s) = p { o = self.alloc_str(s); } }
                self.asm.mov_data_addr(X0, o);
                Ok(())
            }
            Expr::Var(n) => {
                if let Some(&(o, _)) = self.locals.get(n) {
                    self.asm.ldr(X0, FP, o);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(n) {
                    self.asm.mov_data_addr(X9, doff);
                    self.asm.ldr(X0, X9, 0);
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", n))
                }
            }
            Expr::Unary { op, expr } => {
                self.emit_expr(expr)?;
                match op {
                    UnOp::Neg => self.asm.sub_rr(X0, 31, X0),
                    UnOp::BitNot => {
                        self.asm.mov_imm64(X9, u64::MAX);
                        self.asm.eor_rr(X0, X0, X9);
                    }
                    UnOp::Not => {
                        self.asm.cmp_rr(X0, 31);
                        self.asm.cset(X0, 0); // EQ
                    }
                }
                Ok(())
            }
            Expr::Ternary { cond, then_e, else_e } => {
                let el = self.asm.new_label();
                let en = self.asm.new_label();
                self.emit_expr(cond)?;
                self.asm.cbz(X0, el);
                self.emit_expr(then_e)?;
                self.asm.b(en);
                self.asm.bind(el);
                self.emit_expr(else_e)?;
                self.asm.bind(en);
                Ok(())
            }
            Expr::Bin { op, lhs, rhs } => {
                if *op == BinOp::And {
                    let f = self.asm.new_label();
                    let en = self.asm.new_label();
                    self.emit_expr(lhs)?;
                    self.asm.cbz(X0, f);
                    self.emit_expr(rhs)?;
                    self.asm.cmp_rr(X0, 31);
                    self.asm.cset(X0, 1); // NE
                    self.asm.b(en);
                    self.asm.bind(f);
                    self.asm.mov_imm64(X0, 0);
                    self.asm.bind(en);
                    return Ok(());
                }
                if *op == BinOp::Or {
                    let t = self.asm.new_label();
                    let en = self.asm.new_label();
                    self.emit_expr(lhs)?;
                    self.asm.cbnz(X0, t);
                    self.emit_expr(rhs)?;
                    self.asm.cmp_rr(X0, 31);
                    self.asm.cset(X0, 1);
                    self.asm.b(en);
                    self.asm.bind(t);
                    self.asm.mov_imm64(X0, 1);
                    self.asm.bind(en);
                    return Ok(());
                }
                self.emit_expr(lhs)?;
                self.asm.push(X0);
                self.emit_expr(rhs)?;
                self.asm.mov_rr(X10, X0);
                self.asm.pop(X9);
                match op {
                    BinOp::Add => self.asm.add_rr(X0, X9, X10),
                    BinOp::Sub => self.asm.sub_rr(X0, X9, X10),
                    BinOp::Mul => self.asm.mul_rr(X0, X9, X10),
                    BinOp::Div => self.asm.sdiv_rr(X0, X9, X10),
                    BinOp::Rem => {
                        self.asm.sdiv_rr(X11, X9, X10);
                        self.asm.msub(X0, X11, X10, X9);
                    }
                    BinOp::BitAnd => self.asm.and_rr(X0, X9, X10),
                    BinOp::BitOr => self.asm.orr_rr(X0, X9, X10),
                    BinOp::BitXor => self.asm.eor_rr(X0, X9, X10),
                    BinOp::Shl => self.asm.lslv(X0, X9, X10),
                    BinOp::Shr => self.asm.asrv(X0, X9, X10),
                    BinOp::UShr => self.asm.lsrv(X0, X9, X10),
                    BinOp::Eq => { self.asm.cmp_rr(X9, X10); self.asm.cset(X0, 0); }
                    BinOp::Neq => { self.asm.cmp_rr(X9, X10); self.asm.cset(X0, 1); }
                    BinOp::Lt => { self.asm.cmp_rr(X9, X10); self.asm.cset(X0, 11); }
                    BinOp::Ge => { self.asm.cmp_rr(X9, X10); self.asm.cset(X0, 10); }
                    BinOp::Le => { self.asm.cmp_rr(X9, X10); self.asm.cset(X0, 13); }
                    BinOp::Gt => { self.asm.cmp_rr(X9, X10); self.asm.cset(X0, 12); }
                    BinOp::And | BinOp::Or => unreachable!(),
                }
                Ok(())
            }
            Expr::Call { name, args } => self.emit_call(name, args),
        }
    }

    fn emit_call(&mut self, name: &str, args: &[Expr]) -> Result<(), String> {
        match name {
            "println" | "print" | "printInline" | "System.out.println" | "System.out.print" => {
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.asm.mov_data_addr(X9, self.timespec_buf);
                        self.asm.mov_imm64(X10, b' ' as u64);
                        self.asm.strb(X10, X9, 0);
                        self.asm.strb(31, X9, 1);
                        self.asm.mov_rr(X0, X9);
                        self.asm.bl(self.rt_write_cstr);
                    }
                    self.emit_print(a)?;
                }
                if name.ends_with("println") {
                    self.asm.mov_data_addr(X0, self.str_nl);
                    self.asm.bl(self.rt_write_cstr);
                }
                self.asm.mov_imm64(X0, 0);
                return Ok(());
            }
            "exit" => {
                if let Some(a) = args.first() { self.emit_expr(a)?; } else { self.asm.mov_imm64(X0, 0); }
                self.asm.mov_imm64(X8, 93);
                self.asm.svc();
                return Ok(());
            }
            "pid" => {
                self.asm.mov_imm64(X8, 172); // getpid
                self.asm.svc();
                return Ok(());
            }
            "ticks" => {
                self.asm.mov_imm64(X0, 1); // CLOCK_MONOTONIC
                self.asm.mov_data_addr(X1, self.timespec_buf);
                self.asm.mov_imm64(X8, 113); // clock_gettime
                self.asm.svc();
                self.asm.mov_data_addr(X9, self.timespec_buf);
                self.asm.ldr(X10, X9, 0);
                self.asm.ldr(X11, X9, 8);
                self.asm.mov_imm64(X12, 1000);
                self.asm.mul_rr(X10, X10, X12);
                self.asm.mov_imm64(X12, 1_000_000);
                self.asm.udiv_rr(X11, X11, X12);
                self.asm.add_rr(X0, X10, X11);
                return Ok(());
            }
            "sleep" => {
                if let Some(a) = args.first() { self.emit_expr(a)?; } else { self.asm.mov_imm64(X0, 0); }
                self.asm.mov_imm64(X9, 1000);
                self.asm.udiv_rr(X10, X0, X9);
                self.asm.msub(X11, X10, X9, X0);
                self.asm.mov_imm64(X9, 1_000_000);
                self.asm.mul_rr(X11, X11, X9);
                self.asm.mov_data_addr(X0, self.timespec_buf);
                self.asm.str(X10, X0, 0);
                self.asm.str(X11, X0, 8);
                self.asm.mov_imm64(X1, 0);
                self.asm.mov_imm64(X8, 101); // nanosleep
                self.asm.svc();
                self.asm.mov_imm64(X0, 0);
                return Ok(());
            }
            "abs" => {
                let done = self.asm.new_label();
                if let Some(a) = args.first() { self.emit_expr(a)?; }
                self.asm.cmp_rr(X0, 31);
                self.asm.b_cond(10, done);
                self.asm.sub_rr(X0, 31, X0);
                self.asm.bind(done);
                return Ok(());
            }
            "assert" => {
                let ok = self.asm.new_label();
                if let Some(a) = args.first() { self.emit_expr(a)?; }
                self.asm.cbnz(X0, ok);
                self.asm.b(self.rt_assert_fail);
                self.asm.bind(ok);
                self.asm.mov_imm64(X0, 0);
                return Ok(());
            }
            _ => {}
        }

        let lbl = *self.fn_labels.get(name).ok_or_else(|| format!("unknown function '{}'", name))?;
        if args.len() > 8 {
            return Err(format!("call '{}' has {} args (max 8)", name, args.len()));
        }
        for a in args {
            self.emit_expr(a)?;
            self.asm.push(X0);
        }
        for i in (0..args.len()).rev() {
            self.asm.pop(i as u8);
        }
        self.asm.bl(lbl);
        Ok(())
    }
}
