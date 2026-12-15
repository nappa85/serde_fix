//! Generates typed FIX messages for `serde_fix` from `QuickFIX` XML specs.
//!
//! Meant to run from `build.rs`. A FIX 4.x dictionary, here the standard
//! FIX 4.4 spec (the `QuickFIX` specs of every version are built in) extended by
//! a venue's own spec file:
//!
//! ```no_run
//! use fix_codegen::{Builder, Standard};
//!
//! let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("fix44.rs");
//! Builder::new()
//!     .spec(Standard::Fix44)
//!     .spec("my_venue.xml")                // overlay: extra fields, groups, messages
//!     .messages(["A", "0", "5", "D", "8"]) // optional: only what you use
//!     .generate(&out)
//!     .unwrap();
//! ```
//!
//! FIX 5.x runs on the FIXT 1.1 transport: give the transport spec and one or
//! more application specs, each with its `ApplVerID`.
//!
//! ```no_run
//! # use fix_codegen::{Builder, Spec, Standard};
//! # let out = std::path::PathBuf::from("fixt.rs");
//! Builder::new()
//!     .transport(Standard::Fixt11)
//!     .standard_application("fix50", Standard::Fix50) // ApplVerID 7
//!     .application("venue", "9", [Spec::from(Standard::Fix50Sp2), Spec::from("venue.xml")])
//!     .generate(&out)
//!     .unwrap();
//! ```
//!
//! Then `include!(concat!(env!("OUT_DIR"), "/fix44.rs"));` in the crate.
//!
//! The spec is used at build time only. The output is plain Rust:
//! * `fields`: one enum per field with enumerated values;
//! * `components`: one struct per component, `StandardHeader` and
//!   `StandardTrailer` included; a component that only wraps a repeating group
//!   is not generated, its group is a field of the record using it;
//! * `groups`: one struct per repeating group entry, by defining component or message;
//! * `messages`: one struct per message;
//! * `Message`: every message, dispatched on `MsgType` (35).
//!
//! Records whose fields have required values get a `…Required` struct with
//! those fields and a `new` taking it; the others implement `Default`. Text
//! fields are `Cow<'a, str>` borrowing from the input; `into_owned()` detaches
//! a value from it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use heck::{ToSnakeCase, ToUpperCamelCase};

/// Code generation error.
#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn err<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(Error(msg.into()))
}

/// The `QuickFIX` XML specs of the standard FIX versions, built into this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Standard {
    /// FIX 4.0
    Fix40,
    /// FIX 4.1
    Fix41,
    /// FIX 4.2
    Fix42,
    /// FIX 4.3
    Fix43,
    /// FIX 4.4
    Fix44,
    /// FIXT 1.1, the transport of FIX 5.x
    Fixt11,
    /// FIX 5.0 application messages
    Fix50,
    /// FIX 5.0 SP1 application messages
    Fix50Sp1,
    /// FIX 5.0 SP2 application messages
    Fix50Sp2,
}

impl Standard {
    /// The spec's XML.
    #[must_use]
    pub fn xml(self) -> &'static str {
        match self {
            Standard::Fix40 => include_str!("../specs/FIX40.xml"),
            Standard::Fix41 => include_str!("../specs/FIX41.xml"),
            Standard::Fix42 => include_str!("../specs/FIX42.xml"),
            Standard::Fix43 => include_str!("../specs/FIX43.xml"),
            Standard::Fix44 => include_str!("../specs/FIX44.xml"),
            Standard::Fixt11 => include_str!("../specs/FIXT11.xml"),
            Standard::Fix50 => include_str!("../specs/FIX50.xml"),
            Standard::Fix50Sp1 => include_str!("../specs/FIX50SP1.xml"),
            Standard::Fix50Sp2 => include_str!("../specs/FIX50SP2.xml"),
        }
    }

    /// `ApplVerID` (1128) of a FIX 5.x application version.
    #[must_use]
    pub fn appl_ver_id(self) -> Option<&'static str> {
        match self {
            Standard::Fix40 => Some("2"),
            Standard::Fix41 => Some("3"),
            Standard::Fix42 => Some("4"),
            Standard::Fix43 => Some("5"),
            Standard::Fix44 => Some("6"),
            Standard::Fix50 => Some("7"),
            Standard::Fix50Sp1 => Some("8"),
            Standard::Fix50Sp2 => Some("9"),
            Standard::Fixt11 => None,
        }
    }
}

/// A spec to read: a file, or one of the built-in [`Standard`] specs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    /// A `QuickFIX` XML file.
    File(PathBuf),
    /// A built-in spec.
    Standard(Standard),
}

impl From<Standard> for Spec {
    fn from(s: Standard) -> Self {
        Spec::Standard(s)
    }
}

impl From<&str> for Spec {
    fn from(p: &str) -> Self {
        Spec::File(p.into())
    }
}

impl From<String> for Spec {
    fn from(p: String) -> Self {
        Spec::File(p.into())
    }
}

impl From<&Path> for Spec {
    fn from(p: &Path) -> Self {
        Spec::File(p.to_owned())
    }
}

impl From<PathBuf> for Spec {
    fn from(p: PathBuf) -> Self {
        Spec::File(p)
    }
}

impl Spec {
    fn path(&self) -> Option<&Path> {
        match self {
            Spec::File(p) => Some(p),
            Spec::Standard(_) => None,
        }
    }
}

/// Configures and runs code generation.
#[derive(Debug, Default)]
pub struct Builder {
    specs: Vec<Spec>,
    transport: Vec<Spec>,
    extern_transport: Option<String>,
    applications: Vec<Application>,
    messages: Option<BTreeSet<String>>,
    allow_unknown: bool,
    open_enums: bool,
    open_enum_fields: BTreeSet<String>,
    no_rerun: bool,
}

#[derive(Debug)]
struct Application {
    module: String,
    appl_ver_id: String,
    specs: Vec<Spec>,
}

impl Builder {
    /// A builder with no spec.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a `QuickFIX` XML spec for a FIX 4.x dictionary: a file, or a
    /// [`Standard`] one. The first is the base; each later one is an overlay:
    /// its fields are added or replace fields with the same name, and its
    /// messages and components are added, or appended to existing ones with the
    /// same `MsgType` or name.
    #[must_use]
    pub fn spec(mut self, spec: impl Into<Spec>) -> Self {
        self.specs.push(spec.into());
        self
    }

    /// Adds a FIXT transport spec ([`Standard::Fixt11`] or a file), or an
    /// overlay to it. Selects FIXT mode: session messages go in a `session`
    /// module, application messages in the modules given with
    /// [`Builder::application`].
    #[must_use]
    pub fn transport(mut self, spec: impl Into<Spec>) -> Self {
        self.transport.push(spec.into());
        self
    }

    /// In FIXT mode, takes the `session` module from another crate instead of
    /// generating it, e.g. `"::fixt11::session"`. The transport spec is still
    /// needed, to know the header's fields.
    #[must_use]
    pub fn extern_transport(mut self, path: impl Into<String>) -> Self {
        self.extern_transport = Some(path.into());
        self
    }

