//! ESP32 RISC-V firmware image (.bin) and ELF32 (.elf) emitters + FIPS 180-4 SHA-256.
//! Zero external dependencies.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    Rv32im,
    XtensaLx6,
    XtensaLx7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    // Xtensa (listed for completeness; no Xtensa codegen backend yet)
    Esp32,
    Esp32S2,
    Esp32S3,
    // RISC-V (all 11 existing Espressif RISC-V targets in esptool v5.7.0)
    Esp32C3,
    Esp32C2,
    Esp32C6,
    Esp32H2,
    Esp32P4,
    Esp32C61,
    Esp32C5,
    Esp32H21,
    Esp32H4,
    Esp32E22,
    Esp32S31,
}

#[derive(Clone, Copy, Debug)]
pub struct ChipSpec {
    pub cli_name: &'static str,
    pub name: &'static str,
    pub chip_id: u16,
    pub arch: Arch,
    pub iram_base: u32,
    pub dram_base: u32,
    pub sp_top: u32,
    /// If true, IRAM and DRAM alias the same physical SRAM, so DRAM is shifted past .text.
    pub alias_iram_dram: bool,
    pub uart0_base: u32,
    pub gpio_base: u32,
    pub io_mux_base: u32,
    /// Set to 0 if RTC_CNTL / SWD disable uses a different LP_WDT layout.
    pub rtc_cntl_base: u32,
    pub timg0_base: u32,
    pub cpu_mhz: u32,
    pub status: &'static str,
}

pub const ALL_CHIPS: [Chip; 14] = [
    Chip::Esp32,
    Chip::Esp32S2,
    Chip::Esp32S3,
    Chip::Esp32C3,
    Chip::Esp32C2,
    Chip::Esp32C6,
    Chip::Esp32H2,
    Chip::Esp32P4,
    Chip::Esp32C61,
    Chip::Esp32C5,
    Chip::Esp32H21,
    Chip::Esp32H4,
    Chip::Esp32E22,
    Chip::Esp32S31,
];

