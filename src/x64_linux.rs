//! Direct GrapeLang (GL-26, .manda) -> static Linux x86-64 ELF64 codegen.
//! Zero libc, zero external linker — raw Linux syscalls (SysV AMD64 ABI).

use std::collections::HashMap;

use crate::ast::*;
use crate::elf64::{align_up, build_elf64, BASE_VADDR, EM_X86_64};

pub struct LinuxBuild {
    pub elf: Vec<u8>,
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

struct X64 {
    code: Vec<u8>,
    labels: Vec<Option<usize>>,
    rel32: Vec<(usize, usize)>,
    abs64_data: Vec<(usize, u32)>,
}

impl X64 {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            labels: Vec::new(),
            rel32: Vec::new(),
            abs64_data: Vec::new(),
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
    fn emit(&mut self, b: &[u8]) {
        self.code.extend_from_slice(b);
    }
    fn mov_ri64(&mut self, reg: u8, v: u64) {
        self.emit(&[0x48 | ((reg >> 3) & 1), 0xB8 + (reg & 7)]);
        self.emit(&v.to_le_bytes());
    }
    fn mov_data_addr(&mut self, reg: u8, data_off: u32) {
        self.emit(&[0x48 | ((reg >> 3) & 1), 0xB8 + (reg & 7)]);
        let off = self.code.len();
        self.emit(&0u64.to_le_bytes());
        self.abs64_data.push((off, data_off));
    }
    fn push(&mut self, reg: u8) {
        if reg >= 8 {
            self.emit(&[0x41]);
        }
        self.emit(&[0x50 + (reg & 7)]);
    }
    fn pop(&mut self, reg: u8) {
        if reg >= 8 {
            self.emit(&[0x41]);
        }
        self.emit(&[0x58 + (reg & 7)]);
    }
    fn mov_rr(&mut self, dst: u8, src: u8) {
        let rex = 0x48 | (((src >> 3) & 1) << 2) | ((dst >> 3) & 1);
        self.emit(&[rex, 0x89, 0xC0 | ((src & 7) << 3) | (dst & 7)]);
    }
    fn jmp(&mut self, l: usize) {
        self.emit(&[0xE9]);
        let p = self.code.len();
        self.emit(&0i32.to_le_bytes());
        self.rel32.push((p, l));
    }
    fn jcc(&mut self, cc: u8, l: usize) {
        self.emit(&[0x0F, 0x80 + cc]);
        let p = self.code.len();
        self.emit(&0i32.to_le_bytes());
        self.rel32.push((p, l));
    }
    fn call(&mut self, l: usize) {
        self.emit(&[0xE8]);
        let p = self.code.len();
        self.emit(&0i32.to_le_bytes());
        self.rel32.push((p, l));
    }
    fn store_rbp(&mut self, disp: i32, src: u8) {
        let rex = 0x48 | (((src >> 3) & 1) << 2);
        self.emit(&[rex, 0x89, 0x85 | ((src & 7) << 3)]);
        self.emit(&disp.to_le_bytes());
    }
    fn load_rbp(&mut self, dst: u8, disp: i32) {
        let rex = 0x48 | (((dst >> 3) & 1) << 2);
        self.emit(&[rex, 0x8B, 0x85 | ((dst & 7) << 3)]);
        self.emit(&disp.to_le_bytes());
    }
    fn syscall(&mut self) {
        self.emit(&[0x0F, 0x05]);
    }
    fn ret(&mut self) {
        self.emit(&[0xC3]);
    }
    fn finalize(mut self, data_vaddr: u64) -> Result<Vec<u8>, String> {
        for (p, l) in self.rel32 {
            let tgt = self.labels[l].ok_or_else(|| format!("unbound x64 label {}", l))?;
            let disp = (tgt as isize - (p as isize + 4)) as i32;
            self.code[p..p + 4].copy_from_slice(&disp.to_le_bytes());
        }
        for (p, doff) in self.abs64_data {
            let addr = data_vaddr.wrapping_add(doff as u64);
            self.code[p..p + 8].copy_from_slice(&addr.to_le_bytes());
        }
        Ok(self.code)
    }
}

// SysV AMD64 register indices
const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RBX: u8 = 3;
const RSP: u8 = 4;
const RBP: u8 = 5;
const RSI: u8 = 6;
const RDI: u8 = 7;
const R8: u8 = 8;
const R9: u8 = 9;
const R10: u8 = 10;
const R11: u8 = 11;
const ARG_REGS: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];