    /// In FIXT mode, adds an application version: its module name, its
    /// `ApplVerID` (1128) value, and its specs (base, then overlays).
    #[must_use]
    pub fn application<I, S>(mut self, module: impl Into<String>, appl_ver_id: impl Into<String>, specs: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<Spec>,
    {
        self.applications.push(Application {
            module: module.into(),
            appl_ver_id: appl_ver_id.into(),
            specs: specs.into_iter().map(Into::into).collect(),
        });
        self
    }

    /// In FIXT mode, adds a standard application version with its `ApplVerID`.
    #[must_use]
    pub fn standard_application(self, module: impl Into<String>, standard: Standard) -> Self {
        let appl_ver_id = standard.appl_ver_id().unwrap_or_default();
        self.application(module, appl_ver_id, [standard])
    }

    /// Generates only these messages, by `MsgType` or name. Default: all of them.
    /// In FIXT mode it applies to application messages; session messages are
    /// always generated.
    #[must_use]
    pub fn messages<I, S>(mut self, messages: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.messages = Some(messages.into_iter().map(Into::into).collect());
        self
    }

    /// Skips tags the spec does not declare, instead of rejecting them. Use it
    /// for counterparties that send user-defined fields you do not want to add
    /// to an overlay.
    ///
    /// Rejecting is the default because an undeclared tag also shows up when a
    /// group has more entries than its count says; lenient types skip those
    /// entries silently.
    #[must_use]
    pub fn allow_unknown_fields(mut self) -> Self {
        self.allow_unknown = true;
        self
    }

    /// Gives every field enum an `Unknown(Box<str>)` variant for values the
    /// spec does not list, instead of rejecting them.
    #[must_use]
    pub fn open_enums(mut self) -> Self {
        self.open_enums = true;
        self
    }

    /// Gives the enum of this field (by name) an `Unknown(Box<str>)` variant.
    #[must_use]
    pub fn open_enum(mut self, field: impl Into<String>) -> Self {
        self.open_enum_fields.insert(field.into());
        self
    }

    /// Does not print `cargo:rerun-if-changed` lines.
    #[must_use]
    pub fn no_rerun_if_changed(mut self) -> Self {
        self.no_rerun = true;
        self
    }

    /// Writes the generated code to `out`, if it changed.
    ///
    /// # Errors
    ///
    /// When a spec cannot be read or is invalid (see [`Builder::generate_string`]),
    /// or when `out` cannot be written.
    pub fn generate(&self, out: impl AsRef<Path>) -> Result<(), Error> {
        let code = self.generate_string()?;
        let out = out.as_ref();
        if std::fs::read_to_string(out).is_ok_and(|old| old == code) {
            return Ok(());
        }
        std::fs::write(out, code).map_err(|e| Error(format!("{}: {e}", out.display())))
    }

    /// Returns the generated code.
    ///
    /// # Errors
    ///
    /// When a spec file cannot be read, is not valid XML, or is inconsistent:
    /// a reference to an undefined field or component, a group without fields,
    /// a FIXT setup without applications, and the like.
    pub fn generate_string(&self) -> Result<String, Error> {
        if !self.no_rerun {
            let all = self.specs.iter().chain(&self.transport).chain(self.applications.iter().flat_map(|a| &a.specs));
            for path in all.filter_map(Spec::path) {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
        let options = Options {
            reject_unknown: !self.allow_unknown,
            open_enums: self.open_enums,
            open_enum_fields: self.open_enum_fields.clone(),
            filter: self.messages.clone(),
        };
        let mut out = String::new();
        writeln!(out, "// @generated by fix_codegen from QuickFIX XML. Do not edit.").unwrap();

        if self.transport.is_empty() {
            if !self.applications.is_empty() || self.extern_transport.is_some() {
                return err("application() and extern_transport() need a transport() spec");
            }
            let dict = Dict::load_all(&self.specs)?;
            writeln!(
                out,
                "\n/// `BeginString` (8) of this dictionary.\npub const BEGIN_STRING: &str = {:?};",
                dict.begin_string
            )
            .unwrap();
            let unit = Unit {
                dict: &dict,
                fallback: None,
                header: HeaderSource::Own,
                base_depth: 0,
                messages_filter: options.filter.as_ref(),
            };
            out += &Generator::new(unit, &options)?.run()?;
            return Ok(out);
        }

        if !self.specs.is_empty() {
            return err("spec() is for FIX 4.x dictionaries; in FIXT mode use transport() and application()");
        }
        let transport = Dict::load_all(&self.transport)?;
        writeln!(
            out,
            "\n/// `BeginString` (8) of the FIXT transport.\npub const BEGIN_STRING: &str = {:?};",
            transport.begin_string
        )
        .unwrap();

        // Session messages and the header, generated here or taken from another crate.
        let session_path = if let Some(path) = &self.extern_transport {
            writeln!(out, "\npub use {path} as session;").unwrap();
            format!("{}::", path.trim_end_matches("::"))
        } else {
            writeln!(out, "\n/// Session messages and the standard header and trailer, from the transport spec.")
                .unwrap();
            writeln!(out, "pub mod session {{\n    pub use super::BEGIN_STRING;").unwrap();
            let unit = Unit {
                dict: &transport,
                fallback: None,
                header: HeaderSource::Own,
                base_depth: 1,
                messages_filter: None,
            };
            out += &Generator::new(unit, &options)?.run()?;
            writeln!(out, "}}").unwrap();
            "session::".to_owned()
        };

        let mut apps = Vec::new();
        for app in &self.applications {
            let dict = Dict::load_all(&app.specs)?;
            let module = snake_ident(&app.module);
            writeln!(
                out,
                "\n/// Application messages of `ApplVerID` (1128) {:?}.\npub mod {module} {{",
                app.appl_ver_id
            )
            .unwrap();
            writeln!(out, "    pub use super::BEGIN_STRING;\n    /// `ApplVerID` (1128) of these messages.\n    pub const APPL_VER_ID: &str = {:?};", app.appl_ver_id).unwrap();
            let unit = Unit {
                dict: &dict,
                fallback: Some(&transport),
                header: HeaderSource::Extern {
                    transport: &transport,
                    components: format!("{session_path}components::"),
                },
                base_depth: 1,
                messages_filter: options.filter.as_ref(),
            };
            out += &Generator::new(unit, &options)?.run()?;
            writeln!(out, "}}").unwrap();
            apps.push((module, app.appl_ver_id.clone()));
        }
        if let [(module, _)] = apps.as_slice() {
            writeln!(out, "\npub use {module}::{{components, fields, groups, messages}};").unwrap();
        }
        emit_fixt_dispatch(&mut out, &apps);
        Ok(out)
    }
}

struct Options {
    reject_unknown: bool,
    open_enums: bool,
    open_enum_fields: BTreeSet<String>,
    filter: Option<BTreeSet<String>>,
}

// ---------------------------------------------------------------------------
// Spec model

#[derive(Debug, Clone)]
struct Field {
    number: u32,
    name: String,
    ty: String,
    values: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
enum Elem {
    Field { name: String, required: bool },
    Component { name: String, required: bool },
    Group { name: String, required: bool, children: Vec<Elem> },
}

#[derive(Debug, Clone)]
struct Message {
    name: String,
    msg_type: String,
    elems: Vec<Elem>,
}

#[derive(Debug, Default)]
struct Dict {
    begin_string: String,
    fields: BTreeMap<String, Field>,
    header: Vec<Elem>,
    trailer: Vec<Elem>,
    components: BTreeMap<String, Vec<Elem>>,
    messages: Vec<Message>,
}

impl Dict {
    fn load_all(specs: &[Spec]) -> Result<Self, Error> {
        let Some((base, overlays)) = specs.split_first() else {
            return err("no spec given");
        };
        let mut dict = Dict::load(base)?;
        for spec in overlays {
            dict.merge(Dict::load(spec)?);
        }
        dict.normalize_legacy_types();
        Ok(dict)
    }

    fn load(spec: &Spec) -> Result<Self, Error> {
        match spec {
            Spec::File(path) => {
                let text = std::fs::read_to_string(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
                Self::parse(&text).map_err(|e| Error(format!("{}: {e}", path.display())))
            }
            Spec::Standard(standard) => Self::parse(standard.xml()).map_err(|e| Error(format!("{standard:?}: {e}"))),
        }
    }

    fn parse(text: &str) -> Result<Self, Error> {
        let doc = roxmltree::Document::parse(text).map_err(|e| Error(e.to_string()))?;
        let root = doc.root_element();
        if root.tag_name().name() != "fix" {
            return err("root element must be <fix>");
        }
        let mut dict = Dict::default();
        let major = root.attribute("major").unwrap_or("");
        let minor = root.attribute("minor").unwrap_or("");
        let kind = root.attribute("type").unwrap_or("FIX");
        dict.begin_string = format!("{kind}.{major}.{minor}");
        if let Some(sp) = root.attribute("servicepack").filter(|sp| *sp != "0") {
            write!(dict.begin_string, "SP{sp}").unwrap();
        }

        for section in root.children().filter(roxmltree::Node::is_element) {
            match section.tag_name().name() {
                "header" => dict.header = parse_elems(section)?,
                "trailer" => dict.trailer = parse_elems(section)?,
                "messages" => {
                    for m in section.children().filter(|n| n.has_tag_name("message")) {
                        dict.messages.push(Message {
                            name: attr(m, "name")?.to_owned(),
                            msg_type: attr(m, "msgtype")?.to_owned(),
                            elems: parse_elems(m)?,
                        });
                    }
                }
                "components" => {
                    for c in section.children().filter(|n| n.has_tag_name("component")) {
                        dict.components.insert(attr(c, "name")?.to_owned(), parse_elems(c)?);
                    }
                }
                "fields" => {
                    for f in section.children().filter(|n| n.has_tag_name("field")) {
                        let number = attr(f, "number")?;
                        let field = Field {
                            number: number.parse().map_err(|_| Error(format!("bad field number {number}")))?,
                            name: attr(f, "name")?.to_owned(),
                            ty: attr(f, "type")?.to_ascii_uppercase(),
                            values: f
                                .children()
                                .filter(|n| n.has_tag_name("value"))
                                .map(|v| {
                                    Ok((
                                        attr(v, "enum")?.to_owned(),
                                        v.attribute("description").unwrap_or("").to_owned(),
                                    ))
                                })
                                .collect::<Result<_, Error>>()?,
                        };
                        dict.fields.insert(field.name.clone(), field);
                    }
                }
                _ => {}
            }
        }
        Ok(dict)
    }

    /// FIX 4.0 and 4.1 name types differently.
    fn normalize_legacy_types(&mut self) {
        if !matches!(self.begin_string.as_str(), "FIX.4.0" | "FIX.4.1") {
            return;
        }
        for field in self.fields.values_mut() {
            // `char` was the free-text type; single characters came with 4.2.
            if field.ty == "CHAR" && field.values.is_empty() {
                "STRING".clone_into(&mut field.ty);
            }
            // ExecInst "can contain multiple instructions, space delimited",
            // declared CHAR; 4.2 made it MULTIPLEVALUESTRING.
            if field.number == 18 {
                "MULTIPLEVALUESTRING".clone_into(&mut field.ty);
            }
        }
    }

    fn merge(&mut self, overlay: Dict) {
        self.fields.extend(overlay.fields);
        self.header.extend(overlay.header);
        self.trailer.extend(overlay.trailer);
        for (name, elems) in overlay.components {
            self.components.entry(name).or_default().extend(elems);
        }
        for message in overlay.messages {
            match self.messages.iter_mut().find(|m| m.msg_type == message.msg_type) {
                Some(existing) => existing.elems.extend(message.elems),
                None => self.messages.push(message),
            }
        }
    }
}

fn attr<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Result<&'a str, Error> {
    node.attribute(name).ok_or_else(|| Error(format!("<{}> without {name}=", node.tag_name().name())))
}

fn parse_elems(node: roxmltree::Node<'_, '_>) -> Result<Vec<Elem>, Error> {
    let mut elems = Vec::new();
    for child in node.children().filter(roxmltree::Node::is_element) {
        let name = || attr(child, "name").map(str::to_owned);
        let required = child.attribute("required") == Some("Y");
        match child.tag_name().name() {
            "field" => elems.push(Elem::Field { name: name()?, required }),
            "component" => elems.push(Elem::Component { name: name()?, required }),
            "group" => elems.push(Elem::Group { name: name()?, required, children: parse_elems(child)? }),
            _ => {}
        }
    }
    Ok(elems)
}

// ---------------------------------------------------------------------------
// Resolution

/// Tags that belong to the framing, handled by the format.
const FRAMING_TAGS: [u32; 4] = [8, 9, 35, 10];
const HEADER: &str = "StandardHeader";
const TRAILER: &str = "StandardTrailer";

#[derive(Debug, Clone)]
enum Item<'a> {
    Scalar {
        field: &'a Field,
        required: bool,
    },
    /// A LENGTH field immediately followed by its DATA field.
    RawData {
        length: &'a Field,
        data: &'a Field,
        required: bool,
    },
    Group {
        count: &'a Field,
        required: bool,
        group: GroupId,
    },
    Component {
        name: String,
        required: bool,
    },
}

/// A group entry record: generated as `groups::<module>::<name>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct GroupId {
    module: String,
    name: String,
}

/// A component's resolved fields.
struct ComponentDef<'a> {
    items: Vec<Item<'a>>,
    /// Path of the `components` module defining it elsewhere, for an extern header.
    extern_path: Option<String>,
}

enum HeaderSource<'a> {
    /// Header and trailer components generated from this dictionary.
    Own,
    /// Header and trailer from the transport, generated in another module.
    Extern { transport: &'a Dict, components: String },
}

/// What one generator run covers: one dictionary, placed at `base_depth`.
struct Unit<'a> {
    dict: &'a Dict,
    /// Where to look up fields the dictionary does not define.
    fallback: Option<&'a Dict>,
    header: HeaderSource<'a>,
    /// Module depth of the dictionary's root: 0 at the crate root, 1 inside `session` or an application module.
    base_depth: usize,
    messages_filter: Option<&'a BTreeSet<String>>,
}

