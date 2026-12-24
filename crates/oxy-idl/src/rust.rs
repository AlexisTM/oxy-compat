// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Rust code generation for the web service: enums with VirtualBox values
//! and names, result codes, `wsmap="struct"` structs, one trait per web
//! interface with E_NOTIMPL defaults, SOAP glue per operation and the
//! sorted dispatch table.
//!
//! The emitted code expects a runtime module (see [`RustOptions::rt`])
//! providing `Ctx`, `Reader`, `Writer`, `Fault`, `ApiError`, `ApiResult`,
//! `ObjArc`, `SoapValue`, `Identity` and `hardcoded`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use crate::model::*;

#[derive(Debug, Clone)]
pub struct RustOptions {
    /// Path of the runtime module, e.g. `crate::rt`.
    pub rt: String,
    /// Path of the module the generated file is included in, relative to
    /// `$crate`, e.g. `api` (used by the `vbox_object!` macro).
    pub api_module: String,
}

impl Default for RustOptions {
    fn default() -> Self {
        RustOptions { rt: "crate::rt".into(), api_module: "api".into() }
    }
}

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
    "super", "trait", "true", "type", "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen", "ctx", "value_", "r", "w", "this", "o",
];

/// camelCase to snake_case, acronym aware: `getAPIVersion` -> `get_api_version`.
pub fn snake(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 4);
    for (i, &c) in cs.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let prev = if i > 0 { Some(cs[i - 1]) } else { None };
            let next = cs.get(i + 1).copied();
            let boundary = match prev {
                Some(p) if p.is_ascii_lowercase() => true,
                Some(p) if p.is_ascii_uppercase() || p.is_ascii_digit() => next.is_some_and(|n| n.is_ascii_lowercase()),
                _ => false,
            };
            if boundary && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn ident(s: String) -> String {
    if KEYWORDS.contains(&s.as_str()) { format!("{s}_") } else { s }
}

fn variant_ident(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    if KEYWORDS.contains(&s.as_str()) || s == "Self" {
        s.push('_');
    }
    s
}

/// (wire name, rust ident, xidl type, safearray).
type InArg = (String, String, String, bool);
/// (wire name, xidl type, safearray).
type OutArg = (String, String, bool);

/// Kind of a value on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ty {
    Prim(&'static str),
    Enum(String),
    Struct(String),
    Obj,
}

struct Gen<'a> {
    idl: &'a Idl,
    opts: &'a RustOptions,
    out: String,
    /// Trait method names per (interface, soap method name).
    names: HashMap<(String, String), String>,
}

impl<'a> Gen<'a> {
    fn ty(&self, t: &str) -> Ty {
        let p = match t {
            "wstring" | "uuid" => "String",
            "boolean" => "bool",
            "octet" => "u8",
            "short" => "i16",
            "unsigned short" => "u16",
            "long" => "i32",
            "unsigned long" => "u32",
            "long long" => "i64",
            "unsigned long long" => "u64",
            "double" => "f64",
            "float" => "f32",
            "result" => "u32",
            "$unknown" => return Ty::Obj,
            _ => "",
        };
        if !p.is_empty() {
            return Ty::Prim(p);
        }
        if self.idl.enumeration(t).is_some() {
            return Ty::Enum(t.to_string());
        }
        match self.idl.interface(t).map(|i| i.wsmap) {
            Some(WsMap::Struct) => Ty::Struct(t.to_string()),
            Some(_) => Ty::Obj,
            None => panic!("unknown xidl type '{t}'"),
        }
    }

    fn rust_ty(&self, t: &str, safearray: bool) -> String {
        let base = match self.ty(t) {
            Ty::Prim(p) => p.to_string(),
            Ty::Enum(e) | Ty::Struct(e) => e,
            Ty::Obj => "Option<ObjArc>".into(),
        };
        if safearray { format!("Vec<{base}>") } else { base }
    }

