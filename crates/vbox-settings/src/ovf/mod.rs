// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! OVF 0.9, 1.0 and 2.0 descriptors, `.mf` manifests and OVA archives:
//! import into `vbox_model::Machine` and export from it, following
//! VirtualBox's `ovfreader.cpp` and `ApplianceImpl*.cpp`.

mod cim;
mod convert;
mod export;
mod manifest;
mod package;
mod reader;

use std::path::{Path, PathBuf};

use vbox_model::enums::DeviceType;
use vbox_model::{Machine, Uuid};

use crate::error::Result;

pub use cim::{cim_os_type, vbox_os_type};
pub use export::{
    ExportDisk, ExportFile, ExportOptions, ExportPlan, ExportReport, ExportSystem, MacExportPolicy, build_export,
    export_ova, export_ova_plan, export_ovf, export_ovf_plan,
};
pub use manifest::{format_manifest, parse_manifest};
pub use package::{ExtractedFile, extract_disks, extract_files};

pub const OVF09_NAMESPACE: &str = "http://www.vmware.com/schema/ovf/1/envelope";
pub const OVF10_NAMESPACE: &str = "http://schemas.dmtf.org/ovf/envelope/1";
pub const OVF20_NAMESPACE: &str = "http://schemas.dmtf.org/ovf/envelope/2";
pub const VBOX_OVF_NAMESPACE: &str = "http://www.virtualbox.org/ovf/machine";

/// Disk format URIs VirtualBox reads and writes.
pub const FORMAT_VMDK_STREAM: &str = "http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized";
pub const FORMAT_VMDK_SPARSE: &str = "http://www.vmware.com/specifications/vmdk.html#sparse";
pub const FORMAT_VMDK_COMPRESSED: &str = "http://www.vmware.com/specifications/vmdk.html#compressed";
pub const FORMAT_VMDK_COMPRESSED2: &str = "http://www.vmware.com/interfaces/specifications/vmdk.html#compressed";
pub const FORMAT_VHD: &str = "http://go.microsoft.com/fwlink/?LinkId=137171";
pub const FORMAT_ISO: &str = "http://www.ecma-international.org/publications/standards/Ecma-119.htm";

/// OVF standard version of a descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OvfVersion {
    V0_9,
    V1_0,
    V2_0,
}

impl OvfVersion {
    pub fn namespace(self) -> &'static str {
        match self {
            OvfVersion::V0_9 => OVF09_NAMESPACE,
            OvfVersion::V1_0 => OVF10_NAMESPACE,
            OvfVersion::V2_0 => OVF20_NAMESPACE,
        }
    }

    /// The `ovf:version` attribute value.
    pub fn as_str(self) -> &'static str {
        match self {
            OvfVersion::V0_9 => "0.9",
            OvfVersion::V1_0 => "1.0",
            OvfVersion::V2_0 => "2.0",
        }
    }
}

/// Digest used in a `.mf` manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ManifestAlgorithm {
    Sha1,
    Sha256,
    Sha512,
}

impl ManifestAlgorithm {
    /// Name as written in manifest lines, e.g. "SHA256".
    pub fn as_str(self) -> &'static str {
        match self {
            ManifestAlgorithm::Sha1 => "SHA1",
            ManifestAlgorithm::Sha256 => "SHA256",
            ManifestAlgorithm::Sha512 => "SHA512",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "SHA1" => Some(ManifestAlgorithm::Sha1),
            "SHA256" => Some(ManifestAlgorithm::Sha256),
            "SHA512" => Some(ManifestAlgorithm::Sha512),
            _ => None,
        }
    }
}

/// `/Envelope/References/File`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub id: String,
    /// Path relative to the descriptor (or entry name inside the OVA).
    pub href: String,
    pub size: Option<u64>,
    /// "gzip" when the file is stored compressed.
    pub compression: Option<String>,
    pub chunk_size: Option<u64>,
}

/// `/Envelope/DiskSection/Disk`, joined with its `File` reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskImage {
    pub disk_id: String,
    pub file_ref: Option<String>,
    /// `None` when the disk has no backing file and must be created empty.
    pub href: Option<String>,
    /// From `File/@ovf:size`, else the size found in the package.
    pub file_size: Option<u64>,
    /// Capacity in bytes, `capacityAllocationUnits` applied.
    pub capacity: u64,
    pub populated_size: Option<u64>,
    pub format_uri: String,
    /// VirtualBox backend name: "VMDK", "VHD", "VDI", "RAW", ...
    pub format: String,
    pub compression: Option<String>,
    /// `vbox:uuid`, set by VirtualBox exports.
    pub vbox_uuid: Option<Uuid>,
}

/// `/Envelope/NetworkSection/Network`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    pub description: String,
}

/// `ProductSection` content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProductInfo {
    pub product: String,
    pub vendor: String,
    pub version: String,
    pub product_url: String,
    pub vendor_url: String,
}

impl ProductInfo {
    pub fn is_empty(&self) -> bool {
        self.product.is_empty()
            && self.vendor.is_empty()
            && self.version.is_empty()
            && self.product_url.is_empty()
            && self.vendor_url.is_empty()
    }
}

