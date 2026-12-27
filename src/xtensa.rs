//! Pure-Rust Xtensa LX6 / LX7 (CALL0 ABI) machine-code encoder with automatic
//! leading L32R literal pool and label fixups. Zero external dependencies.

#![allow(dead_code)]

pub const A0: u8 = 0; // return address (CALL0)
pub const A1: u8 = 1; // stack pointer (SP)
pub const A2: u8 = 2; // arg0 / return value
pub const A3: u8 = 3; // arg1
pub const A4: u8 = 4; // arg2
pub const A5: u8 = 5; // arg3
pub const A6: u8 = 6; // arg4
pub const A7: u8 = 7; // arg5
pub const A8: u8 = 8; // temp
pub const A9: u8 = 9; // temp
pub const A10: u8 = 10; // temp
pub const A11: u8 = 11; // temp
pub const A12: u8 = 12; // callee-saved
pub const A13: u8 = 13; // callee-saved
pub const A14: u8 = 14; // callee-saved
pub const A15: u8 = 15; // frame pointer (FP)

#[derive(Clone, Copy, Debug)]
enum FixKind {
    J,        // 18-bit signed byte offset from pc+4
    Call0,    // 18-bit signed word offset from ((pc>>2)+1)<<2
    Bri12,    // beqz / bnez: 12-bit signed byte offset from pc+4
    Brr,      // beq/bne/blt/bge/bltu/bgeu: 8-bit signed byte offset from pc+4
    L32r,     // target is literal pool index
}

#[derive(Clone, Copy, Debug)]
struct Fixup {
    off: usize,
    target: usize,
    kind: FixKind,
}

#[derive(Default)]
pub struct XtensaAsm {
    pub code: Vec<u8>,
    literals: Vec<u32>,
    lit_map: std::collections::HashMap<u32, usize>,
    labels: Vec<Option<usize>>,
    fixups: Vec<Fixup>,
    data_lits: Vec<(usize, u32)>, // (literal_index, data_offset)
}

impl XtensaAsm {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pos(&self) -> usize {
        self.code.len()
    }

    pub fn new_label(&mut self) -> usize {
        let id = self.labels.len();
        self.labels.push(None);
        id
    }

    pub fn bind(&mut self, label: usize) {
        self.labels[label] = Some(self.code.len());
    }

    pub fn emit24(&mut self, insn: u32) {
        let b = insn.to_le_bytes();
        self.code.push(b[0]);
        self.code.push(b[1]);
        self.code.push(b[2]);
    }

    fn patch24(&mut self, off: usize, insn: u32) {
        let b = insn.to_le_bytes();
        self.code[off] = b[0];
        self.code[off + 1] = b[1];
        self.code[off + 2] = b[2];
    }

    fn read24(&self, off: usize) -> u32 {
        (self.code[off] as u32)
            | ((self.code[off + 1] as u32) << 8)
            | ((self.code[off + 2] as u32) << 16)
    }

    pub fn intern_lit(&mut self, val: u32) -> usize {
        if let Some(&idx) = self.lit_map.get(&val) {
            return idx;
        }
        let idx = self.literals.len();
        self.literals.push(val);
        self.lit_map.insert(val, idx);
        idx
    }

    /// Load a 32-bit constant into `at`. Uses `MOVI` when it fits in signed 12-bit, otherwise `L32R`.
    pub fn movi32(&mut self, at: u8, val: u32) {
        let s = val as i32;
        if (-2048..=2047).contains(&s) {
            self.movi(at, s);
        } else {
            let idx = self.intern_lit(val);
            let off = self.pos();
            self.emit24(0x000001 | ((at as u32) << 4));
            self.fixups.push(Fixup {
                off,
                target: idx,
                kind: FixKind::L32r,
            });
        }
    }

    /// Load a `.data` segment address (patched once `data_base` is known).
    pub fn la_data(&mut self, at: u8, data_off: u32) {
        let idx = self.literals.len();
        self.literals.push(0);
        self.data_lits.push((idx, data_off));
        let off = self.pos();
        self.emit24(0x000001 | ((at as u32) << 4));
        self.fixups.push(Fixup {
            off,
            target: idx,
            kind: FixKind::L32r,
        });
    }

