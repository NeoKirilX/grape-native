//! Pure-Rust RISC-V RV32IM machine-code encoder with label & fixup support.

#![allow(dead_code)]

pub const ZERO: u8 = 0; // x0: hardwired zero
pub const RA: u8 = 1; // x1: return address
pub const SP: u8 = 2; // x2: stack pointer
pub const GP: u8 = 3; // x3: global pointer
pub const TP: u8 = 4; // x4: thread pointer
pub const T0: u8 = 5; // x5: temp
pub const T1: u8 = 6; // x6: temp
pub const T2: u8 = 7; // x7: temp
pub const S0: u8 = 8; // x8: saved / frame pointer
pub const S1: u8 = 9; // x9: saved
pub const A0: u8 = 10; // x10: arg0 / ret0
pub const A1: u8 = 11; // x11: arg1 / ret1
pub const A2: u8 = 12;
pub const A3: u8 = 13;
pub const A4: u8 = 14;
pub const A5: u8 = 15;
pub const A6: u8 = 16;
pub const A7: u8 = 17;
pub const S2: u8 = 18;
pub const S3: u8 = 19;
pub const S4: u8 = 20;
pub const S5: u8 = 21;
pub const S6: u8 = 22;
pub const S7: u8 = 23;
pub const T3: u8 = 28;
pub const T4: u8 = 29;
pub const T5: u8 = 30;
pub const T6: u8 = 31;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixupKind {
    Branch, // B-type: ±4 KiB
    Jal,    // J-type: ±1 MiB
    HiLo,   // lui rd, %hi(addr) + addi rd, rd, %lo(addr)
}

#[derive(Clone, Debug)]
struct Fixup {
    offset: usize,
    target: usize, // label index
    kind: FixupKind,
}

#[derive(Default)]
pub struct Rv32Asm {
    pub code: Vec<u8>,
    labels: Vec<Option<usize>>,
    fixups: Vec<Fixup>,
}

impl Rv32Asm {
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

    pub fn align4(&mut self) {
        while !self.code.len().is_multiple_of(4) {
            self.code.push(0);
        }
    }

    pub fn emit32(&mut self, insn: u32) {
        self.code.extend_from_slice(&insn.to_le_bytes());
    }

    pub fn patch_u32(&mut self, offset: usize, insn: u32) {
        self.code[offset..offset + 4].copy_from_slice(&insn.to_le_bytes());
    }

    pub fn read_u32(&self, offset: usize) -> u32 {
        u32::from_le_bytes([
            self.code[offset],
            self.code[offset + 1],
            self.code[offset + 2],
            self.code[offset + 3],
        ])
    }

    // ---- Encoding helpers ----

    fn enc_r(opcode: u32, rd: u8, funct3: u32, rs1: u8, rs2: u8, funct7: u32) -> u32 {
        (funct7 << 25)
            | ((rs2 as u32) << 20)
            | ((rs1 as u32) << 15)
            | (funct3 << 12)
            | ((rd as u32) << 7)
            | opcode
    }

    fn enc_i(opcode: u32, rd: u8, funct3: u32, rs1: u8, imm12: i32) -> u32 {
        (((imm12 as u32) & 0xFFF) << 20)
            | ((rs1 as u32) << 15)
            | (funct3 << 12)
            | ((rd as u32) << 7)
            | opcode
    }

    fn enc_s(opcode: u32, funct3: u32, rs1: u8, rs2: u8, imm12: i32) -> u32 {
        let u = (imm12 as u32) & 0xFFF;
        (((u >> 5) & 0x7F) << 25)
            | ((rs2 as u32) << 20)
            | ((rs1 as u32) << 15)
            | (funct3 << 12)
            | ((u & 0x1F) << 7)
            | opcode
    }

    fn enc_b(funct3: u32, rs1: u8, rs2: u8, imm: i32) -> u32 {
        let u = imm as u32;
        (((u >> 12) & 1) << 31)
            | (((u >> 5) & 0x3F) << 25)
            | ((rs2 as u32) << 20)
            | ((rs1 as u32) << 15)
            | (funct3 << 12)
            | (((u >> 1) & 0xF) << 8)
            | (((u >> 11) & 1) << 7)
            | 0x63
    }