impl Chip {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "esp32" | "wroom" | "wrover" => Some(Self::Esp32),
            "esp32s2" | "s2" => Some(Self::Esp32S2),
            "esp32s3" | "s3" => Some(Self::Esp32S3),
            "esp32c3" | "c3" => Some(Self::Esp32C3),
            "esp32c2" | "c2" | "esp8684" => Some(Self::Esp32C2),
            "esp32c6" | "c6" => Some(Self::Esp32C6),
            "esp32h2" | "h2" => Some(Self::Esp32H2),
            "esp32p4" | "p4" => Some(Self::Esp32P4),
            "esp32c61" | "c61" => Some(Self::Esp32C61),
            "esp32c5" | "c5" => Some(Self::Esp32C5),
            "esp32h21" | "h21" => Some(Self::Esp32H21),
            "esp32h4" | "h4" => Some(Self::Esp32H4),
            "esp32e22" | "e22" => Some(Self::Esp32E22),
            "esp32s31" | "s31" => Some(Self::Esp32S31),
            _ => None,
        }
    }

    pub fn spec(self) -> ChipSpec {
        match self {
            // --- Xtensa LX6 / LX7 family (full CALL0 native codegen!) ---
            Chip::Esp32 => ChipSpec {
                cli_name: "esp32",
                name: "ESP32",
                chip_id: 0,
                arch: Arch::XtensaLx6,
                iram_base: 0x4008_0000,
                dram_base: 0x3FFB_0000,
                sp_top: 0x3FFF_0000,
                alias_iram_dram: false,
                uart0_base: 0x3FF4_0000,
                gpio_base: 0x3FF4_4000,
                io_mux_base: 0x3FF4_9000,
                rtc_cntl_base: 0x3FF4_8000,
                timg0_base: 0x3FF5_F000,
                cpu_mhz: 240,
                status: "Xtensa LX6 + UART0/GPIO/WDT (CALL0)",
            },
            Chip::Esp32S2 => ChipSpec {
                cli_name: "esp32s2",
                name: "ESP32-S2",
                chip_id: 2,
                arch: Arch::XtensaLx7,
                iram_base: 0x4002_0000,
                dram_base: 0x3FFB_0000,
                sp_top: 0x3FFF_0000,
                alias_iram_dram: false,
                uart0_base: 0x3F40_0000,
                gpio_base: 0x3F40_4000,
                io_mux_base: 0x3F40_9000,
                rtc_cntl_base: 0x3F40_8000,
                timg0_base: 0x3F41_F000,
                cpu_mhz: 240,
                status: "Xtensa LX7 + UART0/GPIO/WDT (CALL0)",
            },
            Chip::Esp32S3 => ChipSpec {
                cli_name: "esp32s3",
                name: "ESP32-S3",
                chip_id: 9,
                arch: Arch::XtensaLx7,
                iram_base: 0x4037_0000,
                dram_base: 0x3FC8_8000,
                sp_top: 0x3FCF_0000,
                alias_iram_dram: true,
                uart0_base: 0x6000_0000,
                gpio_base: 0x6000_4000,
                io_mux_base: 0x6000_9000,
                rtc_cntl_base: 0x6000_8000,
                timg0_base: 0x6001_F000,
                cpu_mhz: 240,
                status: "Xtensa LX7 + UART0/GPIO/WDT (CALL0)",
            },

            // --- RISC-V family (all 11 targets verified against esptool v5.7.0) ---
            Chip::Esp32C3 => ChipSpec {
                cli_name: "esp32c3",
                name: "ESP32-C3",
                chip_id: 5,
                arch: Arch::Rv32im,
                iram_base: 0x4038_0000,
                dram_base: 0x3FC8_0000,
                sp_top: 0x3FCC_0000,
                alias_iram_dram: true,
                uart0_base: 0x6000_0000,
                gpio_base: 0x6000_4000,
                io_mux_base: 0x6000_9000,
                rtc_cntl_base: 0x6000_8000,
                timg0_base: 0x6001_F000,
                cpu_mhz: 160,
                status: "RV32IM + UART0/GPIO/IO_MUX/WDT",
            },
            Chip::Esp32C2 => ChipSpec {
                cli_name: "esp32c2",
                name: "ESP32-C2",
                chip_id: 12,
                arch: Arch::Rv32im,
                iram_base: 0x4038_0000,
                dram_base: 0x3FCA_0000,
                sp_top: 0x3FCC_0000,
                alias_iram_dram: true,
                uart0_base: 0x6000_0000,
                gpio_base: 0x6000_4000,
                io_mux_base: 0x6000_9000,
                rtc_cntl_base: 0x6000_8000,
                timg0_base: 0x6001_F000,
                cpu_mhz: 120,
                status: "RV32IM + UART0/GPIO/IO_MUX/WDT",
            },
            Chip::Esp32C6 => ChipSpec {
                cli_name: "esp32c6",
                name: "ESP32-C6",
                chip_id: 13,
                arch: Arch::Rv32im,
                iram_base: 0x4080_0000,
                dram_base: 0x4080_0000,
                sp_top: 0x4087_0000,
                alias_iram_dram: true,
                uart0_base: 0x6000_0000,
                gpio_base: 0x6009_1000,
                io_mux_base: 0x6009_0000,
                rtc_cntl_base: 0,
                timg0_base: 0x6000_8000,
                cpu_mhz: 160,
                status: "RV32IM + UART0/GPIO/TIMG0",
            },
            Chip::Esp32H2 => ChipSpec {
                cli_name: "esp32h2",
                name: "ESP32-H2",
                chip_id: 16,
                arch: Arch::Rv32im,
                iram_base: 0x4080_0000,
                dram_base: 0x4080_0000,
                sp_top: 0x4084_0000,
                alias_iram_dram: true,
                uart0_base: 0x6000_0000,
                gpio_base: 0x6009_1000,
                io_mux_base: 0x6009_0000,
                rtc_cntl_base: 0,
                timg0_base: 0x6000_9000,
                cpu_mhz: 96,
                status: "RV32IM + UART0/GPIO/TIMG0",
            },
            Chip::Esp32P4 => ChipSpec {
                cli_name: "esp32p4",
                name: "ESP32-P4",
                chip_id: 18,
                arch: Arch::Rv32im,
                iram_base: 0x4FF0_0000,
                dram_base: 0x4FF0_0000,
                sp_top: 0x4FF8_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 360,
                status: "RV32IM image + MMIO (HP bus, verify TRM)",
            },
            Chip::Esp32C61 => ChipSpec {
                cli_name: "esp32c61",
                name: "ESP32-C61",
                chip_id: 20,
                arch: Arch::Rv32im,
                iram_base: 0x4080_0000,
                dram_base: 0x4080_0000,
                sp_top: 0x4085_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 160,
                status: "RV32IM image + MMIO (verify TRM)",
            },
            Chip::Esp32C5 => ChipSpec {
                cli_name: "esp32c5",
                name: "ESP32-C5",
                chip_id: 23,
                arch: Arch::Rv32im,
                iram_base: 0x4080_0000,
                dram_base: 0x4080_0000,
                sp_top: 0x4085_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 240,
                status: "RV32IM image + MMIO (verify TRM)",
            },
            Chip::Esp32H21 => ChipSpec {
                cli_name: "esp32h21",
                name: "ESP32-H21",
                chip_id: 25,
                arch: Arch::Rv32im,
                iram_base: 0x4080_0000,
                dram_base: 0x4080_0000,
                sp_top: 0x4084_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 96,
                status: "RV32IM image + MMIO (verify TRM)",
            },
            Chip::Esp32H4 => ChipSpec {
                cli_name: "esp32h4",
                name: "ESP32-H4",
                chip_id: 28,
                arch: Arch::Rv32im,
                iram_base: 0x4081_0000,
                dram_base: 0x4081_0000,
                sp_top: 0x4085_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 96,
                status: "RV32IM image + MMIO (verify TRM)",
            },
            Chip::Esp32E22 => ChipSpec {
                cli_name: "esp32e22",
                name: "ESP32-E22",
                chip_id: 31,
                arch: Arch::Rv32im,
                iram_base: 0x3100_0000,
                dram_base: 0x3100_0000,
                sp_top: 0x3118_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 500,
                status: "RV32IM image + MMIO (Wi-Fi 6E RCP)",
            },
            Chip::Esp32S31 => ChipSpec {
                cli_name: "esp32s31",
                name: "ESP32-S31",
                chip_id: 32,
                arch: Arch::Rv32im,
                iram_base: 0x2F00_0000,
                dram_base: 0x2F00_0000,
                sp_top: 0x2F07_0000,
                alias_iram_dram: true,
                uart0_base: 0,
                gpio_base: 0,
                io_mux_base: 0,
                rtc_cntl_base: 0,
                timg0_base: 0,
                cpu_mhz: 320,
                status: "RV32IM image + MMIO (verify TRM)",
            },
        }
    }
}

