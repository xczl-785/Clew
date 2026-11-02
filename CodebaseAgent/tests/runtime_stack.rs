//! Validate the linked executable, rather than only the Cargo configuration text.
#![cfg(windows)]

#[test]
fn executable_reserves_stack_for_windows_startup() {
    let image = std::fs::read(env!("CARGO_BIN_EXE_codebase-agent")).unwrap();
    assert_eq!(&image[..2], b"MZ");
    let pe = u32::from_le_bytes(image[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&image[pe..pe + 4], b"PE\0\0");
    let optional = pe + 24;
    let magic = u16::from_le_bytes(image[optional..optional + 2].try_into().unwrap());
    let reserve = match magic {
        0x20b => u64::from_le_bytes(image[optional + 72..optional + 80].try_into().unwrap()),
        0x10b => u32::from_le_bytes(image[optional + 72..optional + 76].try_into().unwrap()) as u64,
        _ => panic!("unexpected PE optional header: {magic:x}"),
    };
    assert!(
        reserve >= 8 * 1024 * 1024,
        "EXE stack reserve is {reserve} bytes"
    );
}