struct Generator<'a, 'o> {
    unit: Unit<'a>,
    options: &'o Options,
    messages: Vec<&'a Message>,
    components: BTreeMap<String, ComponentDef<'a>>,
    groups: BTreeMap<GroupId, Vec<Item<'a>>>,
    resolving: HashSet<String>,
    lifetimes: HashMap<String, bool>,
}

/// Key of a record in the lifetime/required caches.
fn component_key(name: &str) -> String {
    format!("c:{name}")
}

fn group_key(id: &GroupId) -> String {
    format!("g:{}::{}", id.module, id.name)
}

impl<'a, 'o> Generator<'a, 'o> {
    fn new(unit: Unit<'a>, options: &'o Options) -> Result<Self, Error> {
        let messages: Vec<&Message> = unit
            .dict
            .messages
            .iter()
            .filter(|m| unit.messages_filter.is_none_or(|f| f.contains(&m.msg_type) || f.contains(&m.name)))
            .collect();
        if let Some(filter) = unit.messages_filter {
            for wanted in filter {
                if !unit.dict.messages.iter().any(|m| &m.msg_type == wanted || &m.name == wanted) {
                    return err(format!("message {wanted:?} is not in the spec"));
                }
            }
        }
        Ok(Generator {
            unit,
            options,
            messages,
            components: BTreeMap::new(),
            groups: BTreeMap::new(),
            resolving: HashSet::new(),
            lifetimes: HashMap::new(),
        })
    }

