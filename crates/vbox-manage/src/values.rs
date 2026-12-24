// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! IPRT-compatible string to value conversions (RTStrToUInt64Ex and friends,
//! RTNetStrToIPv4Addr, RTNetStrToMacAddr, RTUuidFromStr, RTCidrStrToIPv4).

use std::fmt;

/// Outcome of an IPRT style number conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumStatus {
    /// VINF_SUCCESS.
    Ok,
    /// VWRN_TRAILING_CHARS.
    TrailingChars,
    /// VWRN_TRAILING_SPACES.
    TrailingSpaces,
    /// VWRN_NUMBER_TOO_BIG.
    TooBig,
    /// VWRN_NEGATIVE_UNSIGNED.
    NegativeUnsigned,
    /// VERR_NO_DIGITS.
    NoDigits,
}

impl NumStatus {
    /// RT_SUCCESS(rc): everything but `NoDigits` counts as success.
    pub fn is_success(self) -> bool {
        self != NumStatus::NoDigits
    }
}

/// Result of a conversion: the value, the status and the number of bytes consumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumParse<T> {
    pub value: T,
    pub status: NumStatus,
    pub consumed: usize,
}

fn digit(b: u8) -> u32 {
    match b {
        b'0'..=b'9' => (b - b'0') as u32,
        b'a'..=b'z' => (b - b'a') as u32 + 10,
        b'A'..=b'Z' => (b - b'A') as u32 + 10,
        _ => 255,
    }
}

fn trailing(rest: &[u8]) -> NumStatus {
    if rest.is_empty() {
        NumStatus::Ok
    } else if rest.iter().all(|&c| c == b' ' || c == b'\t') {
        NumStatus::TrailingSpaces
    } else {
        NumStatus::TrailingChars
    }
}

/// RTStrToUInt64Ex. `base` 0 means auto (0x hex, leading 0 octal, else decimal).
pub fn str_to_u64_ex(s: &str, base: u32) -> NumParse<u64> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut positive = true;
    while i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            positive = !positive;
        }
        i += 1;
    }
    let mut base = base;
    let at = |k: usize| b.get(k).copied().unwrap_or(0);
    if base == 0 {
        base = 10;
        if at(i) == b'0' {
            if (at(i + 1) == b'x' || at(i + 1) == b'X') && digit(at(i + 2)) < 16 {
                base = 16;
                i += 2;
            } else if digit(at(i + 1)) < 8 {
                base = 8;
            }
        }
    } else if base == 16 && at(i) == b'0' && (at(i + 1) == b'x' || at(i + 1) == b'X') && digit(at(i + 2)) < 16 {
        i += 2;
    }
    let start = i;
    let mut v: u64 = 0;
    let mut status = NumStatus::Ok;
    while i < b.len() {
        let d = digit(b[i]);
        if d >= base {
            break;
        }
        match v.checked_mul(base as u64).and_then(|x| x.checked_add(d as u64)) {
            Some(n) => v = n,
            None => {
                v = v.wrapping_mul(base as u64).wrapping_add(d as u64);
                status = NumStatus::TooBig;
            }
        }
        i += 1;
    }
    if !positive {
        if status == NumStatus::Ok {
            status = NumStatus::NegativeUnsigned;
        }
        v = (v as i64).wrapping_neg() as u64;
    }
    if i == start {
        status = NumStatus::NoDigits;
    }
    if status == NumStatus::Ok {
        status = trailing(&b[i..]);
    }
    NumParse { value: v, status, consumed: i }
}

/// RTStrToInt64Ex.
pub fn str_to_i64_ex(s: &str, base: u32) -> NumParse<i64> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut positive = true;
    while i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            positive = !positive;
        }
        i += 1;
    }
    let rest = std::str::from_utf8(&b[i..]).unwrap_or("");
    let p = str_to_u64_ex(rest, base);
    let mut status = p.status;
    let limit = if positive { i64::MAX as u64 } else { i64::MAX as u64 + 1 };
    if status != NumStatus::NoDigits && p.value > limit && status != NumStatus::TooBig {
        status = NumStatus::TooBig;
    }
    let v = if positive { p.value as i64 } else { (p.value as i64).wrapping_neg() };
    NumParse { value: v, status, consumed: i + p.consumed }
}

