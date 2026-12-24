// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! A faithful port of IPRT's RTGetOpt option scanner, which is what gives
//! VBoxManage its option syntax: `--opt value`, `--opt=value`, `--opt:value`,
//! `-o value`, `-ovalue`, compressed short flags, indexed options such as
//! `--nic1`, unicode dashes, `--` and the implicit `--help`/`--version`.

use crate::values::{self, Ipv4, Ipv4Cidr, Mac, NumStatus, Uuid};

/// Value type an option takes (RTGETOPT_REQ_XXX).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Req {
    Nothing,
    String,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    Ipv4Addr,
    Ipv4Cidr,
    MacAddr,
    Uuid,
    BoolOnOff,
    Bool,
    U32Pair,
    U64Pair,
    U32OptionalPair,
    U64OptionalPair,
}

/// RTGETOPT_FLAG_HEX.
pub const F_HEX: u32 = 1 << 16;
/// RTGETOPT_FLAG_OCT.
pub const F_OCT: u32 = 1 << 17;
/// RTGETOPT_FLAG_DEC.
pub const F_DEC: u32 = 1 << 18;
/// RTGETOPT_FLAG_INDEX.
pub const F_INDEX: u32 = 1 << 19;
/// RTGETOPT_FLAG_INDEX_DEF_0.
pub const F_INDEX_DEF_0: u32 = 1 << 20;
/// RTGETOPT_FLAG_INDEX_DEF_1.
pub const F_INDEX_DEF_1: u32 = 1 << 21;
const F_INDEX_DEF_MASK: u32 = F_INDEX_DEF_0 | F_INDEX_DEF_1;
/// RTGETOPT_FLAG_INDEX_DEF_DASH.
pub const F_INDEX_DEF_DASH: u32 = 1 << 22;
/// RTGETOPT_FLAG_ICASE.
pub const F_ICASE: u32 = 1 << 23;

/// RTGETOPTINIT_FLAGS_OPTS_FIRST.
pub const INIT_OPTS_FIRST: u32 = 1;
/// RTGETOPTINIT_FLAGS_NO_STD_OPTS.
pub const INIT_NO_STD_OPTS: u32 = 2;

/// Option ids of the implicit standard options.
pub const ID_HELP: i32 = 'h' as i32;
pub const ID_VERSION: i32 = 'V' as i32;

/// One option definition (RTGETOPTDEF). `id` is the short option character or
/// any positive number for long-only options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptDef {
    pub long: &'static str,
    pub id: i32,
    pub req: Req,
    pub flags: u32,
}

impl OptDef {
    pub const fn new(long: &'static str, id: i32, req: Req) -> OptDef {
        OptDef { long, id, req, flags: 0 }
    }

    pub const fn with_flags(long: &'static str, id: i32, req: Req, flags: u32) -> OptDef {
        OptDef { long, id, req, flags }
    }
}

/// Shorthand for building option tables.
pub const fn opt(long: &'static str, id: i32, req: Req) -> OptDef {
    OptDef::new(long, id, req)
}

/// Shorthand for building option tables with flags.
pub const fn optf(long: &'static str, id: i32, req: Req, flags: u32) -> OptDef {
    OptDef::with_flags(long, id, req, flags)
}

/// Converts a short option character to an option id.
pub const fn ch(c: char) -> i32 {
    c as i32
}

const STD_OPTIONS: [OptDef; 4] = [
    opt("--help", ID_HELP, Req::Nothing),
    opt("-help", ID_HELP, Req::Nothing),
    opt("--version", ID_VERSION, Req::Nothing),
    opt("-version", ID_VERSION, Req::Nothing),
];

/// A converted option value (RTGETOPTUNION).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Str(String),
    U64(u64),
    I64(i64),
    Bool(bool),
    Uuid(Uuid),
    Mac(Mac),
    Ipv4(Ipv4),
    Cidr(Ipv4Cidr),
    PairU64(u64, u64),
}

