//! Port of `src/core/PeArch.h`: the CPU a Windows module (DLL / EXE, a PE file) was built for, from its first bytes.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// not a PE file, or cut short
    Unknown,
    /// IMAGE_FILE_MACHINE_I386: a 32-bit plugin
    X86,
    /// IMAGE_FILE_MACHINE_AMD64
    X64,
    /// IMAGE_FILE_MACHINE_ARM64 (and ARM64EC / ARM64X modules)
    Arm64,
    Other,
}

/// How many leading bytes `from_header` may need: the DOS header names where the PE header is; 4096 covers every
/// linker in use.
pub const HEADER_BYTES: usize = 4096;

pub fn from_header(data: &[u8]) -> Arch {
    if data.len() < 0x40 || data[0] != b'M' || data[1] != b'Z' {
        return Arch::Unknown;
    }
    let pe_offset = u32::from_le_bytes([data[0x3c], data[0x3d], data[0x3e], data[0x3f]]) as usize;
    if pe_offset > data.len() || data.len() - pe_offset < 6 || &data[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return Arch::Unknown;
    }
    let machine = data[pe_offset + 4] as u16 | ((data[pe_offset + 5] as u16) << 8);
    match machine {
        0x014c => Arch::X86,
        0x8664 => Arch::X64,
        0xaa64 | 0xa641 => Arch::Arm64,
        _ => Arch::Other,
    }
}

/// The module a VST3 bundle runs on this architecture, Steinberg's folder names.
pub fn vst3_folder(arch: Arch) -> &'static str {
    match arch {
        Arch::X86 => "x86-win",
        Arch::X64 => "x86_64-win",
        Arch::Arm64 => "arm64-win",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Bridge176aTests.inc
    fn pe_header(machine: u16, at: u32) -> Vec<u8> {
        let mut h = vec![0u8; at as usize + 64];
        h[0] = b'M';
        h[1] = b'Z';
        h[0x3c..0x40].copy_from_slice(&at.to_le_bytes());
        h[at as usize..at as usize + 4].copy_from_slice(b"PE\0\0");
        h[at as usize + 4] = machine as u8;
        h[at as usize + 5] = (machine >> 8) as u8;
        h
    }

    #[test]
    fn pe_machine_tells_32_bit_modules_apart() {
        let x86 = pe_header(0x014c, 0x80);
        let x64 = pe_header(0x8664, 0x80);
        let arm = pe_header(0xaa64, 0x80);
        assert_eq!(from_header(&x86), Arch::X86);
        assert_eq!(from_header(&x64), Arch::X64);
        assert_eq!(from_header(&arm), Arch::Arm64);
        let far = pe_header(0x014c, 0xe00);
        assert_eq!(from_header(&far), Arch::X86);
        let ia64 = pe_header(0x0200, 0x80);
        assert_eq!(from_header(&ia64), Arch::Other);
    }

    #[test]
    fn pe_machine_rejects_what_is_not_a_pe_file() {
        let h = pe_header(0x014c, 0x80);
        assert_eq!(from_header(&[]), Arch::Unknown);
        assert_eq!(from_header(&h[..0x30]), Arch::Unknown);
        assert_eq!(from_header(&h[..0x82]), Arch::Unknown);
        let mut bad = h.clone();
        bad[0] = b'Z';
        assert_eq!(from_header(&bad), Arch::Unknown);
        let mut no_pe = h.clone();
        no_pe[0x81] = b'X';
        assert_eq!(from_header(&no_pe), Arch::Unknown);
        let mut huge = h.clone();
        huge[0x3c..0x40].copy_from_slice(&0xfffffff0u32.to_le_bytes());
        assert_eq!(from_header(&huge), Arch::Unknown);
        let elf = [0x7f, b'E', b'L', b'F'];
        assert_eq!(from_header(&elf), Arch::Unknown);
    }

    #[test]
    fn vst3_bundle_folders_follow_steinberg_names() {
        assert_eq!(vst3_folder(Arch::X86), "x86-win");
        assert_eq!(vst3_folder(Arch::X64), "x86_64-win");
        assert_eq!(vst3_folder(Arch::Arm64), "arm64-win");
        assert!(vst3_folder(Arch::Unknown).is_empty());
    }
}