macro_rules! narrow_unsigned {
    ($name:ident, $t:ty) => {
        /// Narrowing variant of [`str_to_u64_ex`].
        pub fn $name(s: &str, base: u32) -> NumParse<$t> {
            let p = str_to_u64_ex(s, base);
            let mut status = p.status;
            if status.is_success() && p.value > <$t>::MAX as u64 && status != NumStatus::NegativeUnsigned {
                status = NumStatus::TooBig;
            }
            NumParse { value: p.value as $t, status, consumed: p.consumed }
        }
    };
}
narrow_unsigned!(str_to_u32_ex, u32);
narrow_unsigned!(str_to_u16_ex, u16);
narrow_unsigned!(str_to_u8_ex, u8);

macro_rules! narrow_signed {
    ($name:ident, $t:ty) => {
        /// Narrowing variant of [`str_to_i64_ex`].
        pub fn $name(s: &str, base: u32) -> NumParse<$t> {
            let p = str_to_i64_ex(s, base);
            let mut status = p.status;
            if status.is_success() && (p.value > <$t>::MAX as i64 || p.value < <$t>::MIN as i64) {
                status = NumStatus::TooBig;
            }
            NumParse { value: p.value as $t, status, consumed: p.consumed }
        }
    };
}
narrow_signed!(str_to_i32_ex, i32);
narrow_signed!(str_to_i16_ex, i16);
narrow_signed!(str_to_i8_ex, i8);

/// RTStrToXxxFull semantics: only a clean, complete conversion succeeds.
pub fn full<T>(p: NumParse<T>) -> Option<T> {
    (p.status == NumStatus::Ok).then_some(p.value)
}

/// RTStrToUInt64 (no Ex): auto base, 0 on failure, warnings accepted.
pub fn rt_str_to_u64(s: &str) -> u64 {
    let p = str_to_u64_ex(s, 0);
    if p.status.is_success() { p.value } else { 0 }
}

/// RTStrToUInt32 (no Ex).
pub fn rt_str_to_u32(s: &str) -> u32 {
    let p = str_to_u32_ex(s, 0);
    if p.status.is_success() { p.value } else { 0 }
}

/// RTStrToInt32 (no Ex).
pub fn rt_str_to_i32(s: &str) -> i32 {
    let p = str_to_i32_ex(s, 0);
    if p.status.is_success() { p.value } else { 0 }
}

/// RTStrToInt64 (no Ex).
pub fn rt_str_to_i64(s: &str) -> i64 {
    let p = str_to_i64_ex(s, 0);
    if p.status.is_success() { p.value } else { 0 }
}

/// RTStrToUInt8 (no Ex).
pub fn rt_str_to_u8(s: &str) -> u8 {
    let p = str_to_u8_ex(s, 0);
    if p.status.is_success() { p.value } else { 0 }
}

/// RTStrToUInt16 (no Ex).
pub fn rt_str_to_u16(s: &str) -> u16 {
    let p = str_to_u16_ex(s, 0);
    if p.status.is_success() { p.value } else { 0 }
}

/// A 128-bit UUID kept in its canonical lowercase text form.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uuid(pub [u8; 16]);

impl Uuid {
    pub const NIL: Uuid = Uuid([0; 16]);

    /// RTUuidFromStr: optional braces around the 8-4-4-4-12 hex form.
    pub fn parse(s: &str) -> Option<Uuid> {
        let b = s.as_bytes();
        let braces = b.first() == Some(&b'{');
        let body = if braces { &b[1..] } else { b };
        if body.len() < 36 {
            return None;
        }
        let mut out = [0u8; 16];
        let mut n = 0;
        let mut k = 0;
        while k < 36 {
            if k == 8 || k == 13 || k == 18 || k == 23 {
                if body[k] != b'-' {
                    return None;
                }
                k += 1;
                continue;
            }
            let hi = digit(body[k]);
            let lo = digit(body[k + 1]);
            if hi >= 16 || lo >= 16 {
                return None;
            }
            out[n] = (hi * 16 + lo) as u8;
            n += 1;
            k += 2;
        }
        let rest = &body[36..];
        let ok = if braces { rest == b"}" } else { rest.is_empty() };
        ok.then_some(Uuid(out))
    }