    fn field(&self, dict: &'a Dict, name: &str) -> Result<&'a Field, Error> {
        dict.fields
            .get(name)
            .or_else(|| self.unit.fallback.and_then(|f| f.fields.get(name)))
            .ok_or_else(|| Error(format!("field {name} is used but not defined")))
    }

    /// Resolves `elems` into items. `context` names the component or message
    /// that defines any group found.
    fn resolve(&mut self, dict: &'a Dict, elems: &'a [Elem], context: &str) -> Result<Vec<Item<'a>>, Error> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for elem in elems {
            match elem {
                Elem::Field { name, required } => {
                    let field = self.field(dict, name)?;
                    if FRAMING_TAGS.contains(&field.number) || !seen.insert(field.number) {
                        continue;
                    }
                    out.push(Item::Scalar { field, required: *required });
                }
                Elem::Component { name, required } => {
                    let comp = dict
                        .components
                        .get(name)
                        .ok_or_else(|| Error(format!("component {name} is used but not defined")))?;
                    // A component that only wraps a group: the group is the field.
                    if let [Elem::Group { name: group, required: group_required, children }] = comp.as_slice() {
                        let item = self.resolve_group(dict, group, *required && *group_required, children, name)?;
                        out.push(item);
                        continue;
                    }
                    self.resolve_component(dict, name)?;
                    out.push(Item::Component { name: name.clone(), required: *required });
                }
                Elem::Group { name, required, children } => {
                    out.push(self.resolve_group(dict, name, *required, children, context)?);
                }
            }
        }
        // A field listed next to a component that also has it: keep the component's,
        // so the tag is read into one place and written once.
        let mut from_components = Vec::new();
        for item in &out {
            if matches!(item, Item::Component { .. }) {
                self.item_tags(item, &mut from_components);
            }
        }
        out.retain(|item| match item {
            Item::Scalar { field, .. } => !from_components.contains(&field.number),
            _ => true,
        });
        Ok(pair_raw_data(out))
    }

    fn resolve_group(
        &mut self,
        dict: &'a Dict,
        name: &str,
        required: bool,
        children: &'a [Elem],
        context: &str,
    ) -> Result<Item<'a>, Error> {
        let count = self.field(dict, name)?;
        let group = GroupId { module: snake_ident(context), name: type_ident(name) };
        if !self.groups.contains_key(&group) {
            let mut items = self.resolve(dict, children, context)?;
            // The first field delimits entries, whatever the spec says.
            match items.first_mut() {
                Some(Item::Scalar { required, .. } | Item::RawData { required, .. } | Item::Group { required, .. }) => {
                    *required = true;
                }
                Some(Item::Component { .. }) => {}
                None => return err(format!("group {name} in {context} is empty")),
            }
            self.groups.insert(group.clone(), items);
        }
        Ok(Item::Group { count, required, group })
    }

    fn resolve_component(&mut self, dict: &'a Dict, name: &str) -> Result<(), Error> {
        if self.components.contains_key(name) {
            return Ok(());
        }
        if !self.resolving.insert(name.to_owned()) {
            return err(format!("component {name} contains itself"));
        }
        let elems = &dict.components[name];
        let items = self.resolve(dict, elems, name)?;
        self.resolving.remove(name);
        self.components.insert(name.to_owned(), ComponentDef { items, extern_path: None });
        Ok(())
    }

    fn resolve_header(&mut self) -> Result<(), Error> {
        let (dict, extern_path) = match &self.unit.header {
            HeaderSource::Own => (self.unit.dict, None),
            HeaderSource::Extern { transport, components } => (*transport, Some(components.clone())),
        };
        for (name, elems) in [(HEADER, &dict.header), (TRAILER, &dict.trailer)] {
            let items = self.resolve(dict, elems, name)?;
            self.components.insert(name.to_owned(), ComponentDef { items, extern_path: extern_path.clone() });
        }
        Ok(())
    }

    fn component_lifetime(&mut self, name: &str) -> bool {
        let key = component_key(name);
        if let Some(lt) = self.lifetimes.get(&key) {
            return *lt;
        }
        let items = self.components[name].items.clone();
        let lt = items.iter().any(|i| self.item_lifetime(i));
        self.lifetimes.insert(key, lt);
        lt
    }

    fn group_lifetime(&mut self, id: &GroupId) -> bool {
        let key = group_key(id);
        if let Some(lt) = self.lifetimes.get(&key) {
            return *lt;
        }
        let items = self.groups[id].clone();
        let lt = items.iter().any(|i| self.item_lifetime(i));
        self.lifetimes.insert(key, lt);
        lt
    }

    fn item_lifetime(&mut self, item: &Item<'a>) -> bool {
        match item {
            Item::Scalar { field, .. } => scalar_type(field, "").lifetime,
            Item::RawData { .. } => true,
            Item::Group { group, .. } => self.group_lifetime(group),
            Item::Component { name, .. } => self.component_lifetime(name),
        }
    }

    fn component_required(&self, name: &str) -> bool {
        self.components[name].items.iter().any(|i| self.item_required(i))
    }

    /// Whether a record cannot be built without a value for this item.
    fn item_required(&self, item: &Item<'a>) -> bool {
        match item {
            Item::Scalar { required, .. } | Item::RawData { required, .. } | Item::Group { required, .. } => *required,
            Item::Component { name, required } => *required && self.component_required(name),
        }
    }

    /// Tags a record declares, its components' included.
    fn item_tags(&self, item: &Item<'a>, out: &mut Vec<u32>) {
        match item {
            Item::Scalar { field, .. } => out.push(field.number),
            Item::RawData { length, .. } => out.push(length.number),
            Item::Group { count, .. } => out.push(count.number),
            Item::Component { name, .. } => {
                for i in &self.components[name].items {
                    self.item_tags(i, out);
                }
            }
        }
    }

    fn record_tags(&self, items: &[Item<'a>]) -> Vec<u32> {
        let mut tags = Vec::new();
        for item in items {
            self.item_tags(item, &mut tags);
        }
        let mut seen = HashSet::new();
        tags.retain(|t| seen.insert(*t));
        tags
    }

    #[allow(clippy::too_many_lines, reason = "one pass per generated module, in output order")]
    fn run(mut self) -> Result<String, Error> {
        self.resolve_header()?;
        let dict = self.unit.dict;
        let mut messages = Vec::new();
        for message in self.messages.clone() {
            let mut items = vec![Item::Component { name: HEADER.to_owned(), required: true }];
            items.extend(self.resolve(dict, &message.elems, &message.name)?);
            items.push(Item::Component { name: TRAILER.to_owned(), required: true });
            messages.push((message, items));
        }
        self.check_duplicate_tags(&messages);

        // Lifetimes of every record, before emission borrows the generator.
        for name in self.components.keys().cloned().collect::<Vec<_>>() {
            self.component_lifetime(&name);
        }
        for id in self.groups.keys().cloned().collect::<Vec<_>>() {
            self.group_lifetime(&id);
        }
        let message_lifetimes: Vec<bool> =
            messages.iter().map(|(_, items)| items.iter().any(|i| self.item_lifetime(i))).collect();

        let mut enums: BTreeSet<&'a str> = BTreeSet::new();
        let own_records = self
            .components
            .values()
            .filter(|c| c.extern_path.is_none())
            .map(|c| &c.items)
            .chain(self.groups.values())
            .chain(messages.iter().map(|(_, items)| items));
        for items in own_records {
            for item in items {
                if let Item::Scalar { field, .. } = item {
                    if has_enum(field) {
                        enums.insert(&field.name);
                    }
                }
            }
        }

        let d = self.unit.base_depth;
        let mut out = String::new();
        let w = &mut out;

        let mut length_tags: Vec<u32> = dict.fields.values().filter(|f| f.ty == "LENGTH").map(|f| f.number).collect();
        length_tags.sort_unstable();
        writeln!(w, "\n#[doc(hidden)]\npub const __LENGTH_TAGS: &[u32] = &{length_tags:?};").unwrap();

        writeln!(w, "\n/// Fields with enumerated values.\n#[allow(clippy::too_many_lines, clippy::struct_field_names)]\npub mod fields {{").unwrap();
        for name in &enums {
            let field = self.field(dict, name)?;
            let open = self.options.open_enums || self.options.open_enum_fields.contains(*name);
            emit_enum(w, field, open);
        }
        writeln!(w, "}}").unwrap();

        writeln!(w, "\n/// Components: reusable sets of fields.\n#[allow(clippy::too_many_lines, clippy::struct_field_names)]\npub mod components {{")
            .unwrap();
        for (name, def) in &self.components {
            if def.extern_path.is_none() {
                let doc = match name.as_str() {
                    HEADER => {
                        "Standard message header (framing tags 8, 9 and 35 are handled by the format).".to_owned()
                    }
                    TRAILER => "Standard message trailer (`CheckSum` (10) is handled by the format).".to_owned(),
                    _ => format!("Component `{name}`."),
                };
                let record = Record {
                    name: type_ident(name),
                    doc,
                    items: &def.items,
                    kind: RecordKind::Component,
                    depth: d + 1,
                    module: "components".to_owned(),
                };
                self.emit_record(w, &record);
            }
        }
        writeln!(w, "}}").unwrap();

        writeln!(w, "\n/// Repeating group entries, by the component or message that defines them.\n#[allow(clippy::too_many_lines, clippy::struct_field_names)]\npub mod groups {{").unwrap();
        let mut current: Option<&str> = None;
        for (id, items) in &self.groups {
            if current != Some(&id.module) {
                if current.is_some() {
                    writeln!(w, "}}").unwrap();
                }
                writeln!(w, "pub mod {} {{", id.module).unwrap();
                current = Some(&id.module);
            }
            let record = Record {
                name: id.name.clone(),
                doc: format!("Entry of group `{}`.", id.name),
                items,
                kind: RecordKind::GroupEntry,
                depth: d + 2,
                module: format!("groups::{}", id.module),
            };
            self.emit_record(w, &record);
        }
        if current.is_some() {
            writeln!(w, "}}").unwrap();
        }
        writeln!(w, "}}").unwrap();

        writeln!(
            w,
            "\n/// Messages.\n#[allow(clippy::too_many_lines, clippy::struct_field_names)]\npub mod messages {{"
        )
        .unwrap();
        for (message, items) in &messages {
            let doc = format!("`{}` (`MsgType` = {:?}).", message.name, message.msg_type);
            let record = Record {
                name: type_ident(&message.name),
                doc,
                items,
                kind: RecordKind::Message,
                depth: d + 1,
                module: "messages".to_owned(),
            };
            self.emit_record(w, &record);
        }
        writeln!(w, "}}").unwrap();

        let begin_string = match &self.unit.header {
            HeaderSource::Own => dict.begin_string.clone(),
            HeaderSource::Extern { transport, .. } => transport.begin_string.clone(),
        };
        let lifetime = message_lifetimes.iter().any(|lt| *lt);
        let header_lifetime = self.component_lifetime(HEADER);
        emit_message_enum(w, &begin_string, &messages, lifetime, header_lifetime, &self.header_path(d));
        Ok(out)
    }

    /// Warns about tags a record would get twice, from two of its parts.
    fn check_duplicate_tags(&self, messages: &[(&Message, Vec<Item<'a>>)]) {
        let records = messages
            .iter()
            .map(|(m, items)| (m.name.as_str(), items))
            .chain(self.components.iter().map(|(n, c)| (n.as_str(), &c.items)))
            .chain(self.groups.iter().map(|(id, items)| (id.name.as_str(), items)));
        for (name, items) in records {
            let mut tags = Vec::new();
            for item in items {
                self.item_tags(item, &mut tags);
            }
            let mut seen = HashSet::new();
            let dups: BTreeSet<u32> = tags.into_iter().filter(|t| !seen.insert(*t)).collect();
            if !dups.is_empty() {
                println!(
                    "cargo:warning=fix_codegen: {name} gets tags {dups:?} from more than one of its fields or components; the first one wins"
                );
            }
        }
    }

    /// Path to the header's `components` module, from a module at `depth`.
    fn header_path(&self, depth: usize) -> String {
        match &self.unit.header {
            HeaderSource::Own => format!("{}components::", up(depth - self.unit.base_depth)),
            HeaderSource::Extern { components, .. } => {
                if components.starts_with("::") {
                    components.clone()
                } else {
                    format!("{}{components}", up(depth))
                }
            }
        }
    }
}

/// Merges each LENGTH field with the DATA or XMLDATA field right after it.
fn pair_raw_data(items: Vec<Item<'_>>) -> Vec<Item<'_>> {
    let mut out: Vec<Item<'_>> = Vec::with_capacity(items.len());
    for item in items {
        if let Item::Scalar { field: data, required } = &item {
            if matches!(data.ty.as_str(), "DATA" | "XMLDATA") {
                if let Some(Item::Scalar { field: length, required: length_required }) = out.last() {
                    if length.ty == "LENGTH" {
                        let length = *length;
                        let required = *required || *length_required;
                        out.pop();
                        out.push(Item::RawData { length, data, required });
                        continue;
                    }
                }
            }
        }
        out.push(item);
    }
    out
}

fn up(n: usize) -> String {
    "super::".repeat(n)
}

// ---------------------------------------------------------------------------
// Types

/// Rust type of a scalar field.
struct ScalarType {
    ty: String,
    /// Holds a `'a` borrow.
    lifetime: bool,
    /// Read with the borrowing string seed rather than `next_value`.
    borrowed_str: bool,
}

fn has_enum(field: &Field) -> bool {
    !field.values.is_empty() && field.ty != "BOOLEAN"
}

fn is_multiple(field: &Field) -> bool {
    matches!(field.ty.as_str(), "MULTIPLEVALUESTRING" | "MULTIPLESTRINGVALUE" | "MULTIPLECHARVALUE")
}

/// `prefix` leads from the current module to the dictionary root.
fn scalar_type(field: &Field, prefix: &str) -> ScalarType {
    let plain = |ty: &str| ScalarType { ty: ty.to_owned(), lifetime: false, borrowed_str: false };
    if has_enum(field) {
        let ty = format!("{prefix}fields::{}", type_ident(&field.name));
        return plain(&if is_multiple(field) { format!("::serde_fix::MultipleValues<{ty}>") } else { ty });
    }
    match field.ty.as_str() {
        "INT" | "DAYOFMONTH" => plain("i64"),
        "SEQNUM" | "LENGTH" | "NUMINGROUP" | "TAGNUM" => plain("u64"),
        "FLOAT" | "QTY" | "PRICE" | "PRICEOFFSET" | "AMT" | "PERCENTAGE" => plain("::serde_fix::Decimal"),
        "CHAR" => plain("char"),
        "BOOLEAN" => plain("bool"),
        // TIME is the FIX 4.0/4.1 name of UTCTimestamp.
        "UTCTIMESTAMP" | "TIME" => plain("::serde_fix::UtcTimestamp"),
        "UTCTIMEONLY" => plain("::serde_fix::UtcTimeOnly"),
        "UTCDATEONLY" | "UTCDATE" => plain("::serde_fix::UtcDateOnly"),
        // DATE is the FIX 4.0/4.1 date, YYYYMMDD.
        "LOCALMKTDATE" | "DATE" => plain("::serde_fix::LocalMktDate"),
        "LOCALMKTTIME" => plain("::serde_fix::LocalMktTime"),
        "TZTIMESTAMP" => plain("::serde_fix::TzTimestamp"),
        "TZTIMEONLY" => plain("::serde_fix::TzTimeOnly"),
        "MONTHYEAR" => plain("::serde_fix::MonthYear"),
        "CURRENCY" => plain("::serde_fix::Currency"),
        "COUNTRY" => plain("::serde_fix::Country"),
        "EXCHANGE" => plain("::serde_fix::Exchange"),
        "LANGUAGE" => plain("::serde_fix::Language"),
        "MULTIPLECHARVALUE" => plain("::serde_fix::MultipleValues<char>"),
        "MULTIPLEVALUESTRING" | "MULTIPLESTRINGVALUE" => {
            ScalarType { ty: "::serde_fix::MultipleStrings<'a>".to_owned(), lifetime: true, borrowed_str: false }
        }
        // STRING, XID, XIDREF, unpaired DATA/XMLDATA, and unknown types.
        _ => ScalarType { ty: "::std::borrow::Cow<'a, str>".to_owned(), lifetime: true, borrowed_str: true },
    }
}

// ---------------------------------------------------------------------------
// Emission

const P: &str = "::serde_fix::__private";

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordKind {
    Component,
    GroupEntry,
    Message,
}

struct Record<'r, 'a> {
    name: String,
    doc: String,
    items: &'r [Item<'a>],
    kind: RecordKind,
    /// Depth of the module the record is emitted in.
    depth: usize,
    /// Path of that module below the dictionary root, like `groups::logon`.
    module: String,
}

/// One field of a generated struct.
struct Slot {
    ident: String,
    /// Type of the struct field.
    ty: String,
    /// Type of the builder field.
    builder_ty: String,
    lifetime: bool,
    shape: Shape,
    doc: String,
}

enum Shape {
    /// Scalar or raw data: `tag`, read with `next_str` or `next_value`.
    Value {
        tag: u32,
        borrowed_str: bool,
        required: bool,
    },
    Group {
        tag: u32,
        required: bool,
    },
    /// `path` is the component type without lifetime, `required` whether the
    /// struct field is the component itself (not an `Option`).
    Component {
        path: String,
        lifetime: bool,
        optional: bool,
    },
}

impl<'a> Generator<'a, '_> {
    fn slots(&self, record: &Record<'_, 'a>) -> Vec<Slot> {
        let to_dict = up(record.depth - self.unit.base_depth);
        let header_path = self.header_path(record.depth);
        let mut names = HashSet::new();
        let mut ident = |name: &str, tag: Option<u32>| {
            let id = snake_ident(name);
            if names.insert(id.clone()) {
                id
            } else {
                let id = format!("{}_{}", id.trim_start_matches("r#"), tag.map_or("2".to_owned(), |t| t.to_string()));
                names.insert(id.clone());
                id
            }
        };
        let mut slots = Vec::new();
        for item in record.items {
            match item {
                Item::Scalar { field, required } => {
                    let t = scalar_type(field, &to_dict);
                    slots.push(Slot {
                        ident: ident(&field.name, Some(field.number)),
                        ty: if *required { t.ty.clone() } else { format!("Option<{}>", t.ty) },
                        builder_ty: format!("Option<{}>", t.ty),
                        lifetime: t.lifetime,
                        shape: Shape::Value { tag: field.number, borrowed_str: t.borrowed_str, required: *required },
                        doc: format!("`{}` ({})", field.name, field.number),
                    });
                }
                Item::RawData { length, data, required } => {
                    let ty = format!("::serde_fix::RawData<'a, {}>", data.number);
                    slots.push(Slot {
                        ident: ident(&data.name, Some(data.number)),
                        ty: if *required { ty.clone() } else { format!("Option<{ty}>") },
                        builder_ty: format!("Option<{ty}>"),
                        lifetime: true,
                        shape: Shape::Value { tag: length.number, borrowed_str: false, required: *required },
                        doc: format!(
                            "`{}` ({}), length in `{}` ({})",
                            data.name, data.number, length.name, length.number
                        ),
                    });
                }
                Item::Group { count, required, group } => {
                    let lt = self.lifetimes[&group_key(group)];
                    let generic = if lt { "<'a>" } else { "" };
                    let entry = if record.module == format!("groups::{}", group.module) {
                        format!("{}{generic}", group.name)
                    } else {
                        format!("{to_dict}groups::{}::{}{generic}", group.module, group.name)
                    };
                    slots.push(Slot {
                        ident: ident(&count.name, Some(count.number)),
                        ty: format!("Vec<{entry}>"),
                        builder_ty: format!("Option<Vec<{entry}>>"),
                        lifetime: lt,
                        shape: Shape::Group { tag: count.number, required: *required },
                        doc: format!("`{}` ({}): repeating group", count.name, count.number),
                    });
                }
                Item::Component { name, required } => {
                    let lt = self.lifetimes[&component_key(name)];
                    let path = match name.as_str() {
                        HEADER | TRAILER => format!("{header_path}{}", type_ident(name)),
                        _ => format!("{to_dict}components::{}", type_ident(name)),
                    };
                    // A component referenced from its own module needs no path.
                    let path = match path.strip_prefix(&format!("{to_dict}components::")) {
                        Some(bare) if record.module == "components" => bare.to_owned(),
                        _ => path,
                    };
                    let generic = if lt { "<'a>" } else { "" };
                    let optional = !required && self.component_required(name);
                    let field_name = match name.as_str() {
                        HEADER => "header".to_owned(),
                        TRAILER => "trailer".to_owned(),
                        _ => name.clone(),
                    };
                    slots.push(Slot {
                        ident: ident(&field_name, None),
                        ty: if optional { format!("Option<{path}{generic}>") } else { format!("{path}{generic}") },
                        builder_ty: format!("{path}Builder{generic}"),
                        lifetime: lt,
                        shape: Shape::Component { path, lifetime: lt, optional },
                        doc: format!("Component `{name}`"),
                    });
                }
            }
        }
        slots
    }

    #[allow(clippy::too_many_lines, reason = "one section per generated item, in output order")]
    fn emit_record(&self, w: &mut String, record: &Record<'_, 'a>) {
        let name = &record.name;
        let slots = self.slots(record);
        let lt = slots.iter().any(|s| s.lifetime);
        let (gen_a, gen_any, gen_static) = if lt { ("<'a>", "<'_>", "<'static>") } else { ("", "", "") };
        let required: Vec<&Slot> =
            record.items.iter().zip(&slots).filter(|(i, _)| self.item_required(i)).map(|(_, s)| s).collect();
        let to_dict = up(record.depth - self.unit.base_depth);

        // Struct.
        let default = if required.is_empty() { ", Default" } else { "" };
        writeln!(w, "/// {}\n#[derive(Clone, Debug, PartialEq{default})]\npub struct {name}{gen_a} {{", record.doc)
            .unwrap();
        for s in &slots {
            writeln!(w, "    /// {}\n    pub {}: {},", s.doc, s.ident, s.ty).unwrap();
        }
        writeln!(w, "}}\n").unwrap();

        // Constructor from the required fields.
        if !required.is_empty() {
            let gen_req = if required.iter().any(|s| s.lifetime) { "<'a>" } else { "" };
            // Without a borrowed required field, `new` builds any lifetime.
            let (impl_gen, self_gen) = if gen_req.is_empty() { ("", gen_any) } else { (gen_a, gen_a) };
            writeln!(w, "/// Required fields of [`{name}`].\n#[derive(Clone, Debug, PartialEq)]\npub struct {name}Required{gen_req} {{").unwrap();
            for s in &required {
                writeln!(w, "    /// {}\n    pub {}: {},", s.doc, s.ident, s.ty).unwrap();
            }
            writeln!(w, "}}\n").unwrap();
            writeln!(
                w,
                "impl{impl_gen} {name}{self_gen} {{\n    /// A value with the required fields set and every other one empty."
            )
            .unwrap();
            writeln!(w, "    #[must_use]\n    #[allow(clippy::needless_pass_by_value)]\n    pub fn new(required: {name}Required{gen_req}) -> Self {{\n        {name} {{").unwrap();
            for (item, s) in record.items.iter().zip(&slots) {
                if self.item_required(item) {
                    writeln!(w, "            {0}: required.{0},", s.ident).unwrap();
                } else {
                    let empty = match &s.shape {
                        Shape::Value { .. } | Shape::Component { optional: true, .. } => "None",
                        Shape::Group { .. } => "Vec::new()",
                        Shape::Component { path, .. } => &format!("{path}::default()"),
                    };
                    writeln!(w, "            {}: {empty},", s.ident).unwrap();
                }
            }
            writeln!(w, "        }}\n    }}\n}}\n").unwrap();
            writeln!(w, "impl{impl_gen} From<{name}Required{gen_req}> for {name}{self_gen} {{\n    fn from(required: {name}Required{gen_req}) -> Self {{\n        {name}::new(required)\n    }}\n}}\n").unwrap();
        }

        // Builder.
        writeln!(w, "#[doc(hidden)]\n#[derive(Default)]\npub struct {name}Builder{gen_a} {{").unwrap();
        for s in &slots {
            writeln!(w, "    {}: {},", s.ident, s.builder_ty).unwrap();
        }
        writeln!(w, "}}\n").unwrap();

        // FieldSet.
        writeln!(w, "impl<'a> {P}::FieldSet<'a> for {name}{gen_a} {{\n    type Builder = {name}Builder{gen_a};\n")
            .unwrap();
        writeln!(w, "    fn accept<'de: 'a, A: {P}::de::MapAccess<'de>>(b: &mut Self::Builder, tag: u32, map: &mut A) -> Result<bool, A::Error> {{").unwrap();
        let components: Vec<&Slot> = slots.iter().filter(|s| matches!(s.shape, Shape::Component { .. })).collect();
        let mut chain: Vec<String> = components
            .iter()
            .map(|s| {
                let Shape::Component { path, lifetime, .. } = &s.shape else { unreachable!() };
                let ty = format!("{path}{}", if *lifetime { "<'a>" } else { "" });
                format!("<{ty} as {P}::FieldSet<'a>>::accept(&mut b.{}, tag, map)", s.ident)
            })
            .collect();
        // A `Result<bool, _>`: whether a component took the tag.
        let chain = match chain.len() {
            0 => "Ok(false)".to_owned(),
            1 => chain.remove(0),
            _ => format!("Ok({}?)", chain.join("?\n                || ")),
        };
        let has_values = slots.iter().any(|s| !matches!(s.shape, Shape::Component { .. }));
        if has_values {
            writeln!(w, "        match tag {{").unwrap();
            for s in &slots {
                match &s.shape {
                    Shape::Value { tag, borrowed_str, .. } => {
                        let read = if *borrowed_str { "read_str" } else { "read" };
                        writeln!(w, "            {tag} => {P}::{read}(&mut b.{}, map, \"{tag}\")?,", s.ident).unwrap();
                    }
                    Shape::Group { tag, .. } => {
                        writeln!(w, "            {tag} => {P}::read(&mut b.{}, map, \"{tag}\")?,", s.ident).unwrap();
                    }
                    Shape::Component { .. } => {}
                }
            }
            writeln!(w, "            _ => return {chain},\n        }}\n        Ok(true)\n    }}\n").unwrap();
        } else {
            writeln!(w, "        let _ = (&b, tag, &map);\n        {chain}\n    }}\n").unwrap();
        }

        // is_empty
        writeln!(w, "    fn is_empty(b: &Self::Builder) -> bool {{").unwrap();
        let mut conds = Vec::new();
        for s in &slots {
            match &s.shape {
                Shape::Value { .. } | Shape::Group { .. } => conds.push(format!("b.{}.is_none()", s.ident)),
                Shape::Component { path, lifetime, .. } => {
                    let ty = format!("{path}{}", if *lifetime { "<'a>" } else { "" });
                    conds.push(format!("<{ty} as {P}::FieldSet<'a>>::is_empty(&b.{})", s.ident));
                }
            }
        }
        if conds.is_empty() {
            conds.push("let _ = b; true".to_owned());
        }
        writeln!(w, "        {}\n    }}\n", conds.join("\n            && ")).unwrap();

        // finish
        writeln!(w, "    fn finish<E: {P}::de::Error>(b: Self::Builder) -> Result<Self, E> {{").unwrap();
        if slots.is_empty() {
            writeln!(w, "        let _ = b;").unwrap();
        }
        writeln!(w, "        Ok({name} {{").unwrap();
        for s in &slots {
            let value = match &s.shape {
                Shape::Value { tag, required: true, .. } | Shape::Group { tag, required: true } => {
                    format!("{P}::required(b.{}, \"{tag}\")?", s.ident)
                }
                Shape::Value { .. } => format!("b.{}", s.ident),
                Shape::Group { .. } => format!("b.{}.unwrap_or_default()", s.ident),
                Shape::Component { path, lifetime, optional } => {
                    let ty = format!("<{path}{} as {P}::FieldSet<'a>>", if *lifetime { "<'a>" } else { "" });
                    if *optional {
                        format!("if {ty}::is_empty(&b.{0}) {{ None }} else {{ Some({ty}::finish(b.{0})?) }}", s.ident)
                    } else {
                        format!("{ty}::finish(b.{})?", s.ident)
                    }
                }
            };
            writeln!(w, "            {}: {value},", s.ident).unwrap();
        }
        writeln!(w, "        }})\n    }}\n").unwrap();

        // serialize_fields
        writeln!(
            w,
            "    fn serialize_fields<S: {P}::ser::SerializeStruct>(&self, s: &mut S) -> Result<(), S::Error> {{"
        )
        .unwrap();
        for s in &slots {
            match &s.shape {
                Shape::Value { tag, required: true, .. } | Shape::Group { tag, required: true } => {
                    writeln!(w, "        s.serialize_field(\"{tag}\", &self.{})?;", s.ident).unwrap();
                }
                Shape::Value { tag, .. } => writeln!(
                    w,
                    "        if let Some(v) = &self.{} {{\n            s.serialize_field(\"{tag}\", v)?;\n        }}",
                    s.ident
                )
                .unwrap(),
                Shape::Group { tag, .. } => {
                    writeln!(w, "        if !self.{0}.is_empty() {{\n            s.serialize_field(\"{tag}\", &self.{0})?;\n        }}", s.ident).unwrap();
                }
                Shape::Component { optional: true, .. } => {
                    writeln!(w, "        if let Some(c) = &self.{} {{\n            {P}::FieldSet::serialize_fields(c, s)?;\n        }}", s.ident).unwrap();
                }
                Shape::Component { .. } => {
                    writeln!(w, "        {P}::FieldSet::serialize_fields(&self.{}, s)?;", s.ident).unwrap();
                }
            }
        }
        if slots.is_empty() {
            writeln!(w, "        let _ = s;").unwrap();
        }
        writeln!(w, "        Ok(())\n    }}\n").unwrap();

        // field_count
        let mut terms = Vec::new();
        for s in &slots {
            terms.push(match &s.shape {
                Shape::Value { required: true, .. } | Shape::Group { required: true, .. } => "1".to_owned(),
                Shape::Value { .. } => format!("usize::from(self.{}.is_some())", s.ident),
                Shape::Group { .. } => format!("usize::from(!self.{}.is_empty())", s.ident),
                Shape::Component { optional: true, .. } => {
                    format!("self.{}.as_ref().map_or(0, {P}::FieldSet::field_count)", s.ident)
                }
                Shape::Component { .. } => format!("{P}::FieldSet::field_count(&self.{})", s.ident),
            });
        }
        if terms.is_empty() {
            terms.push("0".to_owned());
        }
        writeln!(w, "    fn field_count(&self) -> usize {{\n        {}\n    }}\n}}\n", terms.join("\n            + "))
            .unwrap();

        // Records read and write themselves.
        if record.kind != RecordKind::Component {
            let mut tags = self.record_tags(record.items);
            if record.kind == RecordKind::GroupEntry {
                // The delimiter first: the first tag of the first item.
                let mut first = Vec::new();
                self.item_tags(&record.items[0], &mut first);
                if let Some(delim) = first.first() {
                    tags.retain(|t| t != delim);
                    tags.insert(0, *delim);
                }
            }
            let tags: Vec<String> = tags.iter().map(|t| format!("\"{t}\"")).collect();
            writeln!(w, "impl {name}{gen_any} {{\n    #[doc(hidden)]\n    pub const TAGS: &'static [&'static str] = &[{}];\n}}\n", tags.join(", ")).unwrap();
            let de_lt = if lt { "impl<'de: 'a, 'a>" } else { "impl<'de>" };
            writeln!(w, "{de_lt} {P}::serde::Deserialize<'de> for {name}{gen_a} {{").unwrap();
            writeln!(w, "    fn deserialize<D: {P}::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {{")
                .unwrap();
            writeln!(
                w,
                "        {P}::deserialize_record(d, {name:?}, Self::TAGS, {P}::Unknown {{ reject: {}, length_tags: {to_dict}__LENGTH_TAGS }})\n    }}\n}}\n",
                self.options.reject_unknown
            )
            .unwrap();
            writeln!(w, "impl {P}::serde::Serialize for {name}{gen_any} {{").unwrap();
            writeln!(w, "    fn serialize<S: {P}::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {{")
                .unwrap();
            if record.kind == RecordKind::GroupEntry {
                if let Some(missing) = self.first_missing(&record.items[0], &slots[0]) {
                    writeln!(w, "        if {missing} {{\n            return Err(<S::Error as {P}::serde::ser::Error>::custom(\"a group entry must have its delimiter, the first field\"));\n        }}").unwrap();
                }
            }
            writeln!(w, "        {P}::serialize_record(self, {name:?}, s)\n    }}\n}}\n").unwrap();
        }

        // Owned conversion.
        if lt {
            writeln!(w, "impl {P}::IntoOwned for {name}<'_> {{\n    type Owned = {name}{gen_static};\n    fn into_owned(self) -> {name}{gen_static} {{\n        {name} {{").unwrap();
            for s in &slots {
                if s.lifetime {
                    writeln!(w, "            {0}: {P}::IntoOwned::into_owned(self.{0}),", s.ident).unwrap();
                } else {
                    writeln!(w, "            {0}: self.{0},", s.ident).unwrap();
                }
            }
            writeln!(w, "        }}\n    }}\n}}\n").unwrap();
            writeln!(w, "impl {name}<'_> {{\n    /// Copies every borrowed value, detaching the result from the input buffer.\n    #[must_use]\n    pub fn into_owned(self) -> {name}<'static> {{\n        {P}::IntoOwned::into_owned(self)\n    }}\n}}\n").unwrap();
        }
    }

    /// For a group entry starting with a component: an expression true when the
    /// delimiter is missing. `None` when the delimiter is a required field.
    fn first_missing(&self, item: &Item<'a>, slot: &Slot) -> Option<String> {
        let Item::Component { name, .. } = item else { return None };
        let Shape::Component { optional, .. } = &slot.shape else { return None };
        let inner = self.components[name].items.first()?;
        let field = match inner {
            Item::Scalar { field, required: false } => snake_ident(&field.name),
            Item::RawData { data, required: false, .. } => snake_ident(&data.name),
            _ => return None,
        };
        Some(if *optional {
            format!("!self.{}.as_ref().is_some_and(|c| c.{field}.is_some())", slot.ident)
        } else {
            format!("self.{}.{field}.is_none()", slot.ident)
        })
    }
}

fn emit_enum(w: &mut String, field: &Field, open: bool) {
    let name = type_ident(&field.name);
    writeln!(w, "/// `{}` ({}).", field.name, field.number).unwrap();
    let copy = if open { "" } else { ", Copy" };
    writeln!(w, "#[derive(Clone{copy}, Debug, PartialEq, Eq, Hash)]\npub enum {name} {{").unwrap();
    let mut used_variants = HashSet::new();
    let mut used_values = HashSet::new();
    let mut variants = Vec::new();
    for (value, description) in &field.values {
        if !used_values.insert(value) {
            continue;
        }
        let mut variant =
            if description.is_empty() { variant_ident(&format!("V{value}")) } else { variant_ident(description) };
        if variant == "Unknown" && open {
            "UnknownValue".clone_into(&mut variant);
        }
        if !used_variants.insert(variant.clone()) {
            variant = variant_ident(&format!("{variant}_{value}"));
            used_variants.insert(variant.clone());
        }
        writeln!(w, "    /// `{description}` (`{value:?}`)\n    {variant},").unwrap();
        variants.push((variant, value));
    }
    if open {
        writeln!(w, "    /// A value the spec does not list.\n    Unknown(Box<str>),").unwrap();
    }
    writeln!(w, "}}\n").unwrap();

    let values: Vec<String> = variants.iter().map(|(_, v)| format!("{v:?}")).collect();
    writeln!(w, "impl {P}::FixEnum for {name} {{\n    const NAME: &'static str = {:?};\n    const VALUES: &'static [&'static str] = &[{}];\n", field.name, values.join(", ")).unwrap();
    writeln!(w, "    fn from_fix(value: &str) -> Option<Self> {{\n        Some(match value {{").unwrap();
    for (variant, value) in &variants {
        writeln!(w, "            {value:?} => {name}::{variant},").unwrap();
    }
    let fallback = if open { format!("_ => {name}::Unknown(value.into()),") } else { "_ => return None,".to_owned() };
    writeln!(w, "            {fallback}\n        }})\n    }}\n").unwrap();
    writeln!(w, "    fn as_fix(&self) -> &str {{\n        match self {{").unwrap();
    for (variant, value) in &variants {
        writeln!(w, "            {name}::{variant} => {value:?},").unwrap();
    }
    if open {
        writeln!(w, "            {name}::Unknown(value) => value,").unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();
    writeln!(w, "impl {name} {{\n    /// The value on the wire.\n    #[must_use]\n    pub fn as_str(&self) -> &str {{\n        {P}::FixEnum::as_fix(self)\n    }}\n}}\n").unwrap();
    writeln!(w, "impl ::std::str::FromStr for {name} {{\n    type Err = {P}::UnknownValue;\n    fn from_str(s: &str) -> Result<Self, Self::Err> {{\n        <Self as {P}::FixEnum>::from_fix(s).ok_or_else(|| {P}::UnknownValue {{ field: {:?}, value: s.to_owned() }})\n    }}\n}}\n", field.name).unwrap();
    writeln!(w, "impl ::std::fmt::Display for {name} {{\n    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {{\n        f.write_str(self.as_str())\n    }}\n}}\n").unwrap();
    writeln!(w, "impl {P}::serde::Serialize for {name} {{\n    fn serialize<S: {P}::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {{\n        {P}::serialize_enum(self, s)\n    }}\n}}\n").unwrap();
    writeln!(w, "impl<'de> {P}::serde::Deserialize<'de> for {name} {{\n    fn deserialize<D: {P}::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {{\n        {P}::deserialize_enum(d)\n    }}\n}}\n").unwrap();
}

fn emit_message_enum(
    w: &mut String,
    begin_string: &str,
    messages: &[(&Message, Vec<Item<'_>>)],
    lt: bool,
    header_lt: bool,
    header_path: &str,
) {
    let (gen_a, gen_any, gen_static) = if lt { ("<'a>", "<'_>", "<'static>") } else { ("", "", "") };
    let header_gen = if header_lt { "<'a>" } else { "" };
    let variants: Vec<(String, &str)> =
        messages.iter().map(|(m, _)| (type_ident(&m.name), m.msg_type.as_str())).collect();
    writeln!(w, "\n/// Any message of this dictionary, dispatched on `MsgType` (35).\n#[derive(Clone, Debug, PartialEq)]\n#[allow(clippy::large_enum_variant)]\npub enum Message{gen_a} {{").unwrap();
    for ((name, msg_type), (m, _)) in variants.iter().zip(messages) {
        writeln!(w, "    /// `{}` (`MsgType` = {msg_type:?})\n    {name}(Box<messages::{name}{gen_a}>),", m.name)
            .unwrap();
    }
    writeln!(w, "}}\n").unwrap();
    let msg_types: Vec<String> = variants.iter().map(|(_, t)| format!("{t:?}")).collect();
    writeln!(w, "// One match arm per message.\n#[allow(clippy::too_many_lines)]\nimpl{gen_a} Message{gen_a} {{\n    /// `MsgType` (35) of every message in this enum, in variant order.\n    pub const MSG_TYPES: &'static [&'static str] = &[{}];\n", msg_types.join(", ")).unwrap();
    writeln!(
        w,
        "    /// `MsgType` (35) of this message.\n    #[must_use]\n    pub fn msg_type(&self) -> &'static str {{\n        match self {{"
    )
    .unwrap();
    for (name, msg_type) in &variants {
        writeln!(w, "            Message::{name}(_) => {msg_type:?},").unwrap();
    }
    writeln!(w, "        }}\n    }}\n").unwrap();
    for (method, refm) in [("header", "&"), ("header_mut", "&mut ")] {
        writeln!(w, "    /// The standard header.\n    #[must_use]\n    pub fn {method}({refm}self) -> {refm}{header_path}StandardHeader{header_gen} {{\n        match self {{").unwrap();
        for (name, _) in &variants {
            writeln!(w, "            Message::{name}(m) => {refm}m.header,").unwrap();
        }
        writeln!(w, "        }}\n    }}\n").unwrap();
    }
    if lt {
        writeln!(w, "    /// Copies every borrowed value, detaching the result from the input buffer.\n    #[must_use]\n    pub fn into_owned(self) -> Message{gen_static} {{\n        match self {{").unwrap();
        for (name, _) in &variants {
            writeln!(w, "            Message::{name}(m) => Message::{name}({P}::boxed_into_owned(m)),").unwrap();
        }
        writeln!(w, "        }}\n    }}").unwrap();
    }
    writeln!(w, "}}\n").unwrap();

    // serde: externally tagged on MsgType, named after the BeginString.
    writeln!(w, "impl {P}::serde::Serialize for Message{gen_any} {{\n    #[allow(clippy::too_many_lines)]\n    fn serialize<S: {P}::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {{\n        match self {{").unwrap();
    for (i, (name, msg_type)) in variants.iter().enumerate() {
        writeln!(
            w,
            "            Message::{name}(m) => s.serialize_newtype_variant({begin_string:?}, {i}, {msg_type:?}, &**m),"
        )
        .unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();
    let de_lt = if lt { "impl<'de: 'a, 'a>" } else { "impl<'de>" };
    writeln!(w, "{de_lt} {P}::serde::Deserialize<'de> for Message{gen_a} {{\n    #[allow(clippy::too_many_lines)]\n    fn deserialize<D: {P}::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {{").unwrap();
    writeln!(w, "        struct V{gen_a}(::std::marker::PhantomData<Message{gen_a}>);").unwrap();
    writeln!(w, "        {de_lt} {P}::de::Visitor<'de> for V{gen_a} {{\n            type Value = Message{gen_a};")
        .unwrap();
    writeln!(w, "            fn expecting(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {{\n                f.write_str(\"a {begin_string} message\")\n            }}").unwrap();
    writeln!(
        w,
        "            fn visit_enum<A: {P}::de::EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {{"
    )
    .unwrap();
    writeln!(w, "                let (index, variant) = data.variant_seed({P}::VariantIndex(Message::MSG_TYPES))?;\n                Ok(match index {{").unwrap();
    for (i, (name, _)) in variants.iter().enumerate() {
        writeln!(w, "                    {i} => Message::{name}({P}::boxed_variant(variant)?),").unwrap();
    }
    writeln!(w, "                    _ => unreachable!(\"VariantIndex returns an index of MSG_TYPES\"),\n                }})\n            }}\n        }}").unwrap();
    writeln!(
        w,
        "        d.deserialize_enum({begin_string:?}, Message::MSG_TYPES, V(::std::marker::PhantomData))\n    }}\n}}"
    )
    .unwrap();

    for (name, _) in &variants {
        writeln!(w, "\nimpl{gen_a} From<messages::{name}{gen_a}> for Message{gen_a} {{\n    fn from(m: messages::{name}{gen_a}) -> Self {{\n        Message::{name}(Box::new(m))\n    }}\n}}").unwrap();
    }
}

/// The root `Message` of FIXT mode: session messages, or application messages
/// chosen by `ApplVerID` (1128) or the session's `DefaultApplVerID`.
fn emit_fixt_dispatch(w: &mut String, apps: &[(String, String)]) {
    writeln!(w, "\n/// Any message: a session message, or an application message chosen by `ApplVerID` (1128),\n/// or by the `DefaultApplVerID` given to `serde_fix::Deserializer::default_appl_ver_id` when 1128 is absent.").unwrap();
    writeln!(w, "#[derive(Clone, Debug, PartialEq)]\npub enum Message<'a> {{\n    /// A session message.\n    Session(session::Message<'a>),").unwrap();
    for (module, appl_ver_id) in apps {
        writeln!(
            w,
            "    /// An application message of `ApplVerID` {appl_ver_id:?}.\n    {}({module}::Message<'a>),",
            type_ident(module)
        )
        .unwrap();
    }
    writeln!(w, "}}\n").unwrap();
    writeln!(w, "impl<'a> Message<'a> {{\n    /// The standard header.\n    #[must_use]\n    pub fn header(&self) -> &session::components::StandardHeader<'a> {{\n        match self {{\n            Message::Session(m) => m.header(),").unwrap();
    for (module, _) in apps {
        writeln!(w, "            Message::{}(m) => m.header(),", type_ident(module)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n\n    /// `MsgType` (35) of this message.\n    #[must_use]\n    pub fn msg_type(&self) -> &'static str {{\n        match self {{\n            Message::Session(m) => m.msg_type(),").unwrap();
    for (module, _) in apps {
        writeln!(w, "            Message::{}(m) => m.msg_type(),", type_ident(module)).unwrap();
    }
    writeln!(w, "        }}\n    }}\n\n    /// Copies every borrowed value, detaching the result from the input buffer.\n    #[must_use]\n    pub fn into_owned(self) -> Message<'static> {{\n        match self {{\n            Message::Session(m) => Message::Session(m.into_owned()),").unwrap();
    for (module, _) in apps {
        let v = type_ident(module);
        writeln!(w, "            Message::{v}(m) => Message::{v}(m.into_owned()),").unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();

    writeln!(w, "impl {P}::serde::Serialize for Message<'_> {{\n    fn serialize<S: {P}::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {{\n        match self {{").unwrap();
    writeln!(
        w,
        "            Message::Session(m) => s.serialize_newtype_variant(::serde_fix::APPL_VER_ID_DISPATCH, 0, \"\", m),"
    )
    .unwrap();
    for (i, (module, appl_ver_id)) in apps.iter().enumerate() {
        writeln!(w, "            Message::{}(m) => s.serialize_newtype_variant(::serde_fix::APPL_VER_ID_DISPATCH, {}, {appl_ver_id:?}, m),", type_ident(module), i + 1).unwrap();
    }
    writeln!(w, "        }}\n    }}\n}}\n").unwrap();

    writeln!(w, "impl<'de: 'a, 'a> {P}::serde::Deserialize<'de> for Message<'a> {{\n    fn deserialize<D: {P}::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {{").unwrap();
    writeln!(w, "        struct V<'a>(::std::marker::PhantomData<Message<'a>>);\n        impl<'de: 'a, 'a> {P}::de::Visitor<'de> for V<'a> {{\n            type Value = Message<'a>;").unwrap();
    writeln!(w, "            fn expecting(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {{\n                f.write_str(\"a FIXT message\")\n            }}").unwrap();
    writeln!(
        w,
        "            fn visit_enum<A: {P}::de::EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {{"
    )
    .unwrap();
    writeln!(w, "                use {P}::de::{{Error as _, VariantAccess as _}};\n                let ((msg_type, appl_ver_id), variant) = data.variant_seed({P}::ApplVerKey)?;").unwrap();
    writeln!(w, "                if session::Message::MSG_TYPES.contains(&msg_type.as_str()) {{\n                    return Ok(Message::Session(variant.newtype_variant()?));\n                }}").unwrap();
    writeln!(w, "                match appl_ver_id.as_str() {{").unwrap();
    for (module, appl_ver_id) in apps {
        writeln!(
            w,
            "                    {appl_ver_id:?} => Ok(Message::{}(variant.newtype_variant()?)),",
            type_ident(module)
        )
        .unwrap();
    }
    writeln!(w, "                    \"\" => Err(A::Error::custom(format!(\"MsgType(35) {{msg_type:?}} is not a session message, and there is no ApplVerID(1128) nor DefaultApplVerID\"))),").unwrap();
    writeln!(w, "                    other => Err(A::Error::custom(format!(\"ApplVerID {{other:?}} is not supported\"))),\n                }}\n            }}\n        }}").unwrap();
    writeln!(
        w,
        "        d.deserialize_enum(::serde_fix::APPL_VER_ID_DISPATCH, &[], V(::std::marker::PhantomData))\n    }}\n}}"
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// Identifiers

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let",
    "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static", "struct", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
];

/// Plural acronyms like `IDs` would otherwise split as `i_ds`.
fn normalize(name: &str) -> String {
    name.replace("IDs", "Ids")
}

fn snake_ident(name: &str) -> String {
    let s = normalize(name).to_snake_case();
    let s = if s.starts_with(|c: char| c.is_ascii_digit()) { format!("_{s}") } else { s };
    match s.as_str() {
        "self" | "super" | "crate" => format!("{s}_"),
        k if KEYWORDS.contains(&k) => format!("r#{s}"),
        _ => s,
    }
}

/// Enum variants are scoped by their enum: only `Self` is off limits.
fn variant_ident(name: &str) -> String {
    let s = normalize(name).to_upper_camel_case();
    let s = if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) { format!("V{s}") } else { s };
    if s == "Self" { "Self_".to_owned() } else { s }
}

fn type_ident(name: &str) -> String {
    let s = normalize(name).to_upper_camel_case();
    let s = if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) { format!("V{s}") } else { s };
    match s.as_str() {
        "Self" => "Self_".to_owned(),
        // Names generated code relies on.
        "Option" | "Some" | "None" | "Result" | "Ok" | "Err" | "Vec" | "Box" | "String" | "Default" | "From" => {
            format!("{s}_")
        }
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers() {
        assert_eq!(snake_ident("ClOrdID"), "cl_ord_id");
        assert_eq!(snake_ident("NoPartyIDs"), "no_party_ids");
        assert_eq!(snake_ident("SecurityIDSource"), "security_id_source");
        assert_eq!(snake_ident("NoMDEntries"), "no_md_entries");
        assert_eq!(snake_ident("Type"), "r#type");
        assert_eq!(type_ident("BUY_MINUS"), "BuyMinus");
        assert_eq!(type_ident("NoPartyIDs"), "NoPartyIds");
        assert_eq!(type_ident("0"), "V0");
        assert_eq!(type_ident("Option"), "Option_");
        assert_eq!(variant_ident("NONE"), "None");
    }

    fn generate(builder: Builder) -> Result<String, Error> {
        builder.no_rerun_if_changed().generate_string()
    }

    #[test]
    fn standard_specs_equal_their_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("specs");
        let generate = |spec: Spec| Builder::new().spec(spec).no_rerun_if_changed().generate_string().unwrap();
        for (standard, file) in [(Standard::Fix40, "FIX40.xml"), (Standard::Fix44, "FIX44.xml")] {
            assert_eq!(generate(standard.into()), generate(dir.join(file).into()), "{file}");
        }
        let fixt = |transport: Spec, app: Spec| {
            Builder::new()
                .transport(transport)
                .application("app", "9", [app])
                .no_rerun_if_changed()
                .generate_string()
                .unwrap()
        };
        assert_eq!(
            fixt(Standard::Fixt11.into(), Standard::Fix50Sp2.into()),
            fixt(dir.join("FIXT11.xml").into(), dir.join("FIX50SP2.xml").into())
        );
    }

    #[test]
    fn every_standard_spec_generates() {
        for s in [Standard::Fix40, Standard::Fix41, Standard::Fix42, Standard::Fix43, Standard::Fix44] {
            let code = generate(Builder::new().spec(s)).unwrap();
            assert!(code.contains("pub enum Message<'a>"), "{s:?}");
        }
        let code = generate(
            Builder::new()
                .transport(Standard::Fixt11)
                .standard_application("fix50", Standard::Fix50)
                .standard_application("fix50sp1", Standard::Fix50Sp1)
                .standard_application("fix50sp2", Standard::Fix50Sp2),
        )
        .unwrap();
        for needle in [
            "pub mod session {",
            "pub mod fix50 {",
            "Fix50sp2(fix50sp2::Message<'a>)",
            "pub const APPL_VER_ID: &str = \"9\";",
        ] {
            assert!(code.contains(needle), "{needle}");
        }
    }

    #[test]
    fn legacy_types_are_normalized() {
        let dict = Dict::load_all(&[Standard::Fix40.into()]).unwrap();
        assert_eq!(dict.begin_string, "FIX.4.0");
        assert_eq!(dict.fields["SenderCompID"].ty, "STRING");
        assert_eq!(dict.fields["ExecInst"].ty, "MULTIPLEVALUESTRING");
        assert_eq!(dict.fields["Side"].ty, "CHAR", "CHAR with values stays a CHAR enum");
        let dict = Dict::load_all(&[Standard::Fix42.into()]).unwrap();
        assert_eq!(dict.fields["SenderCompID"].ty, "STRING");
        assert_eq!(dict.fields["MsgDirection"].ty, "CHAR");
    }

    #[test]
    fn overlay_merges() {
        let base = Dict::parse(
            "<fix type='FIX' major='4' minor='4'><header/><trailer/><messages>\
             <message name='M' msgtype='U1' msgcat='app'><field name='A' required='Y'/></message></messages>\
             <components><component name='C'><field name='A' required='N'/></component></components>\
             <fields><field number='5001' name='A' type='STRING'/></fields></fix>",
        )
        .unwrap();
        let overlay = Dict::parse(
            "<fix type='FIX' major='4' minor='4'><messages>\
             <message name='M' msgtype='U1' msgcat='app'><field name='B' required='N'/></message>\
             <message name='N' msgtype='U2' msgcat='app'><component name='C' required='Y'/></message></messages>\
             <components><component name='C'><field name='B' required='N'/></component></components>\
             <fields><field number='5002' name='B' type='INT'/><field number='5001' name='A' type='CHAR'/></fields></fix>",
        )
        .unwrap();
        let mut dict = base;
        dict.merge(overlay);
        assert_eq!(dict.messages.len(), 2);
        assert_eq!(dict.messages[0].elems.len(), 2, "existing message extended");
        assert_eq!(dict.components["C"].len(), 2, "existing component extended");
        assert_eq!(dict.fields["A"].ty, "CHAR", "fields replaced by name");
    }

    #[test]
    fn duplicate_tags_keep_the_component() {
        // A field listed next to a component that has it too: the component keeps it.
        let dir = std::env::temp_dir().join(format!("fix_codegen_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dup.xml");
        std::fs::write(
            &path,
            "<fix type='FIX' major='4' minor='4'><header><field name='MsgSeqNum' required='Y'/></header><trailer/><messages>\
             <message name='M' msgtype='U1' msgcat='app'><field name='A' required='N'/><component name='C' required='N'/></message></messages>\
             <components><component name='C'><field name='A' required='Y'/><field name='B' required='N'/></component></components>\
             <fields><field number='34' name='MsgSeqNum' type='SEQNUM'/><field number='5001' name='A' type='STRING'/><field number='5002' name='B' type='INT'/></fields></fix>",
        )
        .unwrap();
        let code = generate(Builder::new().spec(path.as_path())).unwrap();
        let m = &code[code.find("pub struct M<'a> {").unwrap()..];
        let m = &m[..m.find("\n}").unwrap()];
        assert!(!m.contains("pub a:"), "{m}");
        assert!(m.contains("pub c: Option<super::components::C<'a>>"), "{m}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn errors() {
        let e = generate(Builder::new().spec(Standard::Fix44).messages(["ZZ"])).unwrap_err();
        assert!(e.to_string().contains("message \"ZZ\" is not in the spec"), "{e}");
        let e = generate(Builder::new()).unwrap_err();
        assert!(e.to_string().contains("no spec given"), "{e}");
        let e = generate(Builder::new().spec(Standard::Fix44).transport(Standard::Fixt11)).unwrap_err();
        assert!(e.to_string().contains("in FIXT mode"), "{e}");
        let e = generate(Builder::new().spec("/nonexistent/spec.xml")).unwrap_err();
        assert!(e.to_string().contains("/nonexistent/spec.xml"), "{e}");
        let e = Dict::parse(
            "<fix><messages><message name='M' msgtype='U1'><field name='X' required='Y'/></message></messages></fix>",
        )
        .map(|d| {
            let options =
                Options { reject_unknown: true, open_enums: false, open_enum_fields: BTreeSet::new(), filter: None };
            let unit =
                Unit { dict: &d, fallback: None, header: HeaderSource::Own, base_depth: 0, messages_filter: None };
            Generator::new(unit, &options).unwrap().run().map(|_| ())
        })
        .unwrap()
        .unwrap_err();
        assert!(e.to_string().contains("field X is used but not defined"), "{e}");
    }
}