impl Value {
    pub fn as_str(&self) -> &str {
        match self {
            Value::Str(s) => s,
            _ => "",
        }
    }
    pub fn u64(&self) -> u64 {
        match *self {
            Value::U64(v) => v,
            Value::I64(v) => v as u64,
            _ => 0,
        }
    }
    pub fn u32(&self) -> u32 {
        self.u64() as u32
    }
    pub fn u16(&self) -> u16 {
        self.u64() as u16
    }
    pub fn u8(&self) -> u8 {
        self.u64() as u8
    }
    pub fn i64(&self) -> i64 {
        match *self {
            Value::I64(v) => v,
            Value::U64(v) => v as i64,
            _ => 0,
        }
    }
    pub fn i32(&self) -> i32 {
        self.i64() as i32
    }
    pub fn bool(&self) -> bool {
        matches!(self, Value::Bool(true))
    }
    pub fn uuid(&self) -> Uuid {
        match self {
            Value::Uuid(u) => *u,
            _ => Uuid::NIL,
        }
    }
    pub fn mac(&self) -> Mac {
        match self {
            Value::Mac(m) => *m,
            _ => Mac([0; 6]),
        }
    }
    pub fn ipv4(&self) -> Ipv4 {
        match self {
            Value::Ipv4(a) => *a,
            _ => Ipv4([0; 4]),
        }
    }
    pub fn pair(&self) -> (u64, u64) {
        match *self {
            Value::PairU64(a, b) => (a, b),
            _ => (0, 0),
        }
    }
}

/// A recognised option.
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub id: i32,
    pub value: Value,
    /// The raw value string, when the option takes one.
    pub raw: Option<String>,
    /// The index of an indexed option (`--nic3` gives 3). `None` is UINT32_MAX.
    pub index: Option<u32>,
    pub def: OptDef,
}

/// What RTGetOpt returned.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    Opt(Opt),
    NonOption(String),
    End,
}

/// RTGetOpt failures (the negative VERR_GETOPT_XXX codes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GetOptError {
    /// VERR_GETOPT_UNKNOWN_OPTION. The string is the offending argument, or the
    /// rejected value for `Bool`/`BoolOnOff` options.
    UnknownOption { arg: String, def: Option<OptDef> },
    /// VERR_GETOPT_REQUIRED_ARGUMENT_MISSING.
    RequiredArgumentMissing { def: Option<OptDef> },
    /// VERR_GETOPT_INVALID_ARGUMENT_FORMAT.
    InvalidArgumentFormat { value: String, def: Option<OptDef> },
    /// VERR_GETOPT_INDEX_MISSING.
    IndexMissing { def: Option<OptDef> },
}

impl GetOptError {
    pub fn def(&self) -> Option<OptDef> {
        match self {
            GetOptError::UnknownOption { def, .. }
            | GetOptError::RequiredArgumentMissing { def }
            | GetOptError::InvalidArgumentFormat { def, .. }
            | GetOptError::IndexMissing { def } => *def,
        }
    }

    /// The `%Rrs` short status text of the error code.
    pub fn status_text(&self) -> &'static str {
        match self {
            GetOptError::UnknownOption { .. } => "RTGetOpt: Command line option not recognized.",
            GetOptError::RequiredArgumentMissing { .. } => "RTGetOpt: Command line option needs argument.",
            GetOptError::InvalidArgumentFormat { .. } => "RTGetOpt: Command line option has argument with bad format.",
            GetOptError::IndexMissing { .. } => "RTGetOpt: Command line option needs an index.",
        }
    }
}

const ALL_NON_OPTIONS: usize = usize::MAX;

/// Scanner state (RTGETOPTSTATE).
#[derive(Clone, Debug)]
pub struct GetOpt {
    argv: Vec<String>,
    opts: Vec<OptDef>,
    next: usize,
    next_short: Option<String>,
    non_options: usize,
    flags: u32,
    last_def: Option<OptDef>,
}

fn is_alt_dash(c: char) -> bool {
    matches!(
        c,
        '\u{2011}' | '\u{2010}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}'
    )
}

fn is_dash(c: char) -> bool {
    c == '-' || is_alt_dash(c)
}

