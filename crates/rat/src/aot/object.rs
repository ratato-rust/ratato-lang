// Mach-O 64 MH_OBJECT, одна секция __TEXT,__text и внешние ARM64_RELOC_BRANCH26.
fn words(out: &mut Vec<u8>, fields: &[u32]) {
    for x in fields {
        out.extend(x.to_le_bytes())
    }
}
fn name(out: &mut Vec<u8>, s: &str) {
    out.extend(s.as_bytes());
    out.resize(out.len() + 16 - s.len(), 0)
}
pub(super) fn encode(text: &[u32], calls: &[(usize, &str)]) -> Result<Vec<u8>, String> {
    const HEADER: u32 = 32 + 152 + 24 + 24;
    let size = (text.len() * 4) as u32;
    let reloc = (HEADER + size + 7) & !7;
    let sym = reloc + 8 * calls.len() as u32;
    let mut names = vec!["main"];
    for &(_, n) in calls {
        if !names.contains(&n) {
            names.push(n)
        }
    }
    let mut strings = vec![0];
    let mut symbols = vec![];
    for (i, n) in names.iter().enumerate() {
        words(
            &mut symbols,
            &[strings.len() as u32, if i == 0 { 0x10f } else { 1 }, 0, 0],
        );
        strings.extend(format!("_{n}\0").bytes());
    }
    let mut out = vec![];
    words(
        &mut out,
        &[0xfeedfacf, 0x0100000c, 0, 1, 3, 200, 0, 0, 0x19, 152],
    );
    name(&mut out, "");
    words(&mut out, &[0, 0, size, 0, HEADER, 0, size, 0, 7, 7, 1, 0]);
    name(&mut out, "__text");
    name(&mut out, "__TEXT");
    words(
        &mut out,
        &[
            0,
            0,
            size,
            0,
            HEADER,
            2,
            reloc,
            calls.len() as u32,
            0x80000400,
            0,
            0,
            0,
        ],
    );
    words(
        &mut out,
        &[
            0x32,
            24,
            1,
            11 << 16,
            11 << 16,
            0,
            2,
            24,
            sym,
            names.len() as u32,
            sym + symbols.len() as u32,
            strings.len() as u32,
        ],
    );
    if out.len() != HEADER as usize || text.is_empty() {
        return Err("неверный заголовок Mach-O".into());
    }
    words(&mut out, text);
    out.resize(reloc as usize, 0);
    for &(at, n) in calls.iter().rev() {
        if text.get(at) != Some(&0x94000000) {
            return Err("неверная релокация BL".into());
        }
        let index = names.iter().position(|&x| x == n).unwrap();
        words(&mut out, &[(at * 4) as u32, 0x2d000000 | index as u32])
    }
    if out.len() != sym as usize {
        return Err("неверная таблица символов".into());
    }
    out.extend(symbols);
    out.extend(strings);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aot_reject_bad_relocation() {
        assert!(encode(&[0], &[(0, "rat_print")]).is_err());
        assert!(encode(&[0x94000000], &[(1, "rat_print")]).is_err());
    }
    #[test]
    fn aot_header() {
        let file = encode(&[0x94000000], &[(0, "rat_print")]).unwrap();
        assert_eq!(&file[..4], &0xfeedfacfu32.to_le_bytes());
        assert_eq!(&file[232..236], &0x94000000u32.to_le_bytes());
        assert!(file.ends_with(b"_rat_print\0"))
    }
}
