use super::parse_uf2;

fn block() -> [u8; 512] {
    let mut data = [0; 512];
    let header = [
        0x0a324655u32,
        0x9e5d5157,
        0x2000,
        0x26000,
        256,
        0,
        1,
        0xada52840,
    ];
    for (dst, word) in data.chunks_exact_mut(4).zip(header) {
        dst.copy_from_slice(&word.to_le_bytes());
    }
    let id = b"EAU1:00030101:051:N:v1.2.3:0123456789abcdef";
    data[32..32 + id.len()].copy_from_slice(id);
    data[508..].copy_from_slice(&0x0ab16f30u32.to_le_bytes());
    data
}

#[test]
fn identifies_synthetic_half() {
    let id = parse_uf2(&block()).unwrap();
    assert_eq!((id.model(), id.role()), ("EA3", "left"));
}

#[test]
fn rejects_incomplete_or_inconsistent_blocks() {
    assert!(parse_uf2(&block()[..511]).is_err());
    for offset in [0, 12, 20, 24, 28, 508] {
        let mut data = block();
        data[offset] ^= 1;
        assert!(parse_uf2(&data).is_err(), "offset {offset}");
    }
}

#[test]
fn rejects_ambiguous_identity() {
    let mut data = block();
    data.copy_within(32..80, 100);
    assert!(parse_uf2(&data).is_err());
}