/// rtGetOptLongStrEquals. `max` None compares the whole strings, otherwise
/// only that many option bytes. Returns the user string offset after the match.
fn long_eq(user: &str, opt: &str, max: Option<usize>, icase: bool) -> Option<usize> {
    let ob = opt.as_bytes();
    let mut ui = 0usize;
    let mut oi = 0usize;
    let limit = max.unwrap_or(usize::MAX);
    let mut n = 0;
    while n < limit {
        n += 1;
        let c2 = ob.get(oi).copied().unwrap_or(0);
        oi += 1;
        let rest = &user[ui..];
        let Some(c1) = rest.chars().next() else {
            if c2 == 0 {
                ui += 1;
                break;
            }
            return None;
        };
        if c1.is_ascii() && c1 as u8 == c2 {
            ui += 1;
            continue;
        }
        if c2 == b'-' {
            if c1.is_ascii() || !is_alt_dash(c1) {
                return None;
            }
            ui += c1.len_utf8();
        } else if !icase || c2 == 0 {
            return None;
        } else {
            let lc = c1.to_lowercase().next().unwrap_or(c1);
            let uc = c1.to_uppercase().next().unwrap_or(c1);
            if lc != (c2 as char).to_ascii_lowercase() && uc != (c2 as char).to_ascii_uppercase() {
                return None;
            }
            ui += c1.len_utf8();
        }
    }
    Some(ui)
}

fn skip_index_def_dash(arg: &str, cch: usize) -> usize {
    let rest = &arg[cch..];
    let mut it = rest.chars();
    if let Some(c) = it.next()
        && is_dash(c)
        && it.next().is_some_and(|d| d.is_ascii_digit())
    {
        return cch + c.len_utf8();
    }
    cch
}

fn byte_at(s: &str, i: usize) -> u8 {
    s.as_bytes().get(i).copied().unwrap_or(0)
}

fn search_long(arg: &str, opts: &[OptDef], init_flags: u32) -> Option<(OptDef, usize)> {
    for o in opts {
        if o.long.is_empty() {
            continue;
        }
        let icase = o.flags & F_ICASE != 0;
        if o.req != Req::Nothing {
            if let Some(mut cch) = long_eq(arg, o.long, Some(o.long.len()), icase) {
                if o.flags & F_INDEX_DEF_DASH != 0 {
                    cch = skip_index_def_dash(arg, cch);
                }
                let m = cch;
                if o.flags & F_INDEX != 0 {
                    while byte_at(arg, cch).is_ascii_digit() {
                        cch += 1;
                    }
                }
                let c = byte_at(arg, cch);
                if c == 0 || c == b':' || c == b'=' {
                    return Some((*o, m));
                }
            }
        } else if o.flags & F_INDEX != 0 {
            if let Some(mut cch) = long_eq(arg, o.long, Some(o.long.len()), icase) {
                if o.flags & F_INDEX_DEF_DASH != 0 {
                    cch = skip_index_def_dash(arg, cch);
                }
                let m = cch;
                while byte_at(arg, cch).is_ascii_digit() {
                    cch += 1;
                }
                if byte_at(arg, cch) == 0 {
                    return Some((*o, m));
                }
            }
        } else if let Some(m) = long_eq(arg, o.long, None, icase) {
            return Some((*o, m));
        }
    }
    if init_flags & INIT_NO_STD_OPTS == 0 {
        for o in &STD_OPTIONS {
            if let Some(m) = long_eq(arg, o.long, None, false) {
                return Some((*o, m));
            }
        }
    }
    None
}

fn search_short(c: i32, opts: &[OptDef], init_flags: u32) -> Option<OptDef> {
    if let Some(o) = opts.iter().find(|o| o.id == c) {
        return Some(*o);
    }
    if init_flags & INIT_NO_STD_OPTS == 0 {
        if let Some(o) = STD_OPTIONS.iter().find(|o| o.id == c) {
            return Some(*o);
        }
        if c == '?' as i32 {
            return Some(STD_OPTIONS[0]);
        }
    }
    None
}