pub struct Segment {
    pub load_addr: u32,
    pub data: Vec<u8>,
}

/// Build an Espressif firmware image (.bin) compatible with `esptool image-info` and ROM bootloader.
pub fn build_esp_bin(spec: &ChipSpec, entry_addr: u32, segments: &[Segment]) -> Vec<u8> {
    let mut out = Vec::new();

    // Common image header (8 bytes)
    out.push(0xE9); // magic
    out.push(segments.len() as u8);
    out.push(0x02); // flash mode: DIO
    out.push(0x20); // flash size: 4MB (high nibble 2), flash freq: 40MHz (low nibble 0)
    out.extend_from_slice(&entry_addr.to_le_bytes());

    // Extended image header (16 bytes)
    out.push(0xEE); // wp_pin disabled
    out.extend_from_slice(&[0u8; 3]); // spi_pin_drv
    out.extend_from_slice(&spec.chip_id.to_le_bytes());
    out.push(0); // min_chip_rev (legacy)
    out.extend_from_slice(&0u16.to_le_bytes()); // min_chip_rev_full
    out.extend_from_slice(&0u16.to_le_bytes()); // max_chip_rev_full
    out.extend_from_slice(&[0u8; 4]); // reserved
    out.push(1); // hash_appended = true (32-byte SHA-256 footer)

    // Segments + XOR checksum (init 0xEF over segment payloads)
    let mut checksum: u8 = 0xEF;
    for seg in segments {
        let mut padded = seg.data.clone();
        while !padded.len().is_multiple_of(4) {
            padded.push(0);
        }
        out.extend_from_slice(&seg.load_addr.to_le_bytes());
        out.extend_from_slice(&(padded.len() as u32).to_le_bytes());
        for &b in &padded {
            checksum ^= b;
        }
        out.extend_from_slice(&padded);
    }

    // Pad so total length up to and including checksum byte is a multiple of 16.
    while out.len() % 16 != 15 {
        out.push(0);
    }
    out.push(checksum);

    // Append SHA-256 digest of everything written so far.
    let digest = sha256(&out);
    out.extend_from_slice(&digest);
    out
}

/// Build a minimal static ELF32 executable (`e_machine`: 243 = RV32, 94 = Xtensa).
pub fn build_elf32(
    entry_addr: u32,
    text_addr: u32,
    text: &[u8],
    data_addr: u32,
    data: &[u8],
) -> Vec<u8> {
    build_elf32_machine(243, entry_addr, text_addr, text, data_addr, data)
}

pub fn build_elf32_xtensa(
    entry_addr: u32,
    text_addr: u32,
    text: &[u8],
    data_addr: u32,
    data: &[u8],
) -> Vec<u8> {
    build_elf32_machine(94, entry_addr, text_addr, text, data_addr, data)
}

