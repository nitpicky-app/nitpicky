//! Nitpicky-app.exe must start on a computer without DirectML.dll (Windows 10 before 1903, the installer's fallback bundle), so DirectML.dll and
//! d3d12.dll are delay-loaded (build.rs: /DELAYLOAD), never normal imports. Reads the built exe's import tables.

fn u16_at(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes([b[at], b[at + 1]]) as usize
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

/// The DLL names of data directory `dir` of a 64-bit PE file: its descriptors are `stride` bytes and hold the name's RVA at `name_at`.
fn dll_names(b: &[u8], dir: usize, stride: usize, name_at: usize) -> Vec<String> {
    let pe = u32_at(b, 0x3c);
    let (sections, optional) = (u16_at(b, pe + 6), pe + 24);
    assert_eq!(u16_at(b, optional), 0x20b, "a 64-bit PE file");
    let table = optional + u16_at(b, pe + 20);
    let rva_to_file = |rva: usize| {
        (0..sections).find_map(|i| {
            let s = table + i * 40;
            let (size, va, raw) = (u32_at(b, s + 8).max(u32_at(b, s + 16)), u32_at(b, s + 12), u32_at(b, s + 20));
            (rva >= va && rva < va + size).then(|| rva - va + raw)
        })
    };
    let rva = u32_at(b, optional + 112 + dir * 8);
    let Some(mut at) = (rva != 0).then(|| rva_to_file(rva)).flatten() else { return vec![] };
    let mut names = vec![];
    while let Some(name) = Some(u32_at(b, at + name_at)).filter(|n| *n != 0).and_then(rva_to_file) {
        let end = b[name..].iter().position(|c| *c == 0).unwrap_or(0);
        names.push(String::from_utf8_lossy(&b[name..name + end]).to_lowercase());
        at += stride;
    }
    names
}

#[test]
fn directml_and_d3d12_are_delay_loaded_not_normal_imports() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_nitpicky-app")).expect("the built app");
    let (normal, delayed) = (dll_names(&exe, 1, 20, 12), dll_names(&exe, 13, 32, 4));
    assert!(normal.iter().any(|n| n == "kernel32.dll"), "the import table was read: {normal:?}");
    for dll in ["directml.dll", "d3d12.dll"] {
        assert!(!normal.contains(&dll.to_string()), "{dll} is a normal import, so the app can't start without it: {normal:?}");
        assert!(delayed.contains(&dll.to_string()), "{dll} is delay-loaded: {delayed:?}");
    }
}
