# FiX meets Serde

This workspace is a set of Rust libraries for serialising to and deserialising from
the [FiX] format. It is built
upon [Serde], a high performance generic serialization framework.

Every field, group and message is a Rust type, generated from the protocol specs, so the compiler checks your messages for you.
There is no dictionary at run time: the types are the dictionary.

[Serde]: https://github.com/serde-rs/serde
[FiX]: https://www.fixtrading.org/

## Composition

This workspace is composed of:
* [serde_fix](./serde_fix): Serialization/Deserialization methods, FiX data types and errors
* [fix_codegen](./fix_codegen): code generator, to be used in your `build.rs`, from QuickFIX XML specs (standard ones are embedded)
* [fix40](./fix40): FiX 4.0 entities
* [fix41](./fix41): FiX 4.1 entities
* [fix42](./fix42): FiX 4.2 entities
* [fix43](./fix43): FiX 4.3 entities
* [fix44](./fix44): FiX 4.4 entities
* [fixt11](./fixt11): FiX Transport 1.1, session messages and standard header
* [fix50](./fix50): FiX 5.0 entities, on top of FiXT 1.1
* [fix50sp1](./fix50sp1): FiX 5.0SP1 entities, on top of FiXT 1.1
* [fix50sp2](./fix50sp2): FiX 5.0SP2 entities, on top of FiXT 1.1
* [fix_message](./fix_message): Modular multiversion message enum
* [venue_example](./venue_example): Example of a custom dictionary, FiX 4.4 plus [a venue overlay](./venue_example/venue_overlay.xml)
* [benches](./benches) and [fuzz](./fuzz): benchmarks and fuzz targets

## Example usage

If you only speak one FiX version, simply add that crate and `serde_fix`:
```toml
[dependencies]
fix44 = "0.1"
serde_fix = "0.1"
```

To deserialize a FiX message you can simply do:
```rust
use fix44::Message;

let msg: Message = serde_fix::from_bytes_checked(&buf)?; // checks BodyLength and CheckSum too
if let Message::NewOrderSingle(order) = &msg {
    println!("{} {} {:?}", msg.header().sender_comp_id, order.cl_ord_id, order.side);
    for party in &order.no_party_ids {
        println!("{} {:?}", party.party_id, party.party_role);
    }
}
```
and back:
```rust
let bytes = serde_fix::to_bytes(&msg)?; // BodyLength and CheckSum are computed for you
```

Decoded messages borrow from the input buffer, text fields are `Cow<'a, str>`, so decoding doesn't copy them.
If you need to keep a message after the buffer is gone, call `into_owned()`.

Building a message by hand: every struct with required fields has a `...Required` companion, so you can't forget one, and the optional ones are plain public fields:
```rust
use fix44::components::{StandardHeader, StandardHeaderRequired};
use fix44::messages::{NewOrderSingle, NewOrderSingleRequired};
use fix44::fields::{OrdType, Side};

let header = StandardHeader::new(StandardHeaderRequired {
    sender_comp_id: "CLIENT".into(),
    target_comp_id: "VENUE".into(),
    msg_seq_num: 2,
    sending_time: serde_fix::UtcTimestamp::now(),
});
let mut order = NewOrderSingle::new(NewOrderSingleRequired {
    header,
    cl_ord_id: "ORD1".into(),
    side: Side::Buy,
    transact_time: serde_fix::UtcTimestamp::now(),
    ord_type: OrdType::Limit,
});
order.instrument.symbol = Some("AAPL".into());
order.price = Some("187.25".parse()?);
let bytes = serde_fix::to_bytes(&fix44::Message::from(order))?;
```

### Every version at once

If you need more versions, use `fix_message`, and keep only the versions you need with features to speed up build times:
```toml
[dependencies]
fix_message = { version = "0.1", default-features = false, features = ["fix44", "fix50sp2"] }
serde_fix = "0.1"
```

`fix_message::Message` is an enum, every variant represents a different FiX version, picked from BeginString.
Inside every variant there is another enum, e.g. `fix44::Message`, that represents every message type for that version.
For example, a FiX 4.4 NewOrderSingle decodes as `fix_message::Message::Fix44(fix44::Message::NewOrderSingle(Box<fix44::messages::NewOrderSingle>))`.

FiX 5.x is a bit different, it travels on FiXT 1.1, so `Message::Fixt11` holds either a session message or an application message, chosen by ApplVerID(1128).
When ApplVerID is missing, the version is the DefaultApplVerID agreed at Logon, and you have to tell the deserializer:
```rust
use serde::Deserialize;

let mut de = serde_fix::Deserializer::new(&buf).default_appl_ver_id("9");
let msg = fix50sp2::Message::deserialize(&mut de)?;
```