    fn w(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn header(&mut self) {
        let rt = &self.opts.rt;
        let _ = writeln!(
            self.out,
            "// Generated by oxy-idl from VirtualBox.xidl. Do not edit.\n\
             #[allow(unused_imports)]\n\
             use {rt}::{{ApiError, ApiResult, Ctx, Fault, Identity, ObjArc, Reader, SoapValue, Writer}};\n"
        );
        let _ = writeln!(
            self.out,
            "pub const LIBRARY_UUID: &str = {:?};\npub const LIBRARY_VERSION: &str = {:?};\n",
            self.idl.library_uuid, self.idl.library_version
        );
    }

    fn result_codes(&mut self) {
        self.w("/// VirtualBox result codes (`<result>` elements of the xidl).");
        self.w("pub mod result_codes {");
        for r in &self.idl.results {
            let _ = writeln!(self.out, "    pub const {}: u32 = {:#010X};", r.name, r.value);
        }
        self.w("    pub const ALL: &[(&str, u32)] = &[");
        for r in &self.idl.results {
            let _ = writeln!(self.out, "        ({:?}, {}),", r.name, r.name);
        }
        self.w("    ];\n}\n");
    }

    fn enums(&mut self) {
        for e in &self.idl.enums {
            let vs: Vec<(String, &EnumConst)> = e.consts.iter().map(|c| (variant_ident(&c.name), c)).collect();
            let _ = writeln!(self.out, "/// `{}` (uuid {}).", e.name, e.uuid);
            self.w("#[allow(non_camel_case_types)]");
            self.w("#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]");
            let _ = writeln!(self.out, "pub enum {} {{", e.name);
            for (v, c) in &vs {
                let _ = writeln!(self.out, "    /// {} = {}{}", c.name, c.value_text, if c.suppressed { " (not on the wire)" } else { "" });
                let _ = writeln!(self.out, "    {v},");
            }
            self.w("}\n");
            let n = &e.name;
            let _ = writeln!(self.out, "impl {n} {{");
            let _ = writeln!(self.out, "    pub const ALL: &'static [{n}] = &[{}];", vs.iter().map(|(v, _)| format!("{n}::{v}")).collect::<Vec<_>>().join(", "));
            self.w("    pub fn name(self) -> &'static str {\n        match self {");
            for (v, c) in &vs {
                let _ = writeln!(self.out, "            {n}::{v} => {:?},", c.name);
            }
            self.w("        }\n    }\n");
            self.w("    pub fn value(self) -> i64 {\n        match self {");
            for (v, c) in &vs {
                let _ = writeln!(self.out, "            {n}::{v} => {},", c.value);
            }
            self.w("        }\n    }\n");
            self.w("    pub fn from_name(s: &str) -> Option<Self> {\n        match s {");
            for (v, c) in &vs {
                let _ = writeln!(self.out, "            {:?} => Some({n}::{v}),", c.name);
            }
            self.w("            _ => None,\n        }\n    }\n");
            self.w("    /// First constant with this value that is not suppressed on the wire.");
            self.w("    pub fn from_value(v: i64) -> Option<Self> {");
            self.w("        Self::ALL.iter().copied().find(|x| x.value() == v && !x.is_suppressed())\n    }\n");
            self.w("    pub fn is_suppressed(self) -> bool {");
            let sup: Vec<String> = vs.iter().filter(|(_, c)| c.suppressed).map(|(v, _)| format!("{n}::{v}")).collect();
            if sup.is_empty() {
                self.w("        false");
            } else {
                let _ = writeln!(self.out, "        matches!(self, {})", sup.join(" | "));
            }
            self.w("    }\n}\n");
            if let Some((v, _)) = vs.first() {
                let _ = writeln!(self.out, "impl Default for {n} {{\n    fn default() -> Self {{\n        {n}::{v}\n    }}\n}}\n");
            }
            let _ = writeln!(
                self.out,
                "impl {rt}::ApiEnum for {n} {{\n    fn all() -> &'static [Self] {{\n        Self::ALL\n    }}\n    fn api_name(self) -> &'static str {{\n        self.name()\n    }}\n}}\n",
                rt = self.opts.rt
            );
            let _ = writeln!(
                self.out,
                "impl SoapValue for {n} {{\n    fn read(_ctx: &Ctx, text: Option<roxmltree::Node<'_, '_>>) -> Result<Self, Fault> {{\n        let t = {rt}::node_text(text);\n        {n}::from_name(t.trim()).ok_or_else(|| Fault::client(format!(\"invalid {n} value '{{t}}'\")))\n    }}\n    fn write(&self, _ctx: &Ctx, w: &mut Writer, name: &str) {{\n        w.leaf(name, self.name());\n    }}\n}}\n",
                rt = self.opts.rt
            );
        }
    }

    fn structs(&mut self) {
        let idl = self.idl;
        for i in idl.interfaces.iter().filter(|i| i.wsmap == WsMap::Struct) {
            let _ = writeln!(self.out, "/// `{}`, passed by value (wsmap=\"struct\").", i.name);
            self.w("#[derive(Clone, Default)]");
            let _ = writeln!(self.out, "pub struct {} {{", i.name);
            for a in &i.attributes {
                let t = self.rust_ty(&a.ty, a.safearray);
                let _ = writeln!(self.out, "    pub {}: {t},", ident(snake(&a.name)));
            }
            self.w("}\n");
            let _ = writeln!(self.out, "impl SoapValue for {} {{", i.name);
            self.w("    fn read(ctx: &Ctx, node: Option<roxmltree::Node<'_, '_>>) -> Result<Self, Fault> {");
            let _ = writeln!(self.out, "        let mut v = {}::default();", i.name);
            self.w("        let Some(node) = node else { return Ok(v) };");
            for a in &i.attributes {
                let f = ident(snake(&a.name));
                let rt = &self.opts.rt;
                if a.safearray && a.ty == "octet" {
                    let _ = writeln!(self.out, "        v.{f} = {rt}::read_bytes({rt}::child(node, {:?}))?;", a.name);
                } else if a.safearray {
                    let _ = writeln!(self.out, "        v.{f} = {rt}::read_vec(ctx, node, {:?})?;", a.name);
                } else {
                    let _ = writeln!(self.out, "        v.{f} = SoapValue::read(ctx, {rt}::child(node, {:?}))?;", a.name);
                }
            }
            self.w("        Ok(v)\n    }");
            self.w("    fn write(&self, ctx: &Ctx, w: &mut Writer, name: &str) {");
            self.w("        w.start(name);");
            for a in &i.attributes {
                let f = ident(snake(&a.name));
                if a.safearray && a.ty == "octet" {
                    let _ = writeln!(self.out, "        w.bytes({:?}, &self.{f});", a.name);
                } else if a.safearray {
                    let _ = writeln!(self.out, "        w.vec(ctx, {:?}, &self.{f});", a.name);
                } else {
                    let _ = writeln!(self.out, "        self.{f}.write(ctx, w, {:?});", a.name);
                }
            }
            self.w("        w.end(name);\n    }\n}\n");
        }
    }

    fn assign_names(&mut self) {
        let idl = self.idl;
        let mut order: Vec<&Interface> = idl.interfaces.iter().filter(|i| i.is_web_mapped()).collect();
        order.sort_by_key(|i| idl.ancestry(&i.name).len());
        for i in order {
            let mut used: HashSet<String> = HashSet::new();
            for anc in idl.ancestry(&i.name).into_iter().skip(1) {
                for op in idl.operations().into_iter().filter(|o| o.interface.name == anc.name) {
                    if let Some(n) = self.names.get(&(anc.name.clone(), op.method_name())) {
                        used.insert(n.clone());
                    }
                }
            }
            for op in idl.operations().into_iter().filter(|o| o.interface.name == i.name) {
                let mut n = ident(snake(&op.method_name()));
                if used.contains(&n) {
                    n = format!("{n}_{}", snake(&i.name).trim_start_matches("i_"));
                }
                assert!(used.insert(n.clone()), "duplicate trait method {n} in {}", i.name);
                self.names.insert((i.name.clone(), op.method_name()), n);
            }
        }
    }

    fn trait_name(&self, i: &Interface) -> String {
        i.name.clone()
    }

    fn as_fn(&self, i: &Interface) -> String {
        format!("as_{}", i.name.to_ascii_lowercase())
    }

    /// `(inputs, outputs)` of an operation.
    fn signature(&self, op: &Operation<'_>) -> (Vec<InArg>, Vec<OutArg>) {
        match op.kind {
            OpKind::Getter(a) => (vec![], vec![("returnval".into(), a.ty.clone(), a.safearray)]),
            OpKind::Setter(a) => (vec![(a.name.clone(), ident(snake(&a.name)), a.ty.clone(), a.safearray)], vec![]),
            OpKind::Method(m) => {
                let ins = m
                    .params
                    .iter()
                    .filter(|p| p.dir == Dir::In)
                    .map(|p| (p.name.clone(), ident(snake(&p.name)), p.ty.clone(), p.safearray))
                    .collect();
                let outs = m
                    .params
                    .iter()
                    .filter(|p| p.dir != Dir::In)
                    .map(|p| (if p.dir == Dir::Return { "returnval".to_string() } else { p.name.clone() }, p.ty.clone(), p.safearray))
                    .collect();
                (ins, outs)
            }
        }
    }

    fn ret_ty(&self, outs: &[(String, String, bool)]) -> String {
        match outs.len() {
            0 => "()".into(),
            1 => self.rust_ty(&outs[0].1, outs[0].2),
            _ => format!("({})", outs.iter().map(|o| self.rust_ty(&o.1, o.2)).collect::<Vec<_>>().join(", ")),
        }
    }

    fn traits(&mut self) {
        let idl = self.idl;
        let ops = idl.operations();
        for i in idl.interfaces.iter().filter(|i| i.is_web_mapped()) {
            let sup = match idl.interface(&i.extends) {
                Some(b) if b.is_web_mapped() => self.trait_name(b),
                _ => "Send + Sync".into(),
            };
            let _ = writeln!(self.out, "/// `{}` (uuid {}, wsmap=\"{}\").", i.name, i.uuid, i.wsmap.as_str());
            self.w("#[allow(unused_variables, clippy::too_many_arguments, clippy::type_complexity)]");
            let _ = writeln!(self.out, "pub trait {}: {sup} {{", self.trait_name(i));
            for op in ops.iter().filter(|o| o.interface.name == i.name) {
                let mname = op.method_name();
                let fname = &self.names[&(i.name.clone(), mname.clone())];
                let (ins, outs) = self.signature(op);
                let mut args = String::new();
                for (_, id, t, sa) in &ins {
                    let _ = write!(args, ", {id}: {}", self.rust_ty(t, *sa));
                }
                let ret = self.ret_ty(&outs);
                let _ = writeln!(self.out, "    /// `{}::{mname}`.", i.name);
                let _ = writeln!(
                    self.out,
                    "    fn {fname}(&self, ctx: &Ctx{args}) -> ApiResult<{ret}> {{\n        Err(ApiError::not_impl({:?}, {:?}))\n    }}",
                    i.name, mname
                );
            }
            self.w("}\n");
        }
    }

    fn object_trait(&mut self) {
        self.w("/// A managed object reachable through the web service.");
        self.w("pub trait VboxObject: Identity + Send + Sync + 'static {");
        self.w("    /// Most derived interface, as `IManagedObjectRef::getInterfaceName` reports it.");
        self.w("    fn interface_name(&self) -> &'static str;");
        self.w("    fn as_any(&self) -> &dyn std::any::Any;");
        for i in self.idl.interfaces.iter().filter(|i| i.is_web_mapped()) {
            let _ = writeln!(self.out, "    fn {}(&self) -> Option<&dyn {}> {{\n        None\n    }}", self.as_fn(i), self.trait_name(i));
        }
        self.w("}\n");
        self.w("/// `vbox_object!(Type => IInterface)` implements `VboxObject` for a type");
        self.w("/// implementing `IInterface` and, through supertraits, its bases.");
        self.w("#[allow(unused_macros)]");
        self.w("macro_rules! vbox_object {");
        let m = &self.opts.api_module;
        for i in self.idl.interfaces.iter().filter(|i| i.is_web_mapped()) {
            let _ = writeln!(self.out, "    ($t:ty => {}) => {{", i.name);
            let _ = writeln!(self.out, "        impl $crate::{m}::VboxObject for $t {{");
            let _ = writeln!(self.out, "            fn interface_name(&self) -> &'static str {{\n                {:?}\n            }}", i.name);
            self.w("            fn as_any(&self) -> &dyn std::any::Any {\n                self\n            }");
            for a in self.idl.ancestry(&i.name).into_iter().filter(|a| a.is_web_mapped()) {
                let _ = writeln!(
                    self.out,
                    "            fn {}(&self) -> Option<&dyn $crate::{m}::{}> {{\n                Some(self)\n            }}",
                    self.as_fn(a),
                    self.trait_name(a)
                );
            }
            self.w("        }\n    };");
        }
        self.w("}\n#[allow(unused_imports)]\npub(crate) use vbox_object;\n");
    }

    fn interface_table(&mut self) {
        self.w("#[derive(Debug, Clone, Copy)]");
        self.w("pub struct InterfaceInfo {\n    pub name: &'static str,\n    pub uuid: &'static str,\n    pub extends: &'static str,\n    pub wsmap: &'static str,\n    pub hardcoded: bool,\n}\n");
        self.w("/// Every interface of the xidl (web view), sorted by name.");
        self.w("pub static INTERFACES: &[InterfaceInfo] = &[");
        let mut v: Vec<&Interface> = self.idl.interfaces.iter().collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        for i in v {
            let _ = writeln!(
                self.out,
                "    InterfaceInfo {{ name: {:?}, uuid: {:?}, extends: {:?}, wsmap: {:?}, hardcoded: {} }},",
                i.name,
                i.uuid,
                i.extends,
                i.wsmap.as_str(),
                i.hardcoded
            );
        }
        self.w("];\n");
        self.w("pub fn interface_info(name: &str) -> Option<&'static InterfaceInfo> {");
        self.w("    INTERFACES.binary_search_by(|i| i.name.cmp(name)).ok().map(|i| &INTERFACES[i])\n}\n");
    }

    fn glue(&mut self) {
        let idl = self.idl;
        let rt = self.opts.rt.clone();
        let ops = idl.operations();
        let mut table: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (n, op) in ops.iter().enumerate() {
            let i = op.interface;
            let soap = op.soap_name();
            let f = format!("op_{n}");
            table.insert(soap.clone(), (i.name.clone(), f.clone()));
            let _ = writeln!(self.out, "/// `{soap}`.");
            let _ = writeln!(self.out, "fn {f}(ctx: &Ctx, r: &Reader<'_, '_>, w: &mut Writer) -> Result<(), Fault> {{");
            if i.hardcoded {
                let _ = writeln!(self.out, "    {rt}::hardcoded(ctx, {soap:?}, r, w)\n}}\n");
                continue;
            }
            match i.wsmap {
                WsMap::Global => {
                    let _ = writeln!(self.out, "    let this = ctx.global_object({:?})?;", i.name);
                }
                _ => self.w("    let this = r.this(ctx)?;"),
            }
            let _ = writeln!(self.out, "    let o = this.{}().ok_or_else(|| r.unsupported())?;", self.as_fn(i));
            let (ins, outs) = self.signature(op);
            let mut call = String::new();
            for (wire, id, t, sa) in &ins {
                let rty = self.rust_ty(t, *sa);
                if *sa && t == "octet" {
                    let _ = writeln!(self.out, "    let a_{id}: Vec<u8> = r.bytes({wire:?})?;");
                } else if *sa {
                    let _ = writeln!(self.out, "    let a_{id}: {rty} = r.arg_vec(ctx, {wire:?})?;");
                } else {
                    let _ = writeln!(self.out, "    let a_{id}: {rty} = r.arg(ctx, {wire:?})?;");
                }
                let _ = write!(call, ", a_{id}");
            }
            let fname = &self.names[&(i.name.clone(), op.method_name())];
            let pat = match outs.len() {
                0 => "()".to_string(),
                1 => "v0".to_string(),
                n => format!("({})", (0..n).map(|k| format!("v{k}")).collect::<Vec<_>>().join(", ")),
            };
            let _ = writeln!(
                self.out,
                "    let {pat} = o.{fname}(ctx{call}).map_err(|e| r.runtime(ctx, {:?}, e))?;",
                i.name
            );
            for (k, (wire, t, sa)) in outs.iter().enumerate() {
                if *sa && t == "octet" {
                    let _ = writeln!(self.out, "    w.bytes({wire:?}, &v{k});");
                } else if *sa {
                    let _ = writeln!(self.out, "    w.vec(ctx, {wire:?}, &v{k});");
                } else {
                    let _ = writeln!(self.out, "    v{k}.write(ctx, w, {wire:?});");
                }
            }
            self.w("    Ok(())\n}\n");
        }
        self.w("pub type OpFn = fn(&Ctx, &Reader<'_, '_>, &mut Writer) -> Result<(), Fault>;\n");
        self.w("#[derive(Clone, Copy)]");
        self.w("pub struct OpInfo {\n    /// SOAP element name, `IMachine_getName`.\n    pub name: &'static str,\n    pub interface: &'static str,\n    pub func: OpFn,\n}\n");
        self.w("/// Every web-mapped operation, sorted by name.");
        self.w("pub static OPS: &[OpInfo] = &[");
        for (name, (iface, f)) in &table {
            let _ = writeln!(self.out, "    OpInfo {{ name: {name:?}, interface: {iface:?}, func: {f} }},");
        }
        self.w("];\n");
        self.w("pub fn find_op(name: &str) -> Option<&'static OpInfo> {");
        self.w("    OPS.binary_search_by(|o| o.name.cmp(name)).ok().map(|i| &OPS[i])\n}");
    }
}

/// The complete generated module.
pub fn generate(idl: &Idl, opts: &RustOptions) -> String {
    let mut g = Gen { idl, opts, out: String::with_capacity(8 << 20), names: HashMap::new() };
    g.assign_names();
    g.header();
    g.result_codes();
    g.enums();
    g.structs();
    g.object_trait();
    g.traits();
    g.interface_table();
    g.glue();
    g.out
}

/// Trait method name chosen for an operation (`IMachine`, `getName`).
pub fn method_names(idl: &Idl) -> HashMap<(String, String), String> {
    let opts = RustOptions::default();
    let mut g = Gen { idl, opts: &opts, out: String::new(), names: HashMap::new() };
    g.assign_names();
    g.names
}