pub struct X64LinuxCodegen {
    asm: X64,
    data: Vec<u8>,
    str_cache: HashMap<String, u32>,
    globals: HashMap<String, (u32, Ty)>,
    fn_labels: HashMap<String, usize>,
    fn_rets: HashMap<String, Ty>,
    locals: HashMap<String, (i32, Ty)>,
    loops: Vec<LoopCtx>,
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

impl X64LinuxCodegen {
    pub fn compile(prog: &Program) -> Result<LinuxBuild, String> {
        let mut cg = Self {
            asm: X64::new(),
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

        // _start: init globals, call main(), exit(rax)
        self.asm.mov_rr(RBP, RSP);
        self.locals.clear();
        for g in &prog.globals {
            self.emit_expr(&g.init)?;
            let off = self.globals[&g.name].0;
            self.asm.mov_data_addr(R10, off);
            self.asm.emit(&[0x49, 0x89, 0x02]); // mov [r10], rax
        }
        let main_lbl = self.fn_labels["main"];
        self.asm.call(main_lbl);
        self.asm.mov_rr(RDI, RAX);
        self.asm.mov_ri64(RAX, 60); // sys_exit
        self.asm.syscall();

        self.emit_runtime();
        for f in &prog.functions {
            self.emit_fn(f)?;
        }

        let text_vaddr = BASE_VADDR;
        let data_vaddr = text_vaddr + align_up(self.asm.code.len() as u64, 0x1000);
        let text = std::mem::replace(&mut self.asm, X64::new()).finalize(data_vaddr)?;
        let elf = build_elf64(EM_X86_64, &text, &self.data, text_vaddr, data_vaddr, 0);

        Ok(LinuxBuild {
            elf,
            text_bytes: text.len(),
            data_bytes: self.data.len(),
            functions: prog.functions.len(),
            globals: prog.globals.len(),
        })
    }

    fn emit_runtime(&mut self) {
        // rt_write_cstr(rdi = ptr) -> computes strlen, calls sys_write(1, ptr, len)
        self.asm.bind(self.rt_write_cstr);
        let slen_loop = self.asm.new_label();
        let slen_done = self.asm.new_label();
        self.asm.mov_rr(RSI, RDI);
        self.asm.mov_ri64(RDX, 0);
        self.asm.bind(slen_loop);
        self.asm.emit(&[0x80, 0x3C, 0x16, 0x00]); // cmp byte ptr [rsi+rdx], 0
        self.asm.jcc(0x4, slen_done); // je
        self.asm.emit(&[0x48, 0xFF, 0xC2]); // inc rdx
        self.asm.jmp(slen_loop);
        self.asm.bind(slen_done);
        self.asm.mov_ri64(RDI, 1); // stdout
        self.asm.mov_ri64(RAX, 1); // sys_write
        self.asm.syscall();
        self.asm.ret();

        // rt_print_bool(rdi = bool)
        self.asm.bind(self.rt_print_bool);
        let is_f = self.asm.new_label();
        let go = self.asm.new_label();
        self.asm.emit(&[0x48, 0x85, 0xFF]); // test rdi, rdi
        self.asm.jcc(0x4, is_f);
        self.asm.mov_data_addr(RDI, self.str_true);
        self.asm.jmp(go);
        self.asm.bind(is_f);
        self.asm.mov_data_addr(RDI, self.str_false);
        self.asm.bind(go);
        self.asm.jmp(self.rt_write_cstr);

        // rt_print_i64(rdi = signed i64)
        self.asm.bind(self.rt_print_i64);
        let non_neg = self.asm.new_label();
        let dloop = self.asm.new_label();
        self.asm.push(RBX);
        self.asm.mov_rr(RAX, RDI);
        self.asm.mov_data_addr(R8, self.itoa_buf);
        self.asm.emit(&[0x49, 0x83, 0xC0, 31]); // add r8, 31
        self.asm.emit(&[0x41, 0xC6, 0x00, 0x00]); // mov byte [r8], 0
        self.asm.mov_ri64(R9, 0); // is_neg
        self.asm.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
        self.asm.jcc(0xD, non_neg); // jge
        self.asm.emit(&[0x48, 0xF7, 0xD8]); // neg rax
        self.asm.mov_ri64(R9, 1);
        self.asm.bind(non_neg);
        self.asm.mov_ri64(RBX, 10);
        self.asm.bind(dloop);
        self.asm.emit(&[0x49, 0xFF, 0xC8]); // dec r8
        self.asm.emit(&[0x48, 0x31, 0xD2]); // xor rdx, rdx
        self.asm.emit(&[0x48, 0xF7, 0xF3]); // div rbx
        self.asm.emit(&[0x80, 0xC2, b'0']); // add dl, '0'
        self.asm.emit(&[0x41, 0x88, 0x10]); // mov [r8], dl
        self.asm.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
        self.asm.jcc(0x5, dloop); // jne
        let no_minus = self.asm.new_label();
        self.asm.emit(&[0x4D, 0x85, 0xC9]); // test r9, r9
        self.asm.jcc(0x4, no_minus);
        self.asm.emit(&[0x49, 0xFF, 0xC8]); // dec r8
        self.asm.emit(&[0x41, 0xC6, 0x00, b'-']);
        self.asm.bind(no_minus);
        self.asm.mov_rr(RDI, R8);
        self.asm.call(self.rt_write_cstr);
        self.asm.pop(RBX);
        self.asm.ret();

        // rt_assert_fail
        self.asm.bind(self.rt_assert_fail);
        self.asm.mov_data_addr(RDI, self.str_assert);
        self.asm.call(self.rt_write_cstr);
        self.asm.mov_ri64(RDI, 1);
        self.asm.mov_ri64(RAX, 60);
        self.asm.syscall();
    }

    fn emit_fn(&mut self, f: &Function) -> Result<(), String> {
        if f.params.len() > 6 {
            return Err(format!("function '{}' has {} params (max 6)", f.name, f.params.len()));
        }
        self.locals.clear();
        let mut count = 0i32;
        for p in &f.params {
            count += 1;
            self.locals.insert(p.name.clone(), (-count * 8, p.ty));
        }
        let mut tid = 0usize;
        Self::collect_locals(&f.body, &mut self.locals, &mut count, &mut tid);
        let frame = ((count * 8 + 15) & !15).max(16) as u32;

        let lbl = self.fn_labels[&f.name];
        let ret_lbl = self.asm.new_label();
        self.cur_ret = ret_lbl;
        self.tmp_id = 0;

        self.asm.bind(lbl);
        self.asm.push(RBP);
        self.asm.mov_rr(RBP, RSP);
        self.asm.emit(&[0x48, 0x81, 0xEC]);
        self.asm.emit(&frame.to_le_bytes());

        for (i, p) in f.params.iter().enumerate() {
            let disp = self.locals[&p.name].0;
            self.asm.store_rbp(disp, ARG_REGS[i]);
        }

        for s in &f.body {
            self.emit_stmt(s)?;
        }
        self.asm.mov_ri64(RAX, 0);
        self.asm.bind(ret_lbl);
        self.asm.mov_rr(RSP, RBP);
        self.asm.pop(RBP);
        self.asm.ret();
        Ok(())
    }

    fn collect_locals(stmts: &[Stmt], map: &mut HashMap<String, (i32, Ty)>, count: &mut i32, tid: &mut usize) {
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
                        map.insert(name.clone(), (-*count * 8, inf));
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
                        map.insert(var.clone(), (-*count * 8, Ty::I64));
                    }
                    *count += 1;
                    map.insert(format!("$fe_{}", *tid), (-*count * 8, Ty::I64));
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
                let disp = self.locals[name].0;
                let t = ty.unwrap_or_else(|| self.expr_ty(init));
                self.locals.insert(name.clone(), (disp, t));
                self.asm.store_rbp(disp, RAX);
                Ok(())
            }
            Stmt::Assign { name, expr } => {
                self.emit_expr(expr)?;
                if let Some(&(disp, _)) = self.locals.get(name) {
                    self.asm.store_rbp(disp, RAX);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(name) {
                    self.asm.mov_data_addr(R10, doff);
                    self.asm.emit(&[0x49, 0x89, 0x02]);
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", name))
                }
            }
            Stmt::If { cond, then_body, elifs, else_body } => {
                let end = self.asm.new_label();
                let mut nxt = self.asm.new_label();
                self.emit_expr(cond)?;
                self.asm.emit(&[0x48, 0x85, 0xC0]);
                self.asm.jcc(0x4, nxt);
                for st in then_body { self.emit_stmt(st)?; }
                self.asm.jmp(end);
                self.asm.bind(nxt);
                for (ec, eb) in elifs {
                    nxt = self.asm.new_label();
                    self.emit_expr(ec)?;
                    self.asm.emit(&[0x48, 0x85, 0xC0]);
                    self.asm.jcc(0x4, nxt);
                    for st in eb { self.emit_stmt(st)?; }
                    self.asm.jmp(end);
                    self.asm.bind(nxt);
                }
                for st in else_body { self.emit_stmt(st)?; }
                self.asm.bind(end);
                Ok(())
            }
            Stmt::While { cond, body } => {
                let lp = self.asm.new_label();
                let end = self.asm.new_label();
                self.loops.push(LoopCtx { break_lbl: end, cont_lbl: lp });
                self.asm.bind(lp);
                self.emit_expr(cond)?;
                self.asm.emit(&[0x48, 0x85, 0xC0]);
                self.asm.jcc(0x4, end);
                for st in body { self.emit_stmt(st)?; }
                self.asm.jmp(lp);
                self.asm.bind(end);
                self.loops.pop();
                Ok(())
            }
            Stmt::ForRange { var, start, end, inclusive, body } => {
                let vdisp = self.locals[var].0;
                let edisp = self.locals[&format!("$fe_{}", self.tmp_id)].0;
                self.tmp_id += 1;
                self.emit_expr(start)?;
                self.asm.store_rbp(vdisp, RAX);
                self.emit_expr(end)?;
                self.asm.store_rbp(edisp, RAX);

                let cond = self.asm.new_label();
                let step = self.asm.new_label();
                let done = self.asm.new_label();
                self.loops.push(LoopCtx { break_lbl: done, cont_lbl: step });
                self.asm.bind(cond);
                self.asm.load_rbp(RAX, vdisp);
                self.asm.load_rbp(RCX, edisp);
                self.asm.emit(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
                self.asm.jcc(if *inclusive { 0xF } else { 0xD }, done); // jg / jge
                for st in body { self.emit_stmt(st)?; }
                self.asm.bind(step);
                self.asm.load_rbp(RAX, vdisp);
                self.asm.emit(&[0x48, 0xFF, 0xC0]);
                self.asm.store_rbp(vdisp, RAX);
                self.asm.jmp(cond);
                self.asm.bind(done);
                self.loops.pop();
                Ok(())
            }
            Stmt::Return(e) => {
                if let Some(ex) = e { self.emit_expr(ex)?; } else { self.asm.mov_ri64(RAX, 0); }
                self.asm.jmp(self.cur_ret);
                Ok(())
            }
            Stmt::Break => {
                let l = self.loops.last().ok_or("break outside loop")?.break_lbl;
                self.asm.jmp(l);
                Ok(())
            }
            Stmt::Continue => {
                let l = self.loops.last().ok_or("continue outside loop")?.cont_lbl;
                self.asm.jmp(l);
                Ok(())
            }
            Stmt::Assert { cond, .. } => {
                let ok = self.asm.new_label();
                self.emit_expr(cond)?;
                self.asm.emit(&[0x48, 0x85, 0xC0]);
                self.asm.jcc(0x5, ok);
                self.asm.jmp(self.rt_assert_fail);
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
                            self.asm.mov_data_addr(RDI, off);
                            self.asm.call(self.rt_write_cstr);
                        }
                        FStrPart::Expr(inner) => self.emit_print(inner)?,
                    }
                }
                Ok(())
            }
            _ => {
                let t = self.expr_ty(e);
                self.emit_expr(e)?;
                self.asm.mov_rr(RDI, RAX);
                match t {
                    Ty::Str => self.asm.call(self.rt_write_cstr),
                    Ty::Bool => self.asm.call(self.rt_print_bool),
                    _ => self.asm.call(self.rt_print_i64),
                }
                Ok(())
            }
        }
    }

    fn emit_expr(&mut self, e: &Expr) -> Result<(), String> {
        match e {
            Expr::Int(v) => { self.asm.mov_ri64(RAX, *v as u64); Ok(()) }
            Expr::Bool(b) => { self.asm.mov_ri64(RAX, if *b { 1 } else { 0 }); Ok(()) }
            Expr::Str(s) => { let o = self.alloc_str(s); self.asm.mov_data_addr(RAX, o); Ok(()) }
            Expr::FStr(parts) => {
                let mut o = self.alloc_str("");
                for p in parts { if let FStrPart::Lit(s) = p { o = self.alloc_str(s); } }
                self.asm.mov_data_addr(RAX, o);
                Ok(())
            }
            Expr::Var(n) => {
                if let Some(&(d, _)) = self.locals.get(n) {
                    self.asm.load_rbp(RAX, d);
                    Ok(())
                } else if let Some(&(doff, _)) = self.globals.get(n) {
                    self.asm.mov_data_addr(R10, doff);
                    self.asm.emit(&[0x49, 0x8B, 0x02]); // mov rax, [r10]
                    Ok(())
                } else {
                    Err(format!("unknown variable '{}'", n))
                }
            }
            Expr::Unary { op, expr } => {
                self.emit_expr(expr)?;
                match op {
                    UnOp::Neg => self.asm.emit(&[0x48, 0xF7, 0xD8]),
                    UnOp::BitNot => self.asm.emit(&[0x48, 0xF7, 0xD0]),
                    UnOp::Not => {
                        self.asm.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x94, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                    }
                }
                Ok(())
            }
            Expr::Ternary { cond, then_e, else_e } => {
                let el = self.asm.new_label();
                let en = self.asm.new_label();
                self.emit_expr(cond)?;
                self.asm.emit(&[0x48, 0x85, 0xC0]);
                self.asm.jcc(0x4, el);
                self.emit_expr(then_e)?;
                self.asm.jmp(en);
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
                    self.asm.emit(&[0x48, 0x85, 0xC0]);
                    self.asm.jcc(0x4, f);
                    self.emit_expr(rhs)?;
                    self.asm.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x95, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                    self.asm.jmp(en);
                    self.asm.bind(f);
                    self.asm.mov_ri64(RAX, 0);
                    self.asm.bind(en);
                    return Ok(());
                }
                if *op == BinOp::Or {
                    let t = self.asm.new_label();
                    let en = self.asm.new_label();
                    self.emit_expr(lhs)?;
                    self.asm.emit(&[0x48, 0x85, 0xC0]);
                    self.asm.jcc(0x5, t);
                    self.emit_expr(rhs)?;
                    self.asm.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x95, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                    self.asm.jmp(en);
                    self.asm.bind(t);
                    self.asm.mov_ri64(RAX, 1);
                    self.asm.bind(en);
                    return Ok(());
                }
                self.emit_expr(lhs)?;
                self.asm.push(RAX);
                self.emit_expr(rhs)?;
                self.asm.mov_rr(RCX, RAX);
                self.asm.pop(RAX);
                match op {
                    BinOp::Add => self.asm.emit(&[0x48, 0x01, 0xC8]),
                    BinOp::Sub => self.asm.emit(&[0x48, 0x29, 0xC8]),
                    BinOp::Mul => self.asm.emit(&[0x48, 0x0F, 0xAF, 0xC1]),
                    BinOp::Div => self.asm.emit(&[0x48, 0x99, 0x48, 0xF7, 0xF9]),
                    BinOp::Rem => self.asm.emit(&[0x48, 0x99, 0x48, 0xF7, 0xF9, 0x48, 0x89, 0xD0]),
                    BinOp::BitAnd => self.asm.emit(&[0x48, 0x21, 0xC8]),
                    BinOp::BitOr => self.asm.emit(&[0x48, 0x09, 0xC8]),
                    BinOp::BitXor => self.asm.emit(&[0x48, 0x31, 0xC8]),
                    BinOp::Shl => self.asm.emit(&[0x48, 0xD3, 0xE0]),
                    BinOp::Shr => self.asm.emit(&[0x48, 0xD3, 0xF8]),
                    BinOp::UShr => self.asm.emit(&[0x48, 0xD3, 0xE8]),
                    BinOp::Eq => self.asm.emit(&[0x48, 0x39, 0xC8, 0x0F, 0x94, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]),
                    BinOp::Neq => self.asm.emit(&[0x48, 0x39, 0xC8, 0x0F, 0x95, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]),
                    BinOp::Lt => self.asm.emit(&[0x48, 0x39, 0xC8, 0x0F, 0x9C, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]),
                    BinOp::Ge => self.asm.emit(&[0x48, 0x39, 0xC8, 0x0F, 0x9D, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]),
                    BinOp::Le => self.asm.emit(&[0x48, 0x39, 0xC8, 0x0F, 0x9E, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]),
                    BinOp::Gt => self.asm.emit(&[0x48, 0x39, 0xC8, 0x0F, 0x9F, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]),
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
                        self.asm.mov_data_addr(R11, self.timespec_buf);
                        self.asm.emit(&[0x41, 0xC6, 0x03, b' ']);
                        self.asm.emit(&[0x41, 0xC6, 0x43, 1, 0]);
                        self.asm.mov_rr(RDI, R11);
                        self.asm.call(self.rt_write_cstr);
                    }
                    self.emit_print(a)?;
                }
                if name.ends_with("println") {
                    self.asm.mov_data_addr(RDI, self.str_nl);
                    self.asm.call(self.rt_write_cstr);
                }
                self.asm.mov_ri64(RAX, 0);
                return Ok(());
            }
            "exit" => {
                if let Some(a) = args.first() { self.emit_expr(a)?; } else { self.asm.mov_ri64(RAX, 0); }
                self.asm.mov_rr(RDI, RAX);
                self.asm.mov_ri64(RAX, 60);
                self.asm.syscall();
                return Ok(());
            }
            "pid" => {
                self.asm.mov_ri64(RAX, 39); // sys_getpid
                self.asm.syscall();
                return Ok(());
            }
            "ticks" => {
                // clock_gettime(CLOCK_MONOTONIC=1, timespec_buf) -> ms
                self.asm.mov_ri64(RDI, 1);
                self.asm.mov_data_addr(RSI, self.timespec_buf);
                self.asm.mov_ri64(RAX, 228);
                self.asm.syscall();
                self.asm.mov_data_addr(R10, self.timespec_buf);
                self.asm.emit(&[0x49, 0x8B, 0x02]); // sec
                self.asm.mov_ri64(RCX, 1000);
                self.asm.emit(&[0x48, 0x0F, 0xAF, 0xC1]);
                self.asm.emit(&[0x49, 0x8B, 0x4A, 8]); // nsec
                self.asm.push(RAX);
                self.asm.mov_rr(RAX, RCX);
                self.asm.mov_ri64(RCX, 1_000_000);
                self.asm.emit(&[0x48, 0x99, 0x48, 0xF7, 0xF9]);
                self.asm.pop(RCX);
                self.asm.emit(&[0x48, 0x01, 0xC8]);
                return Ok(());
            }
            "sleep" => {
                if let Some(a) = args.first() { self.emit_expr(a)?; } else { self.asm.mov_ri64(RAX, 0); }
                self.asm.mov_ri64(RCX, 1000);
                self.asm.emit(&[0x48, 0x99, 0x48, 0xF7, 0xF9]); // rax=sec, rdx=ms rem
                self.asm.mov_data_addr(RDI, self.timespec_buf);
                self.asm.emit(&[0x48, 0x89, 0x07]); // tv_sec
                self.asm.mov_rr(RAX, RDX);
                self.asm.mov_ri64(RCX, 1_000_000);
                self.asm.emit(&[0x48, 0x0F, 0xAF, 0xC1]);
                self.asm.emit(&[0x48, 0x89, 0x47, 8]); // tv_nsec
                self.asm.mov_ri64(RSI, 0);
                self.asm.mov_ri64(RAX, 35); // sys_nanosleep
                self.asm.syscall();
                self.asm.mov_ri64(RAX, 0);
                return Ok(());
            }
            "abs" => {
                let done = self.asm.new_label();
                if let Some(a) = args.first() { self.emit_expr(a)?; }
                self.asm.emit(&[0x48, 0x85, 0xC0]);
                self.asm.jcc(0xD, done);
                self.asm.emit(&[0x48, 0xF7, 0xD8]);
                self.asm.bind(done);
                return Ok(());
            }
            "assert" => {
                let ok = self.asm.new_label();
                if let Some(a) = args.first() { self.emit_expr(a)?; }
                self.asm.emit(&[0x48, 0x85, 0xC0]);
                self.asm.jcc(0x5, ok);
                self.asm.jmp(self.rt_assert_fail);
                self.asm.bind(ok);
                self.asm.mov_ri64(RAX, 0);
                return Ok(());
            }
            _ => {}
        }

        let lbl = *self.fn_labels.get(name).ok_or_else(|| format!("unknown function '{}'", name))?;
        if args.len() > 6 {
            return Err(format!("call '{}' has {} args (max 6)", name, args.len()));
        }
        for a in args {
            self.emit_expr(a)?;
            self.asm.push(RAX);
        }
        for i in (0..args.len()).rev() {
            self.asm.pop(ARG_REGS[i]);
        }
        self.asm.call(lbl);
        Ok(())
    }
}