fn build_elf32_machine(
    e_machine: u16,
    entry_addr: u32,
    text_addr: u32,
    text: &[u8],
    data_addr: u32,
    data: &[u8],
) -> Vec<u8> {
    let ehdr_size = 52u32;
    let phdr_size = 32u32;
    let has_data = !data.is_empty();
    let phnum: u16 = if has_data { 2 } else { 1 };

    let text_off = align_up(ehdr_size + phdr_size * (phnum as u32), 16);
    let data_off = align_up(text_off + (text.len() as u32), 16);

    let shstrtab: &[u8] = if has_data {
        b"\0.text\0.data\0.shstrtab\0"
    } else {
        b"\0.text\0.shstrtab\0"
    };
    let shstr_off = if has_data {
        data_off + (data.len() as u32)
    } else {
        text_off + (text.len() as u32)
    };
    let shoff = align_up(shstr_off + (shstrtab.len() as u32), 4);
    let shnum: u16 = if has_data { 4 } else { 3 };
    let shstrndx: u16 = shnum - 1;

    let mut out = Vec::new();
    // e_ident (16 bytes)
    out.extend_from_slice(b"\x7FELF");
    out.push(1); // ELFCLASS32
    out.push(1); // ELFDATA2LSB
    out.push(1); // EV_CURRENT
    out.extend_from_slice(&[0u8; 9]);

    push_u16(&mut out, 2); // e_type = ET_EXEC
    push_u16(&mut out, e_machine); // 243=EM_RISCV, 94=EM_XTENSA
    push_u32(&mut out, 1); // e_version
    push_u32(&mut out, entry_addr); // e_entry
    push_u32(&mut out, ehdr_size); // e_phoff
    push_u32(&mut out, shoff); // e_shoff
    push_u32(&mut out, 0); // e_flags (soft-float RV32)
    push_u16(&mut out, ehdr_size as u16);
    push_u16(&mut out, phdr_size as u16);
    push_u16(&mut out, phnum);
    push_u16(&mut out, 40); // e_shentsize
    push_u16(&mut out, shnum);
    push_u16(&mut out, shstrndx);

    // Program header: .text (PT_LOAD, PF_R | PF_X)
    write_phdr(&mut out, 1, text_off, text_addr, text.len() as u32, text.len() as u32, 5, 16);
    if has_data {
        // Program header: .data (PT_LOAD, PF_R | PF_W)
        write_phdr(&mut out, 1, data_off, data_addr, data.len() as u32, data.len() as u32, 6, 16);
    }

    // .text payload
    pad_to(&mut out, text_off as usize);
    out.extend_from_slice(text);

    // .data payload
    if has_data {
        pad_to(&mut out, data_off as usize);
        out.extend_from_slice(data);
    }

    // .shstrtab payload
    pad_to(&mut out, shstr_off as usize);
    out.extend_from_slice(shstrtab);

    // Section headers
    pad_to(&mut out, shoff as usize);
    // [0] SHT_NULL
    write_shdr(&mut out, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    // [1] .text
    write_shdr(&mut out, 1, 1, 6, text_addr, text_off, text.len() as u32, 0, 0, 4, 0);
    if has_data {
        // [2] .data
        write_shdr(&mut out, 7, 1, 3, data_addr, data_off, data.len() as u32, 0, 0, 4, 0);
        // [3] .shstrtab
        write_shdr(&mut out, 13, 3, 0, 0, shstr_off, shstrtab.len() as u32, 0, 0, 1, 0);
    } else {
        // [2] .shstrtab
        write_shdr(&mut out, 7, 3, 0, 0, shstr_off, shstrtab.len() as u32, 0, 0, 1, 0);
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn write_phdr(
    out: &mut Vec<u8>,
    p_type: u32,
    p_offset: u32,
    p_vaddr: u32,
    p_filesz: u32,
    p_memsz: u32,
    p_flags: u32,
    p_align: u32,
) {
    push_u32(out, p_type);
    push_u32(out, p_offset);
    push_u32(out, p_vaddr);
    push_u32(out, p_vaddr); // p_paddr
    push_u32(out, p_filesz);
    push_u32(out, p_memsz);
    push_u32(out, p_flags);
    push_u32(out, p_align);
}

#[allow(clippy::too_many_arguments)]
fn write_shdr(
    out: &mut Vec<u8>,
    sh_name: u32,
    sh_type: u32,
    sh_flags: u32,
    sh_addr: u32,
    sh_offset: u32,
    sh_size: u32,
    sh_link: u32,
    sh_info: u32,
    sh_addralign: u32,
    sh_entsize: u32,
) {
    push_u32(out, sh_name);
    push_u32(out, sh_type);
    push_u32(out, sh_flags);
    push_u32(out, sh_addr);
    push_u32(out, sh_offset);
    push_u32(out, sh_size);
    push_u32(out, sh_link);
    push_u32(out, sh_info);
    push_u32(out, sh_addralign);
    push_u32(out, sh_entsize);
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn pad_to(out: &mut Vec<u8>, n: usize) {
    if out.len() < n {
        out.resize(n, 0);
    }
}
pub fn align_up(v: u32, align: u32) -> u32 {
    (v + (align - 1)) & !(align - 1)
}

/// Pure-Rust FIPS 180-4 SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in msg.chunks_exact(64) {
        for (i, item) in w.iter_mut().take(16).enumerate() {
            *item = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
