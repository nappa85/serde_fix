//! Every version through `fix_message`: decoding never panics, and whatever
//! decodes re-encodes to bytes that decode to the same message.
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_fix::serde::Deserialize;

fuzz_target!(|data: &[u8]| {
    let mut de = serde_fix::Deserializer::new(data).default_appl_ver_id("9");
    if let Ok(msg) = fix_message::Message::deserialize(&mut de) {
        if de.end().is_err() {
            return;
        }
        let bytes = serde_fix::to_bytes(&msg).expect("a decoded message encodes");
        let mut de = serde_fix::Deserializer::new(&bytes).default_appl_ver_id("9");
        let again = fix_message::Message::deserialize(&mut de).expect("an encoded message decodes");
        assert_eq!(again, msg);
    }
});
