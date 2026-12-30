//! Memory speed from the PC's firmware tables. XMP or EXPO switching itself off after a BIOS
//! update is a classic cause of sudden stutters, and nothing in Windows' settings shows it.

/// `table` is the structure table itself, without the header Windows puts in front.
/// Returns each stick's (size in GB, speed it's running at in MT/s).
pub fn memory(table: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= table.len() {
        let (kind, len) = (table[i], table[i + 1] as usize);
        if len < 4 || i + len > table.len() {
            break;
        }
        let s = &table[i..i + len];
        let word = |at: usize| s.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32);
        if kind == 17 {
            let size = match word(0x0C) {
                0 | 0xFFFF => 0,
                0x7FFF => s.get(0x1C..0x20).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) / 1024),
                mb => mb / 1024,
            };
            if size > 0 {
                out.push((size, word(0x20)));
            }
        }
        // Text follows each structure and ends with two zero bytes.
        i += len;
        while i + 1 < table.len() && (table[i], table[i + 1]) != (0, 0) {
            i += 1;
        }
        i += 2;
        if kind == 127 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stick(size_mb: u16, speed: u16) -> Vec<u8> {
        let mut s = vec![0u8; 0x28];
        s[0] = 17;
        s[1] = 0x28;
        s[0x0C..0x0E].copy_from_slice(&size_mb.to_le_bytes());
        s[0x20..0x22].copy_from_slice(&speed.to_le_bytes());
        s.extend(b"DIMM_A1\0\0");
        s
    }

    #[test]
    fn reads_each_stick() {
        let table = [vec![1, 4, 0, 0, 0, 0], stick(16384, 6000), stick(0, 0), stick(16384, 4800), vec![127, 4, 0, 0, 0, 0]].concat();
        assert_eq!(memory(&table), [(16, 6000), (16, 4800)]);
    }

    #[test]
    fn copes_with_rubbish() {
        assert!(memory(&[17, 200, 1, 2]).is_empty());
        assert!(memory(&[]).is_empty());
        assert!(memory(&[1, 0, 0, 0, 0, 0]).is_empty());
    }
}