    pub fn align4_code(&mut self) {
        // Aligns relative to code_start (note: code_start is always 4-byte aligned).
        let rem = self.code.len() % 4;
        if rem != 0 {
            let pad = 4 - rem;
            for _ in 0..pad {
                self.code.push(0x00);
            }
        }
    }

    // ---- RRR arithmetic / bitwise ----

    pub fn add(&mut self, r: u8, s: u8, t: u8) {
        self.emit24(0x800000 | ((r as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
    }
    pub fn sub(&mut self, r: u8, s: u8, t: u8) {
        self.emit24(0xC00000 | ((r as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
    }
    pub fn and(&mut self, r: u8, s: u8, t: u8) {
        self.emit24(0x100000 | ((r as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
    }
    pub fn or(&mut self, r: u8, s: u8, t: u8) {
        self.emit24(0x200000 | ((r as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
    }
    pub fn xor(&mut self, r: u8, s: u8, t: u8) {
        self.emit24(0x300000 | ((r as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
    }
    pub fn neg(&mut self, r: u8, t: u8) {
        self.emit24(0x600000 | ((r as u32) << 12) | ((t as u32) << 4));
    }
    pub fn mull(&mut self, r: u8, s: u8, t: u8) {
        self.emit24(0x820000 | ((r as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
    }
    pub fn mov(&mut self, r: u8, s: u8) {
        if r != s {
            self.or(r, s, s);
        }
    }

    // ---- Shifts ----

    pub fn ssr(&mut self, s: u8) {
        self.emit24(0x400000 | ((s as u32) << 8));
    }
    pub fn ssl(&mut self, s: u8) {
        self.emit24(0x401000 | ((s as u32) << 8));
    }
    pub fn sll(&mut self, r: u8, s: u8) {
        self.emit24(0xA10000 | ((r as u32) << 12) | ((s as u32) << 8));
    }
    pub fn srl(&mut self, r: u8, t: u8) {
        self.emit24(0x910000 | ((r as u32) << 12) | ((t as u32) << 4));
    }
    pub fn sra(&mut self, r: u8, t: u8) {
        self.emit24(0xB10000 | ((r as u32) << 12) | ((t as u32) << 4));
    }
    pub fn slli(&mut self, r: u8, s: u8, sa: u8) {
        let enc = 32 - (sa & 31);
        let op1_bit = ((enc >> 4) & 1) as u32;
        let t = (enc & 0xF) as u32;
        self.emit24(
            0x010000 | (op1_bit << 16) | ((r as u32) << 12) | ((s as u32) << 8) | (t << 4),
        );
    }
    pub fn srli(&mut self, r: u8, t: u8, sa: u8) {
        self.emit24(0x410000 | ((r as u32) << 12) | (((sa & 0xF) as u32) << 8) | ((t as u32) << 4));
    }
    pub fn srai(&mut self, r: u8, t: u8, sa: u8) {
        let op1_bit = ((sa >> 4) & 1) as u32;
        let s = (sa & 0xF) as u32;
        self.emit24(
            0x210000 | (op1_bit << 16) | ((r as u32) << 12) | (s << 8) | ((t as u32) << 4),
        );
    }

    // ---- RRI8 loads/stores/immediates ----

    pub fn movi(&mut self, at: u8, imm12: i32) {
        let u = (imm12 as u32) & 0xFFF;
        let lo = u & 0xFF;
        let hi = (u >> 8) & 0xF;
        self.emit24(0x00A002 | (lo << 16) | (hi << 8) | ((at as u32) << 4));
    }

    pub fn addi(&mut self, at: u8, as_: u8, imm8: i32) {
        let u = (imm8 as u32) & 0xFF;
        self.emit24(0x00C002 | (u << 16) | ((as_ as u32) << 8) | ((at as u32) << 4));
    }

    pub fn l32i(&mut self, at: u8, as_: u8, off_bytes: u32) {
        let imm8 = (off_bytes >> 2) & 0xFF;
        self.emit24(0x002002 | (imm8 << 16) | ((as_ as u32) << 8) | ((at as u32) << 4));
    }

    pub fn s32i(&mut self, at: u8, as_: u8, off_bytes: u32) {
        let imm8 = (off_bytes >> 2) & 0xFF;
        self.emit24(0x006002 | (imm8 << 16) | ((as_ as u32) << 8) | ((at as u32) << 4));
    }

    pub fn l8ui(&mut self, at: u8, as_: u8, off_bytes: u32) {
        let imm8 = off_bytes & 0xFF;
        self.emit24(0x000002 | (imm8 << 16) | ((as_ as u32) << 8) | ((at as u32) << 4));
    }

    pub fn s8i(&mut self, at: u8, as_: u8, off_bytes: u32) {
        let imm8 = off_bytes & 0xFF;
        self.emit24(0x004002 | (imm8 << 16) | ((as_ as u32) << 8) | ((at as u32) << 4));
    }

    // ---- Control flow ----

    pub fn j(&mut self, label: usize) {
        let off = self.pos();
        self.emit24(0x000006);
        self.fixups.push(Fixup {
            off,
            target: label,
            kind: FixKind::J,
        });
    }

    pub fn call0(&mut self, label: usize) {
        let off = self.pos();
        self.emit24(0x000005);
        self.fixups.push(Fixup {
            off,
            target: label,
            kind: FixKind::Call0,
        });
    }

    pub fn ret(&mut self) {
        self.emit24(0x000080);
    }

    pub fn nop(&mut self) {
        self.emit24(0x0020F0);
    }

    pub fn waiti(&mut self, lvl: u8) {
        self.emit24(0x007000 | (((lvl & 0xF) as u32) << 8));
    }

    pub fn break_(&mut self, s: u8, t: u8) {
        self.emit24(0x004000 | (((s & 0xF) as u32) << 8) | (((t & 0xF) as u32) << 4));
    }

    pub fn rsil(&mut self, at: u8, lvl: u8) {
        self.emit24(0x006000 | (((lvl & 0xF) as u32) << 8) | ((at as u32) << 4));
    }

    pub fn beqz(&mut self, as_: u8, label: usize) {
        let off = self.pos();
        self.emit24(0x000016 | ((as_ as u32) << 8));
        self.fixups.push(Fixup {
            off,
            target: label,
            kind: FixKind::Bri12,
        });
    }

    pub fn bnez(&mut self, as_: u8, label: usize) {
        let off = self.pos();
        self.emit24(0x000056 | ((as_ as u32) << 8));
        self.fixups.push(Fixup {
            off,
            target: label,
            kind: FixKind::Bri12,
        });
    }

    /// Long-range branch-if-zero using inverted short skip + `j`.
    pub fn beqz_far(&mut self, as_: u8, label: usize) {
        let skip = self.new_label();
        self.bnez(as_, skip);
        self.j(label);
        self.bind(skip);
    }

    pub fn bnez_far(&mut self, as_: u8, label: usize) {
        let skip = self.new_label();
        self.beqz(as_, skip);
        self.j(label);
        self.bind(skip);
    }

    fn brr(&mut self, r_op: u8, s: u8, t: u8, label: usize) {
        let off = self.pos();
        self.emit24(0x000007 | ((r_op as u32) << 12) | ((s as u32) << 8) | ((t as u32) << 4));
        self.fixups.push(Fixup {
            off,
            target: label,
            kind: FixKind::Brr,
        });
    }

    pub fn beq(&mut self, s: u8, t: u8, label: usize) {
        self.brr(1, s, t, label);
    }
    pub fn blt(&mut self, s: u8, t: u8, label: usize) {
        self.brr(2, s, t, label);
    }
    pub fn bltu(&mut self, s: u8, t: u8, label: usize) {
        self.brr(3, s, t, label);
    }
    pub fn bne(&mut self, s: u8, t: u8, label: usize) {
        self.brr(9, s, t, label);
    }
    pub fn bge(&mut self, s: u8, t: u8, label: usize) {
        self.brr(10, s, t, label);
    }
    pub fn bgeu(&mut self, s: u8, t: u8, label: usize) {
        self.brr(11, s, t, label);
    }

    /// Patch data literal addresses and emit final `[j _start, 0x00, literal_pool, code]`.
    pub fn finalize(mut self, data_base: u32) -> Result<Vec<u8>, String> {
        for (lit_idx, doff) in &self.data_lits {
            self.literals[*lit_idx] = data_base.wrapping_add(*doff);
        }

        let pool_start: usize = 4; // after 3-byte `j _start` + 1-byte pad
        let code_start: usize = pool_start + self.literals.len() * 4;

        for f in self.fixups.clone() {
            let final_pc = code_start + f.off;
            match f.kind {
                FixKind::J => {
                    let target_pc = code_start
                        + self.labels[f.target]
                            .ok_or_else(|| format!("unbound Xtensa label {}", f.target))?;
                    let rel = (target_pc as i64) - (final_pc as i64 + 4);
                    if !(-131_072..=131_071).contains(&rel) {
                        return Err(format!("Xtensa j out of range: {}", rel));
                    }
                    let old = self.read24(f.off) & 0x3F;
                    self.patch24(f.off, old | (((rel as u32) & 0x3_FFFF) << 6));
                }
                FixKind::Call0 => {
                    let target_pc = code_start
                        + self.labels[f.target]
                            .ok_or_else(|| format!("unbound Xtensa call label {}", f.target))?;
                    let pc_aligned = ((final_pc >> 2) + 1) << 2;
                    let rel_words = ((target_pc as i64) - (pc_aligned as i64)) >> 2;
                    if !(-131_072..=131_071).contains(&rel_words) {
                        return Err(format!("Xtensa call0 out of range: {}", rel_words));
                    }
                    let old = self.read24(f.off) & 0x3F;
                    self.patch24(f.off, old | (((rel_words as u32) & 0x3_FFFF) << 6));
                }
                FixKind::Bri12 => {
                    let target_pc = code_start
                        + self.labels[f.target]
                            .ok_or_else(|| format!("unbound Xtensa branch label {}", f.target))?;
                    let rel = (target_pc as i64) - (final_pc as i64 + 4);
                    if !(-2048..=2047).contains(&rel) {
                        return Err(format!("Xtensa bri12 out of range: {}", rel));
                    }
                    let old = self.read24(f.off) & 0xFFF;
                    self.patch24(f.off, old | (((rel as u32) & 0xFFF) << 12));
                }
                FixKind::Brr => {
                    let target_pc = code_start
                        + self.labels[f.target]
                            .ok_or_else(|| format!("unbound Xtensa brr label {}", f.target))?;
                    let rel = (target_pc as i64) - (final_pc as i64 + 4);
                    if !(-128..=127).contains(&rel) {
                        return Err(format!("Xtensa brr out of range: {}", rel));
                    }
                    let old = self.read24(f.off) & 0xFFFF;
                    self.patch24(f.off, old | (((rel as u32) & 0xFF) << 16));
                }
                FixKind::L32r => {
                    let lit_addr = pool_start + f.target * 4;
                    let pc_base = (final_pc + 3) & !3;
                    let rel_words = ((lit_addr as i64) - (pc_base as i64)) >> 2;
                    if !(-65536..=-1).contains(&rel_words) {
                        return Err(format!("Xtensa l32r out of range: {}", rel_words));
                    }
                    let old = self.read24(f.off) & 0xFF;
                    self.patch24(f.off, old | (((rel_words as u32) & 0xFFFF) << 8));
                }
            }
        }

        // Prefix: `j code_start` (3 bytes) + 0x00 pad + literal pool
        let mut out = Vec::with_capacity(code_start + self.code.len());
        let j_rel = (code_start as i32) - 4;
        let j_insn = 0x000006 | (((j_rel as u32) & 0x3_FFFF) << 6);
        let jb = j_insn.to_le_bytes();
        out.push(jb[0]);
        out.push(jb[1]);
        out.push(jb[2]);
        out.push(0x00);
        for &w in &self.literals {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend_from_slice(&self.code);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        Ok(out)
    }

    pub fn estimated_total_bytes(&self) -> usize {
        4 + self.literals.len() * 4 + self.code.len() + 32
    }
}