### Errors

Errors aren't just strings: every error has a kind, the tag and the byte offset, and maps to the SessionRejectReason(373) you would send back:
```rust
if let Err(e) = serde_fix::from_bytes_checked::<fix44::Message>(&buf) {
    // e.g. "tag 54: \"Z\" is not one of the field's values (at byte 87)"
    let reason = e.session_reject_reason(); // Some(5), value is incorrect
    let tag = e.tag();                      // Some(54)
}
```

## Custom dictionaries

Real counterparties never speak the standard, they all have their own tags.
That's what `fix_codegen` is for: you generate your own types in `build.rs`, from a standard spec plus your venue's QuickFIX XML overlay, keeping only the messages you actually use.
See [fix_codegen](./fix_codegen) for the details, and [venue_example](./venue_example) for a working crate.

If you were wondering: the standard specs embedded in `fix_codegen` are the verbatim QuickFIX ones, so `Standard::Fix44` and the original `FIX44.xml` file generate exactly the same code.

## Data types

Every FiX data type maps to a Rust type:
* fields with enumerated values become enums, one per field, in the `fields` module
* strings are `Cow<'a, str>`, integers `i64`/`u64`, prices and quantities are `Decimal` from [rust_decimal]
* times and dates (`UtcTimestamp`, `TzTimestamp`, `LocalMktDate`, `MonthYear`, and so on) are built on [jiff], re-exported as `serde_fix::jiff`
* currency, country, exchange and language codes are checked for shape
* length-prefixed data is `RawData`, and it can contain SOH

Times remember how they were written (fractional digits, seconds or not), so re-encoding gives you back the same bytes.
They also accept leap seconds, even though jiff doesn't know about them: `23:59:60` reads as second 59 with `is_leap_second()` true, and gets written as 60 again.

[rust_decimal]: https://github.com/paupino/rust_decimal
[jiff]: https://github.com/BurntSushi/jiff

## How it works

The old version of this crate needed a hardcoded table of every repeating group, and a whole lot of proc-macros.
Now serde passes each struct's tag list to the deserializer, and a repeating group is just a sequence of entry structs, so the deserializer always knows which tags belong to the entry it's reading.
An entry ends at a tag it has already seen, or at one that an enclosing struct declares.

The serde impls are plain serde, so the types also work with other formats, e.g. JSON with tag numbers as keys.

## Build times

The old version was really CPU and RAM intensive, on some machines it took more than an hour, or got killed by the kernel OOM Killer.
On my machine (12 cores, clean debug build) it now takes 10s for FiX 4.4 (it was about 60s), 34s for FiX 5.0SP2 (168s), and 37s for every version together (2m50s).
If you only need some messages, generate just those with `fix_codegen` and it gets a lot faster.

Decoding a message takes between 1 and 6 µs, encoding between 1 and 4 µs, run `cargo bench -p serde_fix_benches` to see the numbers on your machine.

## Testing

Every version crate has its own tests: byte-exact round trips, nested groups, raw data, every error kind, FiXT dispatch.
The [fuzz](./fuzz) targets check that any input either decodes and re-encodes to the same message, or fails without panicking:
```bash
cd fuzz
cargo +nightly fuzz run decode_fix44 corpus/fix44 seeds/fix44
```

CI runs rustfmt, clippy (pedantic too, generated code included), the tests, the MSRV check (1.85), the docs, `cargo audit`, `cargo deny` and a minute of fuzzing.

## Known limitations

* An undeclared length-prefixed field can't be skipped safely, its data may contain SOH: declare it in an overlay.
* Times go down to nanoseconds, FiX 5.0SP2 picoseconds are rejected.
* Since messages borrow from the input, they can't be deserialized with `serde_json::from_value` or `from_reader`, use `serde_json::from_str` instead.
* EXCHANGE fields only accept 1 to 4 letters or digits (ISO MIC). If your broker puts longer names in ExDestination(100), redefine it as STRING in an overlay.

## License

Licensed under either of

 * Apache License, Version 2.0, ([LICENSE-APACHE](LICENSE-APACHE) or
   http://www.apache.org/licenses/LICENSE-2.0)
 * MIT license ([LICENSE-MIT](LICENSE-MIT) or
   http://opensource.org/licenses/MIT)

at your option.

The FiX specs in [fix_codegen/specs](./fix_codegen/specs) come from [QuickFIX](https://github.com/quickfix/quickfix): this product includes software developed by quickfixengine.org (http://www.quickfixengine.org/).
See [QUICKFIX_LICENSE](./fix_codegen/specs/QUICKFIX_LICENSE).
