// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;

use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use super::{Manifest, ManifestAlgorithm, ManifestEntry};
use crate::error::{Error, Result};

/// Parse manifest text. Accepts both `SHA256(name)= hex` (ovftool) and
/// `SHA256 (name) = hex` (VirtualBox), CRLF line ends and blank lines.
pub fn parse_manifest(name: &str, text: &str) -> Result<Manifest> {
    let mut entries = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let bad = || Error::Ovf(format!("{name}: malformed manifest line {}: '{line}'", n + 1));
        let open = line.find('(').ok_or_else(bad)?;
        let eq = line.rfind('=').ok_or_else(bad)?;
        if eq < open {
            return Err(bad());
        }
        let alg_name = line[..open].trim();
        let file = line[open + 1..eq].trim_end().strip_suffix(')').ok_or_else(bad)?;
        let digest = line[eq + 1..].trim().to_ascii_lowercase();
        let algorithm = ManifestAlgorithm::parse(alg_name)
            .ok_or_else(|| Error::Ovf(format!("{name}: unsupported digest '{alg_name}' on line {}", n + 1)))?;
        let want = digest_len(algorithm) * 2;
        if digest.len() != want || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        entries.push(ManifestEntry { algorithm, file: file.to_string(), digest });
    }
    Ok(Manifest { name: name.to_string(), entries })
}

/// Manifest text in VirtualBox's layout, one `ALG (file) = hex` line per entry.
pub fn format_manifest(entries: &[ManifestEntry]) -> String {
    let mut s = String::new();
    for e in entries {
        let _ = writeln!(s, "{} ({}) = {}", e.algorithm.as_str(), e.file, e.digest);
    }
    s
}

fn digest_len(a: ManifestAlgorithm) -> usize {
    match a {
        ManifestAlgorithm::Sha1 => 20,
        ManifestAlgorithm::Sha256 => 32,
        ManifestAlgorithm::Sha512 => 64,
    }
}

/// Runs the requested digests over one stream.
#[derive(Default)]
pub(crate) struct MultiHasher {
    sha1: Option<Sha1>,
    sha256: Option<Sha256>,
    sha512: Option<Sha512>,
}

impl MultiHasher {
    pub fn new(algs: &[ManifestAlgorithm]) -> Self {
        let mut h = MultiHasher::default();
        for a in algs {
            match a {
                ManifestAlgorithm::Sha1 => h.sha1 = Some(Sha1::new()),
                ManifestAlgorithm::Sha256 => h.sha256 = Some(Sha256::new()),
                ManifestAlgorithm::Sha512 => h.sha512 = Some(Sha512::new()),
            }
        }
        h
    }

    pub fn all() -> Self {
        Self::new(&[ManifestAlgorithm::Sha1, ManifestAlgorithm::Sha256, ManifestAlgorithm::Sha512])
    }

    pub fn update(&mut self, data: &[u8]) {
        if let Some(h) = &mut self.sha1 {
            h.update(data);
        }
        if let Some(h) = &mut self.sha256 {
            h.update(data);
        }
        if let Some(h) = &mut self.sha512 {
            h.update(data);
        }
    }

    pub fn finish(self) -> Digests {
        let mut d = Digests::default();
        if let Some(h) = self.sha1 {
            d.0.insert(ManifestAlgorithm::Sha1, hex(&h.finalize()));
        }
        if let Some(h) = self.sha256 {
            d.0.insert(ManifestAlgorithm::Sha256, hex(&h.finalize()));
        }
        if let Some(h) = self.sha512 {
            d.0.insert(ManifestAlgorithm::Sha512, hex(&h.finalize()));
        }
        d
    }
}

/// Hex digests of one file, by algorithm.
#[derive(Debug, Clone, Default)]
pub(crate) struct Digests(pub BTreeMap<ManifestAlgorithm, String>);

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub(crate) const COPY_BUF: usize = 1 << 20;

/// Read `r` to the end, hashing and handing every chunk to `sink`. Returns the byte count.
pub(crate) fn pump(
    r: &mut impl Read,
    hasher: &mut MultiHasher,
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<u64> {
    let mut buf = vec![0u8; COPY_BUF];
    let mut total = 0u64;
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buf[..n]);
        sink(&buf[..n])?;
        total += n as u64;
    }
}

/// Algorithms used by a manifest, deduplicated.
pub(crate) fn algorithms(m: &Manifest) -> Vec<ManifestAlgorithm> {
    let mut v: Vec<ManifestAlgorithm> = m.entries.iter().map(|e| e.algorithm).collect();
    v.sort();
    v.dedup();
    v
}

/// Check every manifest entry against computed digests. `descriptor` may be
/// missing from the manifest (VirtualBox tolerates that); every other
/// `required` file must be listed.
pub(crate) fn verify(
    m: &Manifest,
    computed: &BTreeMap<String, Digests>,
    descriptor: &str,
    required: &[String],
) -> Result<()> {
    for e in &m.entries {
        let Some(d) = computed.get(&e.file) else {
            return Err(Error::Ovf(format!("{}: listed file '{}' is not in the package", m.name, e.file)));
        };
        let Some(actual) = d.0.get(&e.algorithm) else {
            return Err(Error::Ovf(format!(
                "{}: no {} digest computed for '{}'",
                m.name,
                e.algorithm.as_str(),
                e.file
            )));
        };
        if *actual != e.digest {
            return Err(Error::Ovf(format!(
                "{}: {} digest mismatch for '{}': manifest {}, actual {}",
                m.name,
                e.algorithm.as_str(),
                e.file,
                e.digest,
                actual
            )));
        }
    }
    for f in required {
        if f != descriptor && !m.entries.iter().any(|e| &e.file == f) {
            return Err(Error::Ovf(format!("{}: file '{f}' is not covered by the manifest", m.name)));
        }
    }
    Ok(())
}
