FiX meets Serde
===================================

This crate is a Rust library for serialising to and deserialising from
the [FiX] format. It is built
upon [Serde], a high performance generic serialization framework.

It doesn't contain any message: those are generated from the specs, ready-made in the `fix40`...`fix50sp2` crates of this workspace, or built from your own dictionary with `fix_codegen`.
What you find here is the format itself, the FiX data types (timestamps, currencies, raw data, ...) and the errors.

[Serde]: https://github.com/serde-rs/serde
[FiX]: https://www.fixtrading.org/

Installation
============

This crate works with Cargo and can be found on
[crates.io] with a `Cargo.toml` like:

```toml
[dependencies]
serde_fix = "0.1"
fix44 = "0.1"
```

The documentation is available on [docs.rs].

[crates.io]: https://crates.io/crates/serde_fix
[docs.rs]: https://docs.rs/serde_fix/

## Usage

```rust
let msg: fix44::Message = serde_fix::from_bytes_checked(&buf)?;
let bytes = serde_fix::to_bytes(&msg)?;
```

`from_bytes_checked` also checks BeginString, BodyLength and CheckSum, `from_bytes` skips those checks.
`to_bytes` always computes BodyLength and CheckSum for you.

For FiX 5.x messages without ApplVerID(1128), pass the DefaultApplVerID agreed at Logon:
```rust
use serde::Deserialize;

let mut de = serde_fix::Deserializer::new(&buf).default_appl_ver_id("9");
let msg = fix50sp2::Message::deserialize(&mut de)?;
```

Errors have a kind, a tag and a byte offset, and `session_reject_reason()` gives you the SessionRejectReason(373) to put in your Reject.

See the [workspace README](https://github.com/nappa85/serde_fix) for more examples.

## Getting help

Feel free to open a [GitHub issue](https://github.com/nappa85/serde_fix/issues/new).
For Serde questions, the [Rust community](https://www.rust-lang.org/community) is a good resource too.

## FiX docs

You can find details about the protocol on those sites:
 * [FIX Trading Community](https://www.fixtrading.org/standards/)
 * [btobits](https://btobits.com/fixopaedia/fixdict11ep/index.html)
 * [onixs](https://www.onixs.biz/fix-dictionary/FIXT1.1/index.html)

## License

serde_fix is licensed under either of

 * Apache License, Version 2.0, ([LICENSE-APACHE](../LICENSE-APACHE) or
   http://www.apache.org/licenses/LICENSE-2.0)
 * MIT license ([LICENSE-MIT](../LICENSE-MIT) or
   http://opensource.org/licenses/MIT)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in serde_fix by you, as defined in the Apache-2.0 license,
shall be dual licensed as above, without any additional terms or conditions.
