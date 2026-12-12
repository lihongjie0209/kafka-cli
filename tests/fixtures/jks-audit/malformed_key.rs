//! Audit-only reproducer for pinned jks 0.3.3, not a CLI implementation.
use sha1::{Digest, Sha1};

fn main() {
    let mut body = Vec::new();
    for value in [0xfeedfeed_u32, 2, 1, 1] {
        body.extend_from_slice(&value.to_be_bytes());
    }
    body.extend_from_slice(&[0, 1, b'x']);
    body.extend_from_slice(&0_u64.to_be_bytes());
    body.extend_from_slice(&2_u32.to_be_bytes());
    body.extend_from_slice(&[0x30, 0]);
    body.extend_from_slice(&0_u32.to_be_bytes());
    let mut hash = Sha1::new();
    for byte in b"auditpw" {
        hash.update([0, *byte]);
    }
    hash.update(b"Mighty Aphrodite");
    hash.update(&body);
    body.extend_from_slice(&hash.finalize());
    let mut store = jks::KeyStore::new();
    store.load(std::io::Cursor::new(body), b"auditpw").unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.get_private_key_entry("x", b"auditpw")
    }));
    assert!(
        panic.is_err(),
        "audit finding changed; re-review pinned source"
    );
    println!("CONFIRMED jks 0.3.3 malformed protected-key DER panics despite valid store digest");
}