/// One medium of a virtual system backed by an OVF disk: what to copy or
/// convert, and where the machine expects it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskRef {
    pub disk_id: String,
    pub href: Option<String>,
    pub file_size: Option<u64>,
    pub capacity: u64,
    pub populated_size: Option<u64>,
    pub format_uri: String,
    pub format: String,
    /// UUID of the medium in `machine.media` and in the attachment.
    pub medium: Uuid,
    pub device: DeviceType,
    pub controller: String,
    pub port: u32,
    pub device_slot: u32,
}

/// One `VirtualSystem`, converted to a machine.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualSystem {
    /// `VirtualSystem/@ovf:id`.
    pub id: String,
    pub machine: Machine,
    /// True when the machine came from a `<vbox:Machine>` element.
    pub vbox_machine: bool,
    pub cim_os_type: Option<u32>,
    pub cim_os_description: String,
    /// `vbox:OSType` from the OperatingSystemSection, if any.
    pub vbox_os_type: Option<String>,
    /// `vssd:VirtualSystemType`, e.g. "virtualbox-2.2" or "vmx-07".
    pub virtual_system_type: String,
    pub product: ProductInfo,
    pub license: Option<String>,
    pub annotation: Option<String>,
    /// Sound card `ResourceSubType`, e.g. "ensoniq1371".
    pub sound_card: Option<String>,
    /// NVRAM file href (resource type 0x8000).
    pub nvram_href: Option<String>,
    /// Hard disks and ISO images attached to this machine.
    pub disks: Vec<DiskRef>,
    /// Non-fatal adjustments made during conversion.
    pub warnings: Vec<String>,
}

/// A parsed OVF descriptor.
#[derive(Debug, Clone, PartialEq)]
pub struct Descriptor {
    pub version: OvfVersion,
    pub lang: String,
    pub files: Vec<FileRef>,
    pub disks: Vec<DiskImage>,
    pub networks: Vec<Network>,
    pub systems: Vec<VirtualSystem>,
}

impl Descriptor {
    pub fn disk(&self, disk_id: &str) -> Option<&DiskImage> {
        self.disks.iter().find(|d| d.disk_id == disk_id)
    }

    pub fn file(&self, id: &str) -> Option<&FileRef> {
        self.files.iter().find(|f| f.id == id)
    }
}

/// Where the package files live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageSource {
    /// An `.ovf` file; hrefs are relative to this directory.
    Directory(PathBuf),
    /// An `.ova` tar archive; hrefs are entry names.
    Ova(PathBuf),
}

/// One manifest line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    pub algorithm: ManifestAlgorithm,
    pub file: String,
    /// Lower case hex.
    pub digest: String,
}

/// A parsed `.mf` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestStatus {
    Absent,
    /// Every entry matched the package content.
    Verified(Manifest),
    /// Present but not checked (`ImportOptions::verify_manifest` off).
    Unverified(Manifest),
}

/// The `.cert` signature is recorded but never verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertificateStatus {
    Absent,
    NotVerified { name: String },
}

/// An imported package: descriptor plus package-level checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Appliance {
    pub descriptor: Descriptor,
    /// The descriptor as read, for readers of extensions (`vmw:`) the model does not hold.
    pub descriptor_text: String,
    /// File name of the descriptor, e.g. "vm.ovf".
    pub descriptor_name: String,
    pub source: PackageSource,
    pub manifest: ManifestStatus,
    pub certificate: CertificateStatus,
}

impl Appliance {
    pub fn systems(&self) -> &[VirtualSystem] {
        &self.descriptor.systems
    }

    /// Path of a referenced file for directory packages, `None` for OVAs.
    pub fn file_path(&self, href: &str) -> Option<PathBuf> {
        match &self.source {
            PackageSource::Directory(dir) => Some(dir.join(href)),
            PackageSource::Ova(_) => None,
        }
    }
}

/// What happens to MAC addresses from `<vbox:Machine>` on import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MacImportPolicy {
    KeepAll,
    /// Keep MACs of NAT and NAT network adapters only.
    KeepNat,
    /// VirtualBox's default: fresh MACs everywhere.
    #[default]
    Regenerate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOptions {
    pub verify_manifest: bool,
    pub macs: MacImportPolicy,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions { verify_manifest: true, macs: MacImportPolicy::Regenerate }
    }
}

/// Parse descriptor text with default options.
pub fn parse_descriptor(text: &str) -> Result<Descriptor> {
    parse_descriptor_with(text, &ImportOptions::default())
}

pub fn parse_descriptor_with(text: &str, opts: &ImportOptions) -> Result<Descriptor> {
    reader::parse(text, opts)
}

/// Import an `.ovf` file and verify its manifest against the files next to it.
pub fn import_ovf(path: &Path) -> Result<Appliance> {
    package::import_ovf(path, &ImportOptions::default())
}

pub fn import_ovf_with(path: &Path, opts: &ImportOptions) -> Result<Appliance> {
    package::import_ovf(path, opts)
}

/// Import an `.ova` archive, hashing every entry while streaming through it.
pub fn import_ova(path: &Path) -> Result<Appliance> {
    package::import_ova(path, &ImportOptions::default())
}

pub fn import_ova_with(path: &Path, opts: &ImportOptions) -> Result<Appliance> {
    package::import_ova(path, opts)
}

/// `import_ova` for ".ova" paths, `import_ovf` otherwise.
pub fn import(path: &Path, opts: &ImportOptions) -> Result<Appliance> {
    let is_ova = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ova"));
    if is_ova { package::import_ova(path, opts) } else { package::import_ovf(path, opts) }
}