fn int_value<T>(
    v: &str,
    flags: u32,
    conv: fn(&str, u32) -> values::NumParse<T>,
    wrap: fn(T) -> Value,
) -> Option<Value> {
    let base = if flags & F_HEX != 0 {
        16
    } else if flags & F_DEC != 0 {
        10
    } else if flags & F_OCT != 0 {
        8
    } else {
        0
    };
    if base != 0 {
        return values::full(conv(v, base)).map(wrap);
    }
    if let Some(x) = values::full(conv(v, 10)) {
        return Some(wrap(x));
    }
    let b = v.as_bytes();
    if b.len() > 2 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X') && b[2].is_ascii_hexdigit() {
        return values::full(conv(v, 16)).map(wrap);
    }
    None
}

const BOOL_KEYWORDS: [(bool, &str, &str, &str); 10] = [
    (true, "true", "TRUE", "+--+"),
    (true, "yes", "YES", "+-+"),
    (true, "enabled", "ENABLED", "++---++"),
    (true, "on", "ON", "-+"),
    (true, "1", "1", "+"),
    (false, "false", "FALSE", "+---+"),
    (false, "no", "NO", "++"),
    (false, "disabled", "DISABLED", "+-+---++"),
    (false, "off", "OFF", "--+"),
    (false, "0", "0", "+"),
];

fn pair_value(v: &str, flags: u32, optional: bool, max: u64) -> Option<Value> {
    let base_for = |s: &str| {
        let b = s.as_bytes();
        let hex_prefix = b.len() > 2 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X') && b[2].is_ascii_hexdigit();
        if hex_prefix || flags & F_HEX != 0 {
            16
        } else if flags & F_OCT != 0 {
            8
        } else {
            10
        }
    };
    let conv = |s: &str, base: u32| {
        let p = values::str_to_u64_ex(s, base);
        let mut st = p.status;
        if st.is_success() && st != NumStatus::NegativeUnsigned && p.value > max {
            st = NumStatus::TooBig;
        }
        (p.value, st, p.consumed)
    };
    let (v1, st, used) = conv(v, base_for(v));
    if !matches!(st, NumStatus::Ok | NumStatus::TrailingChars | NumStatus::TrailingSpaces) {
        return None;
    }
    let after_num = &v[used..];
    let mut rest = after_num.trim_start_matches([' ', '\t']);
    if let Some(r) = rest.strip_prefix([':', '/', '|']) {
        rest = r.trim_start_matches([' ', '\t']);
    }
    let v2 = if rest.len() != after_num.len() {
        let (x, st2, _) = conv(rest, base_for(rest));
        if st2 != NumStatus::Ok {
            return None;
        }
        x
    } else if optional {
        max
    } else {
        return None;
    };
    Some(Value::PairU64(v1, v2))
}

/// rtGetOptProcessValue.
pub fn process_value(req: Req, flags: u32, v: &str, def: Option<OptDef>) -> Result<Value, GetOptError> {
    let bad = || GetOptError::InvalidArgumentFormat { value: v.to_string(), def };
    let r = match req {
        Req::Nothing => Some(Value::None),
        Req::String => Some(Value::Str(v.to_string())),
        Req::Bool => {
            for (val, lower, upper, markers) in BOOL_KEYWORDS {
                let (lb, ub, mb, vb) = (lower.as_bytes(), upper.as_bytes(), markers.as_bytes(), v.as_bytes());
                let mut off = 0;
                loop {
                    if off == vb.len() {
                        if off > 0 && mb.get(off - 1) == Some(&b'+') {
                            return Ok(Value::Bool(val));
                        }
                        break;
                    }
                    let c = vb[off];
                    if lb.get(off) != Some(&c) && ub.get(off) != Some(&c) {
                        break;
                    }
                    off += 1;
                }
            }
            return Err(GetOptError::UnknownOption { arg: v.to_string(), def });
        }
        Req::BoolOnOff => {
            if v.eq_ignore_ascii_case("on") {
                Some(Value::Bool(true))
            } else if v.eq_ignore_ascii_case("off") {
                Some(Value::Bool(false))
            } else {
                return Err(GetOptError::UnknownOption { arg: v.to_string(), def });
            }
        }
        Req::I8 => int_value(v, flags, values::str_to_i8_ex, |x| Value::I64(x as i64)),
        Req::I16 => int_value(v, flags, values::str_to_i16_ex, |x| Value::I64(x as i64)),
        Req::I32 => int_value(v, flags, values::str_to_i32_ex, |x| Value::I64(x as i64)),
        Req::I64 => int_value(v, flags, values::str_to_i64_ex, Value::I64),
        Req::U8 => int_value(v, flags, values::str_to_u8_ex, |x| Value::U64(x as u64)),
        Req::U16 => int_value(v, flags, values::str_to_u16_ex, |x| Value::U64(x as u64)),
        Req::U32 => int_value(v, flags, values::str_to_u32_ex, |x| Value::U64(x as u64)),
        Req::U64 => int_value(v, flags, values::str_to_u64_ex, Value::U64),
        Req::Ipv4Addr => Ipv4::parse(v).map(Value::Ipv4),
        Req::Ipv4Cidr => Ipv4Cidr::parse(v).map(Value::Cidr),
        Req::MacAddr => Mac::parse(v).map(Value::Mac),
        Req::Uuid => Uuid::parse(v).map(Value::Uuid),
        Req::U32Pair => pair_value(v, flags, false, u32::MAX as u64),
        Req::U32OptionalPair => pair_value(v, flags, true, u32::MAX as u64),
        Req::U64Pair => pair_value(v, flags, false, u64::MAX),
        Req::U64OptionalPair => pair_value(v, flags, true, u64::MAX),
    };
    r.ok_or_else(bad)
}

