use std::path::PathBuf;

use fix_codegen::{Builder, Standard};

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("venue.rs");
    Builder::new()
        .spec(Standard::Fix44)
        .spec("venue_overlay.xml")
        // Only what this venue session uses.
        .messages(["Logon", "Heartbeat", "TestRequest", "Logout", "Reject", "D", "8", "F", "9", "U1"])
        // This venue sends tags it does not document: skip them instead of failing.
        .allow_unknown_fields()
        // And may add statuses before documenting them.
        .open_enum("VenueAckStatus")
        .generate(&out)
        .unwrap_or_else(|e| panic!("fix_codegen: {e}"));
}