    pub fn is_nil(&self) -> bool {
        self.0 == [0; 16]
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Uuid({self})")
    }
}

/// An IPv4 address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ipv4(pub [u8; 4]);

impl fmt::Display for Ipv4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}.{}", self.0[0], self.0[1], self.0[2], self.0[3])
    }
}

fn strip_l(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_ascii_whitespace())
}

/// rtNetStrToIPv4AddrEx: returns the address, the status of the last octet and the rest.
fn ipv4_ex(s: &str) -> Option<(Ipv4, NumStatus, &str)> {
    let mut out = [0u8; 4];
    let mut rest = s;
    for (i, slot) in out.iter_mut().enumerate() {
        let p = str_to_u8_ex(rest, 10);
        let ok = if i < 3 {
            matches!(p.status, NumStatus::Ok | NumStatus::TrailingChars)
        } else {
            matches!(p.status, NumStatus::Ok | NumStatus::TrailingChars | NumStatus::TrailingSpaces)
        };
        if !ok {
            return None;
        }
        *slot = p.value;
        rest = &rest[p.consumed..];
        if i < 3 {
            rest = rest.strip_prefix('.')?;
        } else {
            return Some((Ipv4(out), p.status, rest));
        }
    }
    None
}

impl Ipv4 {
    /// RTNetStrToIPv4Addr: leading blanks allowed, trailing blanks allowed, nothing else.
    pub fn parse(s: &str) -> Option<Ipv4> {
        let (a, st, _) = ipv4_ex(strip_l(s))?;
        (st != NumStatus::TrailingChars).then_some(a)
    }

    pub fn to_u32(self) -> u32 {
        u32::from_be_bytes(self.0)
    }

    pub fn from_u32(v: u32) -> Ipv4 {
        Ipv4(v.to_be_bytes())
    }
}

/// IPv4 network and mask (RTCidrStrToIPv4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ipv4Cidr {
    pub network: Ipv4,
    pub netmask: Ipv4,
}

impl Ipv4Cidr {
    /// RTCidrStrToIPv4: `a[.b[.c[.d]]][/bits]`, bare address means /32.
    pub fn parse(s: &str) -> Option<Ipv4Cidr> {
        let bits: u32 = match s.find('/') {
            None => 32,
            Some(p) => {
                let v = full(str_to_u8_ex(&s[p + 1..], 10))?;
                if v > 32 {
                    return None;
                }
                v as u32
            }
        };
        let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
        let delim_limit = match bits {
            0..=8 => 0,
            9..=16 => 1,
            17..=24 => 2,
            _ => 3,
        };
        let mut octets = [0u8; 4];
        let mut delims = 0usize;
        let mut rest = s;
        loop {
            let p = str_to_u8_ex(rest, 10);
            if !p.status.is_success() || p.status == NumStatus::TooBig {
                return None;
            }
            octets[delims] = p.value;
            let next = rest.as_bytes().get(p.consumed).copied();
            if next == Some(b'.') {
                delims += 1;
            } else if delims >= delim_limit && (next.is_none() || next == Some(b'/')) {
                break;
            } else {
                return None;
            }
            if delims > 3 {
                return None;
            }
            rest = &rest[p.consumed + 1..];
        }
        let net = u32::from_be_bytes(octets);
        if octets[0] == 0 && (net != 0 || mask == u32::MAX) {
            return None;
        }
        if net & !mask != 0 {
            return None;
        }
        Some(Ipv4Cidr { network: Ipv4(octets), netmask: Ipv4::from_u32(mask) })
    }
}

/// An Ethernet MAC address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mac(pub [u8; 6]);

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(f, "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", b[0], b[1], b[2], b[3], b[4], b[5])
    }
}

