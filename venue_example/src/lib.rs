//! FIX 4.4 plus a venue's custom fields and messages, limited to the messages
//! the session uses. See `build.rs` and `venue_overlay.xml`.

include!(concat!(env!("OUT_DIR"), "/venue.rs"));