    fn enc_u(opcode: u32, rd: u8, imm20: u32) -> u32 {
        (imm20 << 12) | ((rd as u32) << 7) | opcode
    }

    fn enc_j(rd: u8, imm: i32) -> u32 {
        let u = imm as u32;
        (((u >> 20) & 1) << 31)
            | (((u >> 1) & 0x3FF) << 21)
            | (((u >> 11) & 1) << 20)
            | (((u >> 12) & 0xFF) << 12)
            | ((rd as u32) << 7)
            | 0x6F
    }

    // ---- RV32I ALU ----

    pub fn add(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 0, rs1, rs2, 0x00));
    }
    pub fn sub(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 0, rs1, rs2, 0x20));
    }
    pub fn sll(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 1, rs1, rs2, 0x00));
    }
    pub fn slt(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 2, rs1, rs2, 0x00));
    }
    pub fn sltu(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 3, rs1, rs2, 0x00));
    }
    pub fn xor(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 4, rs1, rs2, 0x00));
    }
    pub fn srl(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 5, rs1, rs2, 0x00));
    }
    pub fn sra(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 5, rs1, rs2, 0x20));
    }
    pub fn or(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 6, rs1, rs2, 0x00));
    }
    pub fn and(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 7, rs1, rs2, 0x00));
    }

    // ---- RV32M Multiply / Divide ----

    pub fn mul(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 0, rs1, rs2, 0x01));
    }
    pub fn mulh(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 1, rs1, rs2, 0x01));
    }
    pub fn mulhu(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 3, rs1, rs2, 0x01));
    }
    pub fn div(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 4, rs1, rs2, 0x01));
    }
    pub fn divu(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 5, rs1, rs2, 0x01));
    }
    pub fn rem(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 6, rs1, rs2, 0x01));
    }
    pub fn remu(&mut self, rd: u8, rs1: u8, rs2: u8) {
        self.emit32(Self::enc_r(0x33, rd, 7, rs1, rs2, 0x01));
    }

    // ---- Immediate ALU ----

    pub fn addi(&mut self, rd: u8, rs1: u8, imm: i32) {
        self.emit32(Self::enc_i(0x13, rd, 0, rs1, imm));
    }
    pub fn slti(&mut self, rd: u8, rs1: u8, imm: i32) {
        self.emit32(Self::enc_i(0x13, rd, 2, rs1, imm));
    }
    pub fn sltiu(&mut self, rd: u8, rs1: u8, imm: i32) {
        self.emit32(Self::enc_i(0x13, rd, 3, rs1, imm));
    }
    pub fn xori(&mut self, rd: u8, rs1: u8, imm: i32) {
        self.emit32(Self::enc_i(0x13, rd, 4, rs1, imm));
    }
    pub fn ori(&mut self, rd: u8, rs1: u8, imm: i32) {
        self.emit32(Self::enc_i(0x13, rd, 6, rs1, imm));
    }
    pub fn andi(&mut self, rd: u8, rs1: u8, imm: i32) {
        self.emit32(Self::enc_i(0x13, rd, 7, rs1, imm));
    }
    pub fn slli(&mut self, rd: u8, rs1: u8, shamt: u8) {
        self.emit32(Self::enc_i(0x13, rd, 1, rs1, (shamt & 0x1F) as i32));
    }
    pub fn srli(&mut self, rd: u8, rs1: u8, shamt: u8) {
        self.emit32(Self::enc_i(0x13, rd, 5, rs1, (shamt & 0x1F) as i32));
    }
    pub fn srai(&mut self, rd: u8, rs1: u8, shamt: u8) {
        self.emit32(Self::enc_i(
            0x13,
            rd,
            5,
            rs1,
            (0x400 | (shamt & 0x1F) as u32) as i32,
        ));
    }

    // ---- Upper imm ----

    pub fn lui(&mut self, rd: u8, imm20: u32) {
        self.emit32(Self::enc_u(0x37, rd, imm20 & 0xFFFFF));
    }
    pub fn auipc(&mut self, rd: u8, imm20: u32) {
        self.emit32(Self::enc_u(0x17, rd, imm20 & 0xFFFFF));
    }

    // ---- Loads / Stores ----

    pub fn lb(&mut self, rd: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_i(0x03, rd, 0, rs1, off));
    }
    pub fn lh(&mut self, rd: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_i(0x03, rd, 1, rs1, off));
    }
    pub fn lw(&mut self, rd: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_i(0x03, rd, 2, rs1, off));
    }
    pub fn lbu(&mut self, rd: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_i(0x03, rd, 4, rs1, off));
    }
    pub fn lhu(&mut self, rd: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_i(0x03, rd, 5, rs1, off));
    }

    pub fn sb(&mut self, rs2: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_s(0x23, 0, rs1, rs2, off));
    }
    pub fn sh(&mut self, rs2: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_s(0x23, 1, rs1, rs2, off));
    }
    pub fn sw(&mut self, rs2: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_s(0x23, 2, rs1, rs2, off));
    }

    // ---- Control flow ----

    pub fn beq(&mut self, rs1: u8, rs2: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_b(0, rs1, rs2, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Branch,
        });
    }

    pub fn bne(&mut self, rs1: u8, rs2: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_b(1, rs1, rs2, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Branch,
        });
    }

    pub fn blt(&mut self, rs1: u8, rs2: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_b(4, rs1, rs2, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Branch,
        });
    }

    pub fn bge(&mut self, rs1: u8, rs2: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_b(5, rs1, rs2, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Branch,
        });
    }

    pub fn bltu(&mut self, rs1: u8, rs2: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_b(6, rs1, rs2, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Branch,
        });
    }

    pub fn bgeu(&mut self, rs1: u8, rs2: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_b(7, rs1, rs2, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Branch,
        });
    }

    /// Long-range branch (works up to ±1 MiB using inverted branch + jal).
    pub fn beqz_far(&mut self, rs1: u8, label: usize) {
        self.emit32(Self::enc_b(1, rs1, ZERO, 8)); // bne rs1, x0, +8
        self.j(label);
    }

    pub fn bnez_far(&mut self, rs1: u8, label: usize) {
        self.emit32(Self::enc_b(0, rs1, ZERO, 8)); // beq rs1, x0, +8
        self.j(label);
    }

    pub fn jal(&mut self, rd: u8, label: usize) {
        let off = self.pos();
        self.emit32(Self::enc_j(rd, 0));
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::Jal,
        });
    }

    pub fn jalr(&mut self, rd: u8, rs1: u8, off: i32) {
        self.emit32(Self::enc_i(0x67, rd, 0, rs1, off));
    }

    pub fn j(&mut self, label: usize) {
        self.jal(ZERO, label);
    }

    pub fn call(&mut self, label: usize) {
        self.jal(RA, label);
    }

    pub fn ret(&mut self) {
        self.jalr(ZERO, RA, 0);
    }

    pub fn ecall(&mut self) {
        self.emit32(0x0000_0073);
    }

    pub fn ebreak(&mut self) {
        self.emit32(0x0010_0073);
    }

    pub fn wfi(&mut self) {
        self.emit32(0x1050_0073);
    }

    pub fn fence(&mut self) {
        self.emit32(0x0FF0_000F);
    }

    // ---- Pseudo-instructions ----

    pub fn nop(&mut self) {
        self.addi(ZERO, ZERO, 0);
    }

    pub fn mv(&mut self, rd: u8, rs: u8) {
        if rd != rs {
            self.addi(rd, rs, 0);
        }
    }

    pub fn neg(&mut self, rd: u8, rs: u8) {
        self.sub(rd, ZERO, rs);
    }

    pub fn not(&mut self, rd: u8, rs: u8) {
        self.xori(rd, rs, -1);
    }

    pub fn seqz(&mut self, rd: u8, rs: u8) {
        self.sltiu(rd, rs, 1);
    }

    pub fn snez(&mut self, rd: u8, rs: u8) {
        self.sltu(rd, ZERO, rs);
    }

    pub fn beqz(&mut self, rs: u8, label: usize) {
        self.beq(rs, ZERO, label);
    }

    pub fn bnez(&mut self, rs: u8, label: usize) {
        self.bne(rs, ZERO, label);
    }

    /// Load an arbitrary 32-bit immediate into `rd` using 1 or 2 instructions.
    pub fn li(&mut self, rd: u8, val: u32) {
        let sval = val as i32;
        if (-2048..=2047).contains(&sval) {
            self.addi(rd, ZERO, sval);
        } else {
            let hi = val.wrapping_add(0x800) >> 12;
            let lo = val.wrapping_sub(hi << 12) as i32;
            self.lui(rd, hi);
            if lo != 0 {
                self.addi(rd, rd, lo);
            }
        }
    }

    /// Emit `lui rd, %hi(addr); addi rd, rd, %lo(addr)` for an absolute 32-bit address.
    pub fn li_pair(&mut self, rd: u8, val: u32) {
        let hi = val.wrapping_add(0x800) >> 12;
        let lo = val.wrapping_sub(hi << 12) as i32;
        self.lui(rd, hi);
        self.addi(rd, rd, lo);
    }

    /// Reserve a 2-instruction `lui+addi` pair patched against a label address.
    pub fn la_label(&mut self, rd: u8, label: usize) {
        let off = self.pos();
        self.lui(rd, 0);
        self.addi(rd, rd, 0);
        self.fixups.push(Fixup {
            offset: off,
            target: label,
            kind: FixupKind::HiLo,
        });
    }

    /// Resolve all pending branch/jump/label fixups using `text_base`.
    pub fn finalize(&mut self, text_base: u32) -> Result<(), String> {
        for f in self.fixups.clone() {
            let target_off = self.labels[f.target]
                .ok_or_else(|| format!("internal: unbound RV32 label {}", f.target))?;
            match f.kind {
                FixupKind::Branch => {
                    let rel = (target_off as i64) - (f.offset as i64);
                    if !(-4096..=4094).contains(&rel) || (rel & 1) != 0 {
                        return Err(format!(
                            "RV32 branch out of range (rel={} bytes at offset {})",
                            rel, f.offset
                        ));
                    }
                    let old = self.read_u32(f.offset);
                    let funct3 = (old >> 12) & 0x7;
                    let rs1 = ((old >> 15) & 0x1F) as u8;
                    let rs2 = ((old >> 20) & 0x1F) as u8;
                    self.patch_u32(f.offset, Self::enc_b(funct3, rs1, rs2, rel as i32));
                }
                FixupKind::Jal => {
                    let rel = (target_off as i64) - (f.offset as i64);
                    if !(-1_048_576..=1_048_574).contains(&rel) || (rel & 1) != 0 {
                        return Err(format!(
                            "RV32 jal out of range (rel={} bytes at offset {})",
                            rel, f.offset
                        ));
                    }
                    let old = self.read_u32(f.offset);
                    let rd = ((old >> 7) & 0x1F) as u8;
                    self.patch_u32(f.offset, Self::enc_j(rd, rel as i32));
                }
                FixupKind::HiLo => {
                    let addr = text_base.wrapping_add(target_off as u32);
                    let hi = addr.wrapping_add(0x800) >> 12;
                    let lo = addr.wrapping_sub(hi << 12) as i32;
                    let old_lui = self.read_u32(f.offset);
                    let rd = ((old_lui >> 7) & 0x1F) as u8;
                    self.patch_u32(f.offset, Self::enc_u(0x37, rd, hi));
                    self.patch_u32(f.offset + 4, Self::enc_i(0x13, rd, 0, rd, lo));
                }
            }
        }
        Ok(())
    }
}
