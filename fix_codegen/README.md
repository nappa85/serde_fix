# FiX Code generator

This is the code generator behind every message crate of this workspace, and you can use it in your own `build.rs` to generate types from your dictionary.

It reads QuickFIX XML specs, the same format QuickFIX uses for its data dictionaries, and writes the Rust code: one enum per field with values, one struct per component, group entry and message, and the `Message` enum dispatching on MsgType.<br/>
The standard specs (FiX 4.0 to 5.0SP2 and FiXT 1.1) are embedded, they are the verbatim QuickFIX ones, so `Standard::Fix44` generates exactly the same code as passing the original `FIX44.xml` file.

## Basic Usage
```toml
[dependencies]
serde_fix = "0.1"

[build-dependencies]
fix_codegen = "0.1"
```

In `build.rs`:
```rust
use fix_codegen::{Builder, Standard};

fn main() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("fix.rs");
    Builder::new()
        .spec(Standard::Fix44)
        .generate(&out)
        .unwrap_or_else(|e| panic!("{e}"));
}
```

And in your `lib.rs`:
```rust
include!(concat!(env!("OUT_DIR"), "/fix.rs"));
```

## Advanced Usage

Your counterparty surely has its own tags.
Write them in an overlay, in the same QuickFIX XML format, and add it after the standard spec: new fields are added, fields with the same name are replaced, and messages, components and groups are extended.
```rust
Builder::new()
    .spec(Standard::Fix44)
    .spec("venue_overlay.xml")
    .messages(["A", "0", "1", "2", "3", "4", "5", "D", "F", "G", "8", "9", "U1"])
    .generate(&out)
```
With `.messages(...)` only the messages you list are generated (by MsgType or name), that's the easiest way to cut build times.

There are a couple of other options:
* `.allow_unknown_fields()`: skips tags the spec doesn't declare, by default they are an error
* `.open_enums()` or `.open_enum("FieldName")`: values the spec doesn't list end up in an `Unknown(Box<str>)` variant instead of being an error

For FiX 5.x you need the FiXT transport and one or more application versions, each with its ApplVerID:
```rust
Builder::new()
    .transport(Standard::Fixt11)
    .extern_transport("::fixt11::session") // optional, reuses the session types of the fixt11 crate
    .standard_application("app", Standard::Fix50Sp2)
    .generate(&out)
```
If your application version has an overlay too, use `.application` and pass the ApplVerID yourself:
```rust
    .application("app", "9", [Spec::from(Standard::Fix50Sp2), Spec::from("venue_overlay.xml")])
```

Have a look at [venue_example](../venue_example) for a complete crate.

## License

The specs in [specs](./specs) come from [QuickFIX](https://github.com/quickfix/quickfix), see [QUICKFIX_LICENSE](./specs/QUICKFIX_LICENSE).