impl GetOpt {
    /// RTGetOptInit. `args` is the full argument vector the handler got and
    /// scanning starts at `first`.
    pub fn new(args: &[String], opts: &[OptDef], first: usize, init_flags: u32) -> GetOpt {
        GetOpt {
            argv: args.to_vec(),
            opts: opts.to_vec(),
            next: first,
            next_short: None,
            non_options: 0,
            flags: init_flags,
            last_def: None,
        }
    }

    /// The definition of the option returned last (RTGETOPTSTATE::pDef).
    pub fn last_def(&self) -> Option<OptDef> {
        self.last_def
    }

    /// The (possibly permuted) argument vector.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// RTGETOPTSTATE::iNext.
    pub fn next_index(&self) -> usize {
        self.next
    }

    /// Moves the scan position, as handlers that manipulate `iNext` do.
    pub fn set_next_index(&mut self, i: usize) {
        self.next = i;
    }

    /// RTGetOptNonOptionArrayPtr: the remaining non-options starting with the
    /// one just returned (only meaningful with [`INIT_OPTS_FIRST`]).
    pub fn non_option_array(&self) -> &[String] {
        let start = self.next.saturating_sub(1).min(self.argv.len());
        &self.argv[start..]
    }

    fn move_entries(&mut self, to: usize, from: usize) {
        if to != from && from < self.argv.len() {
            let moved = self.argv.remove(from);
            self.argv.insert(to, moved);
        }
    }

