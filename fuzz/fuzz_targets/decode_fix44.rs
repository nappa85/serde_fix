//! Decoding arbitrary bytes never panics, and whatever decodes re-encodes to
//! bytes that decode to the same message.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = serde_fix::from_bytes_checked::<fix44::Message>(data);
    if let Ok(msg) = serde_fix::from_bytes::<fix44::Message>(data) {
        let bytes = serde_fix::to_bytes(&msg).expect("a decoded message encodes");
        let again: fix44::Message = serde_fix::from_bytes_checked(&bytes).expect("an encoded message decodes");
        assert_eq!(again, msg);
    }
});