impl Mac {
    /// RTNetStrToMacAddr: twelve hex digits, or six colon separated groups.
    pub fn parse(s: &str) -> Option<Mac> {
        let b = s.as_bytes();
        if b.len() >= 12 && !b[..12].contains(&b':') {
            let hex_ok = b[..12].iter().all(|c| c.is_ascii_hexdigit());
            let tail_ok = b[12..].iter().all(|c| c.is_ascii_whitespace());
            if hex_ok && tail_ok {
                let mut out = [0u8; 6];
                for (i, o) in out.iter_mut().enumerate() {
                    *o = (digit(b[2 * i]) * 16 + digit(b[2 * i + 1])) as u8;
                }
                return Some(Mac(out));
            }
        }
        let mut out = [0u8; 6];
        let mut rest = strip_l(s);
        let p = str_to_u8_ex(rest, 16);
        if !matches!(p.status, NumStatus::Ok | NumStatus::TrailingChars) {
            return None;
        }
        out[0] = p.value;
        rest = rest[p.consumed..].strip_prefix(':')?;
        for slot in out.iter_mut().take(5).skip(1) {
            if rest.starts_with(':') {
                *slot = 0;
            } else {
                let p = str_to_u8_ex(rest, 16);
                if !matches!(p.status, NumStatus::Ok | NumStatus::TrailingChars) {
                    return None;
                }
                *slot = p.value;
                rest = &rest[p.consumed..];
                if !rest.starts_with(':') {
                    return None;
                }
            }
            rest = &rest[1..];
        }
        let p = str_to_u8_ex(rest, 16);
        if !matches!(p.status, NumStatus::Ok | NumStatus::TrailingSpaces) {
            return None;
        }
        out[5] = p.value;
        if !strip_l(&rest[p.consumed..]).is_empty() {
            return None;
        }
        Some(Mac(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(full(str_to_u32_ex("1024", 10)), Some(1024));
        assert_eq!(full(str_to_u32_ex("10x", 10)), None);
        assert_eq!(full(str_to_u32_ex("4294967296", 10)), None);
        assert_eq!(full(str_to_u32_ex("-1", 10)), None);
        assert_eq!(full(str_to_i32_ex("-5", 10)), Some(-5));
        assert_eq!(str_to_u64_ex("0x1f", 0).value, 31);
        assert_eq!(str_to_u64_ex("010", 0).value, 8);
        assert_eq!(rt_str_to_u32("12abc"), 12);
        assert_eq!(rt_str_to_u32("abc"), 0);
        assert_eq!(str_to_u32_ex("5 ", 10).status, NumStatus::TrailingSpaces);
    }

    #[test]
    fn uuid() {
        let u = Uuid::parse("{12345678-9abc-def0-1234-56789abcdef0}").unwrap();
        assert_eq!(u.to_string(), "12345678-9abc-def0-1234-56789abcdef0");
        assert!(Uuid::parse("12345678-9abc-def0-1234-56789abcdef0").is_some());
        assert!(Uuid::parse("12345678-9abc-def0-1234-56789abcdef").is_none());
        assert!(Uuid::parse("myvm").is_none());
    }

    #[test]
    fn net() {
        assert_eq!(Ipv4::parse("192.168.56.1"), Some(Ipv4([192, 168, 56, 1])));
        assert_eq!(Ipv4::parse("192.168.56"), None);
        assert_eq!(Ipv4::parse("192.168.56.1x"), None);
        assert_eq!(Mac::parse("080027AABBCC").unwrap().to_string(), "08:00:27:aa:bb:cc");
        assert_eq!(Mac::parse("08:00:27:aa:bb:cc").unwrap().0, [8, 0, 0x27, 0xaa, 0xbb, 0xcc]);
        assert!(Mac::parse("08:00:27").is_none());
        let c = Ipv4Cidr::parse("10.0.2.0/24").unwrap();
        assert_eq!(c.netmask, Ipv4([255, 255, 255, 0]));
        assert!(Ipv4Cidr::parse("10.0.2.1/24").is_none());
        assert_eq!(Ipv4Cidr::parse("10.0.2/24").unwrap().network, Ipv4([10, 0, 2, 0]));
        assert!(Ipv4Cidr::parse("10.0/24").is_none());
    }
}