    /// RTGetOpt.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Next, GetOptError> {
        self.next_ex(&[])
    }

    /// RTGetOptEx with extra options searched first.
    pub fn next_ex(&mut self, extra: &[OptDef]) -> Result<Next, GetOptError> {
        self.last_def = None;
        let argc = self.argv.len();
        let flags = self.flags;
        let opts = self.opts.clone();

        let short_search = |c: i32| -> Option<OptDef> {
            let mut o = None;
            if !extra.is_empty() {
                o = search_short(c, extra, flags);
            }
            if o.is_none() {
                o = search_short(c, &opts, flags);
            }
            o
        };

        let f_short;
        let i_this;
        let arg_this: String;
        let cch_match: usize;
        let found: Option<OptDef>;

        if let Some(ns) = self.next_short.clone() {
            let c = ns.as_bytes()[0] as i32;
            let Some(o) = short_search(c) else {
                return Err(GetOptError::UnknownOption { arg: ns, def: None });
            };
            found = Some(o);
            arg_this = ns.clone();
            self.next_short = Some(ns[1..].to_string());
            cch_match = 1;
            i_this = self.next;
            f_short = true;
        } else {
            loop {
                if self.next >= argc {
                    return Ok(Next::End);
                }
                if self.non_options != 0 {
                    if self.non_options == ALL_NON_OPTIONS {
                        let s = self.argv[self.next].clone();
                        self.next += 1;
                        return Ok(Next::NonOption(s));
                    }
                    if self.next + self.non_options >= argc {
                        self.non_options = ALL_NON_OPTIONS;
                        continue;
                    }
                }
                let it = self.next;
                self.next += 1;
                let a = self.argv[it + self.non_options].clone();

                let mut hit = None;
                if !extra.is_empty() {
                    hit = search_long(&a, extra, flags);
                }
                if hit.is_none() {
                    hit = search_long(&a, &opts, flags);
                }
                let mut o = hit.map(|h| h.0);
                let mut m = hit.map(|h| h.1).unwrap_or(0);
                let mut is_short = false;
                if o.is_none() {
                    let mut chars = a.char_indices();
                    if let Some((_, c0)) = chars.next()
                        && is_dash(c0)
                        && let Some((pos, c1)) = chars.next()
                        && c1 != '-'
                        && c1.is_ascii()
                        && let Some(so) = short_search(c1 as i32)
                    {
                        o = Some(so);
                        m = pos + 1;
                        is_short = true;
                    }
                }

                if o.is_none() && long_eq(&a, "--", None, false).is_some() {
                    self.move_entries(it, it + self.non_options);
                    self.non_options = ALL_NON_OPTIONS;
                    continue;
                }

                if flags & INIT_OPTS_FIRST != 0 {
                    if o.is_some() {
                        self.move_entries(it, it + self.non_options);
                    } else if a.chars().next().is_some_and(is_dash) {
                        return Err(GetOptError::UnknownOption { arg: a, def: None });
                    } else {
                        self.next -= 1;
                        self.non_options += 1;
                        if self.next + self.non_options >= argc {
                            self.non_options = ALL_NON_OPTIONS;
                        }
                        continue;
                    }
                }

                found = o;
                arg_this = a;
                cch_match = m;
                i_this = it;
                f_short = is_short;
                break;
            }
        }

        let Some(def) = found else {
            if arg_this.starts_with('-') {
                return Err(GetOptError::UnknownOption { arg: arg_this, def: None });
            }
            return Ok(Next::NonOption(arg_this));
        };

        let mut index = None;
        let mut raw = None;
        let mut value = Value::None;
        let nonopt = if self.non_options == ALL_NON_OPTIONS { 0 } else { self.non_options };

        if def.req != Req::Nothing {
            let v: String;
            if f_short {
                if byte_at(&arg_this, cch_match) == 0 {
                    if i_this + 1 >= argc {
                        return Err(GetOptError::RequiredArgumentMissing { def: Some(def) });
                    }
                    v = self.argv[i_this + nonopt + 1].clone();
                    self.move_entries(i_this + 1, i_this + nonopt + 1);
                    self.next += 1;
                } else {
                    let sep = matches!(byte_at(&arg_this, cch_match), b':' | b'=');
                    v = arg_this[cch_match + sep as usize..].to_string();
                }
                if self.next_short.is_some() {
                    self.next_short = None;
                    self.next += 1;
                }
            } else if def.flags & F_INDEX != 0 {
                if byte_at(&arg_this, cch_match) != 0 || def.flags & F_INDEX_DEF_MASK != 0 {
                    let rest = &arg_this[cch_match..];
                    let p = values::str_to_u32_ex(rest, 10);
                    let mut idx = p.value;
                    let mut st = p.status;
                    let mut used = p.consumed;
                    if st == NumStatus::NoDigits && def.flags & F_INDEX_DEF_MASK != 0 {
                        idx = ((def.flags & F_INDEX_DEF_MASK) >> 20) - 1;
                        used = 0;
                        st = if rest.is_empty() { NumStatus::Ok } else { NumStatus::TrailingChars };
                    }
                    match st {
                        NumStatus::TrailingChars => {
                            let c = byte_at(rest, used);
                            if c != b':' && c != b'=' {
                                return Err(GetOptError::InvalidArgumentFormat { value: arg_this.clone(), def: Some(def) });
                            }
                            index = Some(idx);
                            v = rest[used + 1..].to_string();
                        }
                        NumStatus::Ok => {
                            if i_this + 1 + nonopt >= argc {
                                return Err(GetOptError::RequiredArgumentMissing { def: Some(def) });
                            }
                            index = Some(idx);
                            v = self.argv[i_this + nonopt + 1].clone();
                            self.move_entries(i_this + 1, i_this + nonopt + 1);
                            self.next += 1;
                        }
                        _ => {
                            return Err(GetOptError::InvalidArgumentFormat { value: arg_this.clone(), def: Some(def) });
                        }
                    }
                } else {
                    return Err(GetOptError::IndexMissing { def: Some(def) });
                }
            } else if byte_at(&arg_this, cch_match) == 0 {
                if i_this + 1 + nonopt >= argc {
                    return Err(GetOptError::RequiredArgumentMissing { def: Some(def) });
                }
                v = self.argv[i_this + nonopt + 1].clone();
                self.move_entries(i_this + 1, i_this + nonopt + 1);
                self.next += 1;
            } else {
                v = arg_this[cch_match + 1..].to_string();
            }
            value = process_value(def.req, def.flags, &v, Some(def))?;
            raw = Some(v);
        } else if f_short {
            if byte_at(&arg_this, cch_match) != 0 {
                if self.next_short.is_none() {
                    self.next_short = Some(arg_this[cch_match..].to_string());
                    self.next -= 1;
                }
            } else if self.next_short.is_some() {
                self.next_short = None;
                self.next += 1;
            }
        } else if def.flags & F_INDEX != 0 {
            if byte_at(&arg_this, cch_match) != 0 {
                match values::full(values::str_to_u32_ex(&arg_this[cch_match..], 10)) {
                    Some(i) => index = Some(i),
                    None => {
                        return Err(GetOptError::InvalidArgumentFormat { value: arg_this.clone(), def: Some(def) });
                    }
                }
            } else if def.flags & F_INDEX_DEF_MASK == 0 {
                return Err(GetOptError::IndexMissing { def: Some(def) });
            }
        }

        self.last_def = Some(def);
        Ok(Next::Opt(Opt { id: def.id, value, raw, index, def }))
    }

    /// RTGetOptFetchValue: takes the next argument as a value of type `req`.
    pub fn fetch_value(&mut self, req: Req, flags: u32) -> Result<(Value, String), GetOptError> {
        let def = self.last_def;
        if self.next >= self.argv.len() {
            return Err(GetOptError::RequiredArgumentMissing { def: None });
        }
        let it = self.next;
        self.next += 1;
        let off = if self.non_options != ALL_NON_OPTIONS { self.non_options } else { 0 };
        let v = self.argv[it + off].clone();
        if self.non_options != 0 && self.non_options != ALL_NON_OPTIONS {
            self.move_entries(it, it + self.non_options);
        }
        let val = process_value(req, flags, &v, def)?;
        Ok((val, v))
    }
}

