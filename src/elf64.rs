//! Minimal static ELF64 executable writer (`EM_X86_64 = 62`, `EM_AARCH64 = 183`).
//! Zero external dependencies, zero libc, zero linker required.

pub const EM_X86_64: u16 = 62;
pub const EM_AARCH64: u16 = 183;

pub const BASE_VADDR: u64 = 0x0040_0000;

pub fn align_up(v: u64, align: u64) -> u64 {
    (v + (align - 1)) & !(align - 1)
}

pub fn build_elf64(
    e_machine: u16,
    text: &[u8],
    data: &[u8],
    text_vaddr: u64,
    data_vaddr: u64,
    entry_offset: u64,
) -> Vec<u8> {
    let ehdr_size = 64u64;
    let phdr_size = 56u64;
    let has_data = !data.is_empty();
    let phnum: u16 = if has_data { 2 } else { 1 };

    let text_off = 0x1000u64; // page-aligned so offset % 0x1000 == vaddr % 0x1000
    let data_off = align_up(text_off + text.len() as u64, 0x1000);

    let shstrtab: &[u8] = if has_data {
        b"\0.text\0.data\0.shstrtab\0"
    } else {
        b"\0.text\0.shstrtab\0"
    };
    let shstr_off = if has_data {
        data_off + data.len() as u64
    } else {
        text_off + text.len() as u64
    };
    let shoff = align_up(shstr_off + shstrtab.len() as u64, 8);
    let shnum: u16 = if has_data { 4 } else { 3 };
    let shstrndx: u16 = shnum - 1;

    let mut out = Vec::new();
    // e_ident (16 bytes)
    out.extend_from_slice(b"\x7FELF");
    out.push(2); // ELFCLASS64
    out.push(1); // ELFDATA2LSB
    out.push(1); // EV_CURRENT
    out.extend_from_slice(&[0u8; 9]);

    push_u16(&mut out, 2); // ET_EXEC
    push_u16(&mut out, e_machine);
    push_u32(&mut out, 1); // EV_CURRENT
    push_u64(&mut out, text_vaddr + entry_offset);
    push_u64(&mut out, ehdr_size); // e_phoff
    push_u64(&mut out, shoff); // e_shoff
    push_u32(&mut out, 0); // e_flags
    push_u16(&mut out, ehdr_size as u16);
    push_u16(&mut out, phdr_size as u16);
    push_u16(&mut out, phnum);
    push_u16(&mut out, 64); // e_shentsize
    push_u16(&mut out, shnum);
    push_u16(&mut out, shstrndx);

    // PT_LOAD: .text (PF_R | PF_X)
    write_phdr(&mut out, 1, 5, text_off, text_vaddr, text.len() as u64, text.len() as u64, 0x1000);
    if has_data {
        // PT_LOAD: .data (PF_R | PF_W)
        write_phdr(&mut out, 1, 6, data_off, data_vaddr, data.len() as u64, data.len() as u64, 0x1000);
    }

    pad_to(&mut out, text_off as usize);
    out.extend_from_slice(text);
    if has_data {
        pad_to(&mut out, data_off as usize);
        out.extend_from_slice(data);
    }
    pad_to(&mut out, shstr_off as usize);
    out.extend_from_slice(shstrtab);
    pad_to(&mut out, shoff as usize);

    // [0] SHT_NULL
    write_shdr(&mut out, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    // [1] .text
    write_shdr(&mut out, 1, 1, 6, text_vaddr, text_off, text.len() as u64, 0, 0, 16, 0);
    if has_data {
        // [2] .data
        write_shdr(&mut out, 7, 1, 3, data_vaddr, data_off, data.len() as u64, 0, 0, 8, 0);
        // [3] .shstrtab
        write_shdr(&mut out, 13, 3, 0, 0, shstr_off, shstrtab.len() as u64, 0, 0, 1, 0);
    } else {
        write_shdr(&mut out, 7, 3, 0, 0, shstr_off, shstrtab.len() as u64, 0, 0, 1, 0);
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn write_phdr(
    out: &mut Vec<u8>,
    p_type: u32,
    p_flags: u32,
    p_offset: u64,
    p_vaddr: u64,
    p_filesz: u64,
    p_memsz: u64,
    p_align: u64,
) {
    push_u32(out, p_type);
    push_u32(out, p_flags);
    push_u64(out, p_offset);
    push_u64(out, p_vaddr);
    push_u64(out, p_vaddr); // p_paddr
    push_u64(out, p_filesz);
    push_u64(out, p_memsz);
    push_u64(out, p_align);
}

#[allow(clippy::too_many_arguments)]
fn write_shdr(
    out: &mut Vec<u8>,
    sh_name: u32,
    sh_type: u32,
    sh_flags: u64,
    sh_addr: u64,
    sh_offset: u64,
    sh_size: u64,
    sh_link: u32,
    sh_info: u32,
    sh_addralign: u64,
    sh_entsize: u64,
) {
    push_u32(out, sh_name);
    push_u32(out, sh_type);
    push_u64(out, sh_flags);
    push_u64(out, sh_addr);
    push_u64(out, sh_offset);
    push_u64(out, sh_size);
    push_u32(out, sh_link);
    push_u32(out, sh_info);
    push_u64(out, sh_addralign);
    push_u64(out, sh_entsize);
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn pad_to(out: &mut Vec<u8>, n: usize) {
    if out.len() < n {
        out.resize(n, 0);
    }
}