/// RTGetOptStringToValue.
pub fn string_to_value(v: &str, req: Req, flags: u32) -> Result<Value, GetOptError> {
    process_value(req, flags, v, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    const OPTS: &[OptDef] = &[
        opt("--name", 'n' as i32, Req::String),
        opt("--register", 'r' as i32, Req::Nothing),
        opt("--memory", 'm' as i32, Req::U32),
        optf("--nic", 1000, Req::String, F_INDEX),
        opt("--ioapic", 1001, Req::BoolOnOff),
        opt("--flag", 1002, Req::Bool),
    ];

    fn all(g: &mut GetOpt) -> Vec<Result<Next, GetOptError>> {
        let mut out = vec![];
        loop {
            let n = g.next();
            let end = matches!(n, Ok(Next::End) | Err(_));
            out.push(n);
            if end {
                break;
            }
        }
        out
    }

    #[test]
    fn long_value_forms() {
        for form in [&["--name", "x"][..], &["--name=x"], &["--name:x"], &["-n", "x"], &["-nx"], &["-n=x"]] {
            let mut g = GetOpt::new(&args(form), OPTS, 0, 0);
            match g.next().unwrap() {
                Next::Opt(o) => {
                    assert_eq!(o.id, 'n' as i32);
                    assert_eq!(o.value, Value::Str("x".into()));
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn indexed() {
        let mut g = GetOpt::new(&args(&["--nic2", "nat", "--nic3=bridged"]), OPTS, 0, 0);
        let r = all(&mut g);
        match &r[0] {
            Ok(Next::Opt(o)) => assert_eq!((o.index, o.value.as_str()), (Some(2), "nat")),
            o => panic!("{o:?}"),
        }
        match &r[1] {
            Ok(Next::Opt(o)) => assert_eq!((o.index, o.value.as_str()), (Some(3), "bridged")),
            o => panic!("{o:?}"),
        }
        let mut g = GetOpt::new(&args(&["--nic", "nat"]), OPTS, 0, 0);
        assert!(matches!(g.next(), Err(GetOptError::IndexMissing { .. })));
    }

    #[test]
    fn errors_and_std() {
        let mut g = GetOpt::new(&args(&["--memory", "abc"]), OPTS, 0, 0);
        assert!(matches!(g.next(), Err(GetOptError::InvalidArgumentFormat { .. })));
        let mut g = GetOpt::new(&args(&["--memory"]), OPTS, 0, 0);
        assert!(matches!(g.next(), Err(GetOptError::RequiredArgumentMissing { .. })));
        let mut g = GetOpt::new(&args(&["--bogus"]), OPTS, 0, 0);
        assert!(matches!(g.next(), Err(GetOptError::UnknownOption { .. })));
        let mut g = GetOpt::new(&args(&["--ioapic", "maybe"]), OPTS, 0, 0);
        assert!(matches!(g.next(), Err(GetOptError::UnknownOption { arg, .. }) if arg == "maybe"));
        let mut g = GetOpt::new(&args(&["-?", "--help", "-V"]), OPTS, 0, 0);
        let ids: Vec<i32> = all(&mut g)
            .into_iter()
            .filter_map(|n| match n {
                Ok(Next::Opt(o)) => Some(o.id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, vec![ID_HELP, ID_HELP, ID_VERSION]);
    }

    #[test]
    fn values() {
        let mut g = GetOpt::new(&args(&["--memory", "0x10", "--ioapic", "ON", "--flag", "y"]), OPTS, 0, 0);
        let r = all(&mut g);
        assert!(matches!(&r[0], Ok(Next::Opt(o)) if o.value.u32() == 16));
        assert!(matches!(&r[1], Ok(Next::Opt(o)) if o.value.bool()));
        assert!(matches!(&r[2], Ok(Next::Opt(o)) if o.value.bool()));
    }

    #[test]
    fn opts_first_and_dashdash() {
        let mut g = GetOpt::new(&args(&["vm1", "--register", "x", "--", "--name"]), OPTS, 0, INIT_OPTS_FIRST);
        let r = all(&mut g);
        assert!(matches!(&r[0], Ok(Next::Opt(o)) if o.id == 'r' as i32));
        assert_eq!(r[1], Ok(Next::NonOption("vm1".into())));
        assert_eq!(r[2], Ok(Next::NonOption("x".into())));
        assert_eq!(r[3], Ok(Next::NonOption("--name".into())));
    }

    #[test]
    fn unicode_dash_and_compressed() {
        let mut g = GetOpt::new(&args(&["\u{2013}\u{2013}name", "x"]), OPTS, 0, 0);
        assert!(matches!(g.next(), Ok(Next::Opt(o)) if o.id == 'n' as i32));
        let mut g = GetOpt::new(&args(&["-rn", "x"]), OPTS, 0, 0);
        let r = all(&mut g);
        assert!(matches!(&r[0], Ok(Next::Opt(o)) if o.id == 'r' as i32));
        assert!(matches!(&r[1], Ok(Next::Opt(o)) if o.id == 'n' as i32 && o.value.as_str() == "x"));
        assert_eq!(r[2], Ok(Next::End));
    }
}
