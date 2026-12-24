// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Lossless round trip. The codec regenerates every element it understands
//! from the model; this module then carries over everything else from the
//! original document: unknown attributes, unknown elements (kept in place
//! relative to their known siblings), comments, and unknown content inside
//! known singleton elements that the writer left out because the modelled
//! part was at its default.
//!
//! "Known" is defined by the table below: per (parent, element) the
//! attributes and child elements the codec reads or writes, how list items
//! are matched between the two documents, and which elements may be
//! recreated to hold leftover unknown content.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::xml::{Element, Node};

#[derive(Debug, Clone)]
enum Key {
    /// At most one per parent.
    Single,
    /// The n-th element of that name under the parent.
    Index,
    /// Matched on these attribute values.
    Attrs(Vec<&'static str>),
}

#[derive(Debug)]
struct Spec {
    key: Key,
    attrs: Vec<&'static str>,
    #[cfg_attr(not(test), allow(dead_code))]
    children: Vec<&'static str>,
    /// Never recreate from leftovers (attachment mode elements: their
    /// presence alone changes meaning).
    no_resurrect: bool,
    /// Text content is modelled.
    text: bool,
}

// parents name key | attrs | children [| flags]
// key: '-' single, '#' index, otherwise '+'-joined attribute names.
// flags: 'noresurrect', 'text'.
const TABLE: &str = r#"
@root VirtualBox - | xmlns version | Machine Global
VirtualBox Machine - | uuid name directoryIncludesUUID nameSync Description OSType stateKeyId stateKeyStore logKeyId logKeyStore stateFile currentSnapshot snapshotFolder currentStateModified lastStateChange aborted | Description MediaRegistry ExtraData Snapshot Hardware HardDiskAttachments StorageControllers Groups Platform Autostart
Machine,Snapshot,HardDisk,Image,DiffHardDisk Description - | | | text
Machine,Global MediaRegistry - | | HardDisks DVDImages FloppyImages
Global DiskRegistry - | | HardDisks DVDImages FloppyImages
MediaRegistry,DiskRegistry HardDisks - | | HardDisk
HardDisks,HardDisk,DiffHardDisk HardDisk uuid | uuid location format autoReset type Description | Description Property HardDisk DiffHardDisk VirtualDiskImage VMDKImage VHDImage ISCSIHardDisk CustomHardDisk PhysicalVolume
HardDisk,DiffHardDisk DiffHardDisk uuid | uuid location format autoReset type Description | Description Property HardDisk DiffHardDisk VirtualDiskImage VMDKImage VHDImage ISCSIHardDisk CustomHardDisk PhysicalVolume
HardDisk,DiffHardDisk VirtualDiskImage - | filePath |
HardDisk,DiffHardDisk VMDKImage - | filePath |
HardDisk,DiffHardDisk VHDImage - | filePath |
HardDisk,DiffHardDisk ISCSIHardDisk - | server port target lun userName password |
HardDisk,DiffHardDisk CustomHardDisk - | location format |
HardDisk,DiffHardDisk PhysicalVolume - | path |
MediaRegistry,DiskRegistry DVDImages - | | Image
MediaRegistry,DiskRegistry FloppyImages - | | Image
DVDImages,FloppyImages Image uuid | uuid location format src type Description | Description Property
HardDisk,Image,DiffHardDisk Property name | name value |
Machine,Global ExtraData - | | ExtraDataItem
ExtraData ExtraDataItem name | name value |
Machine,Snapshots Snapshot uuid | uuid name timeStamp stateFile Description | Description Hardware HardDiskAttachments StorageControllers Snapshots Platform Autostart
Machine,Snapshot Autostart - | enabled delay autostop |
Snapshot Snapshots - | | Snapshot
Machine Groups - | | Group
Groups Group name | name |
Machine,Snapshot Platform - | architecture | RTC Chipset Iommu CPU x86 arm
Platform x86 - | | HPET CPU
Platform arm - | | CPU
Platform CPU - | count executionCap CpuIdPortabilityLevel CpuProfile hotplug | CPUCount CpuTree SyntheticCpu
x86 CPU - | | HardwareVirtExLargePages HardwareVirtForce HardwareVirtExUseNativeApi HardwareVirtEx HardwareVirtExNestedPaging HardwareVirtExVPID HardwareVirtExUX PAE IBPBOn SpecCtrl SpecCtrlByHost L1DFlushOn MDSClearOn NestedHWVirt HardwareVirtExVirtVmsaveVmload LongMode TripleFaultReset X2APIC APIC CpuIdTree
arm CPU - | | NestedHWVirt GicIts
Hardware CPU - | count executionCap CpuIdPortabilityLevel CpuProfile hotplug | CPUCount CpuTree SyntheticCpu HardwareVirtExLargePages HardwareVirtForce HardwareVirtExUseNativeApi HardwareVirtEx HardwareVirtExNestedPaging HardwareVirtExVPID HardwareVirtExUX PAE IBPBOn SpecCtrl SpecCtrlByHost L1DFlushOn MDSClearOn NestedHWVirt HardwareVirtExVirtVmsaveVmload LongMode TripleFaultReset X2APIC APIC CpuIdTree
CPU HardwareVirtExLargePages,HardwareVirtForce,HardwareVirtExUseNativeApi,HardwareVirtEx,HardwareVirtExNestedPaging,HardwareVirtExVPID,HardwareVirtExUX,PAE,SpecCtrl,SpecCtrlByHost,NestedHWVirt,HardwareVirtExVirtVmsaveVmload,LongMode,TripleFaultReset,X2APIC,APIC,SyntheticCpu,GicIts - | enabled |
CPU IBPBOn - | vmexit vmentry |
CPU L1DFlushOn,MDSClearOn - | scheduling vmentry |
CPU CPUCount - | count |
CPU CpuTree - | | Cpu
CpuTree Cpu id | id |
CPU CpuIdTree - | | CpuIdLeaf
CpuIdTree CpuIdLeaf id+subleaf | id subleaf eax ebx ecx edx |
Hardware,Platform RTC - | localOrUTC |
Hardware,Platform Chipset - | type |
Hardware,Platform Iommu - | type |
Hardware,x86 HPET - | enabled |
Machine,Snapshot Hardware - | version uuid | Memory HID Paravirt Boot Display RemoteDisplay Firmware BIOS DVDDrive FloppyDrive USBController USB Network UART Uart LPT Lpt AudioAdapter SharedFolders Clipboard DragAndDrop Guest GuestProperties IO StorageControllers SATAController CPU Chipset Iommu RTC HPET
Hardware Memory - | RAMSize PageFusion |
Hardware HID - | Pointing Keyboard |
Hardware Paravirt - | provider debug |
Hardware Clipboard - | mode fileTransfersEnabled |
Hardware DragAndDrop - | mode |
Hardware Boot - | | Order
Boot Order position | position device |
Hardware Display - | controller VRAMSize monitorCount MonitorCount accelerate3D Accelerate3D accelerate2DVideo |
Hardware RemoteDisplay - | enabled port netAddress authType authTimeout allowMultiConnection reuseSingleConnection authLibrary VRDEExtPack | VideoChannel VRDEProperties
RemoteDisplay VideoChannel - | enabled quality |
RemoteDisplay VRDEProperties - | | Property
VRDEProperties,AudioAdapter,GenericInterface Property name | name value |
Hardware Firmware,BIOS - | type | ACPI IOAPIC APIC Logo BootMenu PXEDebug TimeOffset NVRAM SmbiosUuidLittleEndian AutoSerialNumGen IDEController
Firmware,BIOS ACPI,IOAPIC,PXEDebug,SmbiosUuidLittleEndian,AutoSerialNumGen - | enabled |
Firmware,BIOS APIC - | mode |
Firmware,BIOS Logo - | fadeIn fadeOut displayTime imagePath |
Firmware,BIOS BootMenu - | mode |
Firmware,BIOS TimeOffset - | value |
Firmware,BIOS NVRAM - | path keyId keyStore |
Firmware,BIOS IDEController - | type |
Hardware DVDDrive - | passthrough tempeject | Image HostDrive
Hardware FloppyDrive - | enabled | Image HostDrive
DVDDrive,FloppyDrive,AttachedDevice Image - | uuid |
DVDDrive,FloppyDrive,AttachedDevice HostDrive - | src |
Hardware USBController - | enabled enabledEhci | DeviceFilter
Hardware USB - | | Controllers DeviceFilters
USB Controllers - | | Controller
Controllers Controller name | name type |
USB DeviceFilters - | | DeviceFilter
USBController,DeviceFilters,USBDeviceFilters DeviceFilter # | name active vendorId productId revision manufacturer product serialNumber port remote maskedInterfaces action vendorid productid serialnumber |
Hardware Network - | | Adapter
Network Adapter slot | slot enabled MACAddress cable speed bootPriority trace tracefile bandwidthGroup promiscuousModePolicy type | DisabledModes NAT BridgedInterface HostInterface InternalNetwork HostOnlyInterface HostOnlyNetwork GenericInterface NATNetwork CloudNetwork VDE
Adapter DisabledModes - | | NAT BridgedInterface HostInterface InternalNetwork HostOnlyInterface HostOnlyNetwork GenericInterface NATNetwork CloudNetwork VDE
Adapter,DisabledModes NAT - | network hostip mtu sockrcv socksnd tcprcv tcpsnd localhost-reachable forward-broadcast enable-tftp | DNS Alias TFTP Forwarding | noresurrect
Adapter,DisabledModes BridgedInterface,HostInterface,InternalNetwork,HostOnlyInterface,HostOnlyNetwork,NATNetwork,CloudNetwork - | name | | noresurrect
Adapter,DisabledModes VDE - | network | | noresurrect
Adapter,DisabledModes GenericInterface - | driver | Property | noresurrect
NAT DNS - | pass-domain use-proxy use-host-resolver |
NAT Alias - | logging proxy-only use-same-ports |
NAT TFTP - | prefix boot-file next-server |
NAT,PortForwarding4,PortForwarding6 Forwarding name | name proto hostip hostport guestip guestport |
Hardware UART,Uart - | | Port
UART,Uart Port slot | slot enabled IOBase IOAddress IRQ path server hostMode uartType |
Hardware LPT,Lpt - | | Port
LPT,Lpt Port slot | slot enabled IOBase IRQ path |
Hardware AudioAdapter - | controller codec driver enabled enabledIn enabledOut useDefault | Property
Hardware,Global SharedFolders - | | SharedFolder
SharedFolders SharedFolder name | name hostPath writable autoMount autoMountPoint symlinkPolicy |
Hardware Guest - | memoryBalloonSize MemoryBalloonSize |
Hardware GuestProperties - | | GuestProperty
GuestProperties GuestProperty name | name value timestamp flags |
Hardware IO - | | IoCache BandwidthGroups
IO IoCache - | enabled size |
IO BandwidthGroups - | | BandwidthGroup
BandwidthGroups BandwidthGroup name | name type maxBytesPerSec maxMbPerSec |
Machine,Snapshot,Hardware StorageControllers - | | StorageController
StorageControllers StorageController name | name type PortCount Instance useHostIOCache Bootable IDE0MasterEmulationPort IDE0SlaveEmulationPort IDE1MasterEmulationPort IDE1SlaveEmulationPort | AttachedDevice
StorageController AttachedDevice port+device | type nonrotational discard passthrough tempeject hotpluggable port device bandwidthGroup | Image HostDrive
Hardware SATAController - | enabled PortCount useHostIOCache IDE0MasterEmulationPort IDE0SlaveEmulationPort IDE1MasterEmulationPort IDE1SlaveEmulationPort |
Machine,Snapshot HardDiskAttachments - | | HardDiskAttachment
HardDiskAttachments HardDiskAttachment # | hardDisk bus channel device |
VirtualBox Global - | | ExtraData MachineRegistry MediaRegistry DiskRegistry NetserviceRegistry SharedFolders USBDeviceFilters SystemProperties PlatformProperties
Global MachineRegistry - | | MachineEntry
MachineRegistry MachineEntry uuid | uuid src |
Global NetserviceRegistry - | | DHCPServers NATNetworks HostOnlyNetworks
NetserviceRegistry DHCPServers - | | DHCPServer
DHCPServers DHCPServer networkName | networkName IPAddress networkMask lowerIP upperIP enabled | Options Config Group
DHCPServer Group name | name secMinLeaseTime secDefaultLeaseTime secMaxLeaseTime forcedOptions suppressedOptions | Option Condition
Group Condition # | inclusive type value |
DHCPServer Options - | secMinLeaseTime secDefaultLeaseTime secMaxLeaseTime forcedOptions suppressedOptions | Option
DHCPServer Config MACAddress+vm-name+slot | MACAddress vm-name slot fixedAddress secMinLeaseTime secDefaultLeaseTime secMaxLeaseTime forcedOptions suppressedOptions | Option
Options,Config,Group Option name | name value encoding |
NetserviceRegistry NATNetworks - | | NATNetwork
NATNetworks NATNetwork networkName | networkName network ipv6 ipv6prefix advertiseDefaultIPv6Route needDhcp enabled loopback6 | PortForwarding4 PortForwarding6 Mappings
NATNetwork PortForwarding4,PortForwarding6 - | | Forwarding
NATNetwork Mappings - | | Loopback4
Mappings Loopback4 address | address offset |
NetserviceRegistry HostOnlyNetworks - | | HostOnlyNetwork
HostOnlyNetworks HostOnlyNetwork name | name mask ipLower ipUpper id enabled |
Global USBDeviceFilters - | | DeviceFilter
Global SystemProperties - | defaultMachineFolder LoggingLevel defaultHardDiskFormat VRDEAuthLibrary remoteDisplayAuthLibrary webServiceAuthLibrary defaultVRDEExtPack defaultCryptoExtPack LogHistoryCount autostartDatabasePath defaultFrontend exclusiveHwVirt proxyMode proxyUrl LanguageId |
Global PlatformProperties - | exclusiveHwVirt |
"#;

/// Layout moves between settings versions: (parent, generated element,
/// original element, renamed). A renamed element (BIOS became Firmware in
/// 1.20) hands over all its content when the new layout no longer has it.
/// Otherwise the generated element only collects the original's known
/// children (CPU and friends moved from Hardware into Platform in 1.20).
const ALIASES: &[(&str, &str, &str, bool)] = &[
    ("Machine", "Platform", "Hardware", false),
    ("Snapshot", "Platform", "Hardware", false),
    ("Hardware", "Firmware", "BIOS", true),
];

/// (parent, element) -> where the original may hold it one level up.
const LIFTED: &[(&str, &str)] = &[("Hardware", "StorageControllers")];

type Table = HashMap<&'static str, HashMap<&'static str, Spec>>;

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut map: Table = HashMap::new();
        for line in TABLE.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let mut cols = line.split('|');
            let head: Vec<&'static str> = cols.next().unwrap_or("").split_whitespace().collect();
            let attrs: Vec<&'static str> = cols.next().unwrap_or("").split_whitespace().collect();
            let children: Vec<&'static str> = cols.next().unwrap_or("").split_whitespace().collect();
            let flags: Vec<&'static str> = cols.next().unwrap_or("").split_whitespace().collect();
            let [parents, names, key] = head[..] else { panic!("bad schema line: {line}") };
            let key = match key {
                "-" => Key::Single,
                "#" => Key::Index,
                k => Key::Attrs(k.split('+').collect()),
            };
            for p in parents.split(',') {
                let p = if p == "@root" { "" } else { p };
                for n in names.split(',') {
                    map.entry(p).or_default().insert(
                        n,
                        Spec {
                            key: key.clone(),
                            attrs: attrs.clone(),
                            children: children.clone(),
                            no_resurrect: flags.contains(&"noresurrect"),
                            text: flags.contains(&"text"),
                        },
                    );
                }
            }
        }
        map
    })
}

fn spec(parent: &str, name: &str) -> Option<&'static Spec> {
    table().get(parent)?.get(name)
}

fn match_key(spec: &Spec, e: &Element, nth: usize) -> Vec<String> {
    match &spec.key {
        Key::Single => Vec::new(),
        Key::Index => vec![nth.to_string()],
        Key::Attrs(a) => a.iter().map(|k| e.attr(k).unwrap_or("").to_string()).collect(),
    }
}

/// Merge the unknown parts of `orig` into the regenerated `built`.
/// Both must be the same document root.
pub fn merge_document(built: &mut Element, orig: &Element) {
    let mut consumed = HashSet::new();
    merge(built, orig, "", &mut consumed, false);
}

/// Merge an element whose parent is `parent`. With `alias`, `orig` stands in
/// for an element the layout moved; only its known children are taken.
fn merge(built: &mut Element, orig: &Element, parent: &str, consumed: &mut HashSet<*const Element>, alias: bool) {
    let Some(spec) = spec(parent, &built.name) else { return };
    consumed.insert(orig as *const Element);

    if !alias {
        for (k, v) in &orig.attrs {
            if !spec.attrs.contains(&k.as_str()) && !built.has_attr(k) {
                built.attrs.push((k.clone(), v.clone()));
            }
        }
    }

    let name = built.name.clone();
    // Key every generated child element.
    let mut built_keys: Vec<Option<(String, Vec<String>)>> = Vec::with_capacity(built.children.len());
    let mut counts: HashMap<String, usize> = HashMap::new();
    for n in &built.children {
        built_keys.push(match n {
            Node::Element(c) => spec_of_child(&name, &c.name).map(|s| {
                let nth = counts.entry(c.name.clone()).or_default();
                let key = match_key(s, c, *nth);
                *nth += 1;
                (c.name.clone(), key)
            }),
            _ => None,
        });
    }
    let mut matched = vec![false; built.children.len()];

    for i in 0..built.children.len() {
        let Node::Element(gc) = &built.children[i] else { continue };
        let Some(&(_, _, from, renamed)) = ALIASES.iter().find(|(p, n, _, _)| *p == name && *n == gc.name) else {
            continue;
        };
        let applies = if renamed { built.child(from).is_none() } else { orig.child(&gc.name).is_none() };
        let Some(src) = orig.child(from).filter(|_| !alias && applies) else { continue };
        if let Node::Element(gc) = &mut built.children[i] {
            merge(gc, src, &name, consumed, !renamed);
        }
    }

    // Insertions: (anchor = index of preceding matched generated child, node).
    let mut inserts: Vec<(Option<usize>, Node)> = Vec::new();
    let mut anchor: Option<usize> = None;
    let mut orig_counts: HashMap<&str, usize> = HashMap::new();
    for node in &orig.children {
        match node {
            Node::Element(oc) => {
                let Some(cspec) = spec_of_child(&name, &oc.name) else {
                    if !alias {
                        inserts.push((anchor, node.clone()));
                    }
                    continue;
                };
                let nth = orig_counts.entry(oc.name.as_str()).or_default();
                let key = match_key(cspec, oc, *nth);
                *nth += 1;
                let hit = (0..built.children.len()).find(|&i| {
                    !matched[i] && built_keys[i].as_ref().is_some_and(|(n, k)| *n == oc.name && *k == key)
                });
                if let Some(i) = hit {
                    matched[i] = true;
                    if let Node::Element(gc) = &mut built.children[i] {
                        merge(gc, oc, &name, consumed, false);
                    }
                    anchor = Some(i);
                } else if !alias && !consumed.contains(&(oc as *const Element))
                    && let Some(rest) = leftovers(oc, &name, consumed) {
                        inserts.push((anchor, Node::Element(rest)));
                    }
            }
            Node::Comment(_) | Node::ProcessingInstruction(_) if !alias => inserts.push((anchor, node.clone())),
            Node::Text(t) if !alias && !spec.text && built.has_element_children() && !t.trim().is_empty() => {
                inserts.push((anchor, node.clone()))
            }
            _ => {}
        }
    }

    if inserts.is_empty() {
        return;
    }
    let old = std::mem::take(&mut built.children);
    let mut out = Vec::with_capacity(old.len() + inserts.len());
    let mut ins = inserts.into_iter().peekable();
    while let Some((None, _)) = ins.peek() {
        out.push(ins.next().expect("peeked").1);
    }
    let mut pending: Vec<(Option<usize>, Node)> = ins.collect();
    for (i, n) in old.into_iter().enumerate() {
        out.push(n);
        pending.retain(|(a, node)| {
            if *a == Some(i) {
                out.push(node.clone());
                false
            } else {
                true
            }
        });
    }
    out.extend(pending.into_iter().map(|(_, n)| n));
    built.children = out;
}

fn spec_of_child(parent: &str, child: &str) -> Option<&'static Spec> {
    spec(parent, child)
}

/// Unknown content of a known element that the writer did not produce:
/// unknown attributes (plus its match keys) and unknown or leftover
/// children. `None` when nothing unknown remains or recreating it would
/// change meaning.
fn leftovers(e: &Element, parent: &str, consumed: &HashSet<*const Element>) -> Option<Element> {
    let spec = spec(parent, &e.name)?;
    if spec.no_resurrect || !matches!(spec.key, Key::Single) {
        return None;
    }
    let mut out = Element::new(e.name.clone());
    let mut unknown = false;
    for (k, v) in &e.attrs {
        if !spec.attrs.contains(&k.as_str()) {
            out.attrs.push((k.clone(), v.clone()));
            unknown = true;
        }
    }
    for n in &e.children {
        match n {
            Node::Element(c) => {
                if spec_of_child(&e.name, &c.name).is_none() {
                    out.children.push(n.clone());
                    unknown = true;
                } else if !consumed.contains(&(c as *const Element))
                    && let Some(r) = leftovers(c, &e.name, consumed) {
                        out.children.push(Node::Element(r));
                        unknown = true;
                    }
            }
            Node::Comment(_) => out.children.push(n.clone()),
            _ => {}
        }
    }
    unknown.then_some(out)
}

/// Before merging, move elements a newer layout relocated (`LIFTED`) so the
/// original has them where the generated document puts them.
pub fn relocate_for_layout(orig: &mut Element, built: &Element) {
    fn walk(orig: &mut Element, built: &Element) {
        for (p, n) in LIFTED {
            if orig.name != built.name {
                continue;
            }
            // `orig` is the grandparent level (Machine or Snapshot).
            let built_has = built.child(p).is_some_and(|g| g.child(n).is_some());
            let orig_has_up = orig.child(n).is_some();
            let orig_has_down = orig.child(p).is_some_and(|o| o.child(n).is_some());
            if built_has && orig_has_up && !orig_has_down
                && let Some(idx) = orig.children.iter().position(|c| matches!(c, Node::Element(e) if e.name == *n)) {
                    let moved = orig.children.remove(idx);
                    if let Some(target) = orig.child_mut(p) {
                        target.children.push(moved);
                    }
                }
        }
        // Recurse through matching Snapshot trees and the Machine element.
        for gc in built.elements() {
            if !matches!(gc.name.as_str(), "Machine" | "Snapshot" | "Snapshots") {
                continue;
            }
            let uuid = gc.attr("uuid");
            if let Some(oc) = orig.elements_mut().find(|o| o.name == gc.name && o.attr("uuid") == uuid) {
                walk(oc, gc);
            }
        }
    }
    walk(orig, built);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn schema_parses() {
        assert!(spec("Hardware", "Memory").is_some());
        assert!(spec("Machine", "Hardware").is_some());
        assert!(spec("Snapshots", "Snapshot").is_some());
        assert!(spec("", "VirtualBox").is_some());
    }

    #[test]
    fn every_listed_child_has_a_spec() {
        let all = || table().iter().flat_map(|(p, m)| m.iter().map(move |(n, s)| (*p, *n, s)));
        for (_, name, s) in all() {
            for c in &s.children {
                assert!(spec(name, c).is_some(), "{name}/{c} listed but not specified");
            }
        }
        for (parent, name, _) in all() {
            if parent.is_empty() {
                continue;
            }
            let listed = all().any(|(_, n, s)| n == parent && s.children.contains(&name));
            assert!(listed, "{parent}/{name} specified but no {parent} lists it");
        }
    }

    #[test]
    fn keeps_unknown_attrs_and_elements() {
        let orig = parse(
            r#"<VirtualBox version="1.19-linux" extra="x"><Machine uuid="{1}" name="a" future="y"><Teleporter enabled="false"/><Hardware><Memory RAMSize="10" weird="1"/><TrustedPlatformModule type="v2_0"/></Hardware></Machine></VirtualBox>"#,
        )
        .unwrap()
        .root;
        let mut built = parse(r#"<VirtualBox version="1.19-linux"><Machine uuid="{1}" name="a"><Hardware><Memory RAMSize="12"/></Hardware></Machine></VirtualBox>"#)
            .unwrap()
            .root;
        merge_document(&mut built, &orig);
        let m = built.child("Machine").unwrap();
        assert_eq!(built.attr("extra"), Some("x"));
        assert_eq!(m.attr("future"), Some("y"));
        assert!(m.child("Teleporter").is_some());
        let hw = m.child("Hardware").unwrap();
        assert_eq!(hw.child("Memory").unwrap().attr("RAMSize"), Some("12"));
        assert_eq!(hw.child("Memory").unwrap().attr("weird"), Some("1"));
        assert!(hw.child("TrustedPlatformModule").is_some());
        // Teleporter sits before Hardware as in the original.
        let names: Vec<_> = m.elements().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Teleporter", "Hardware"]);
    }

    #[test]
    fn leftover_unknown_content_survives_default_omission() {
        let orig = parse(r#"<VirtualBox><Machine><Hardware><Display VRAMSize="16" future="1"/></Hardware></Machine></VirtualBox>"#).unwrap().root;
        let mut built = parse(r#"<VirtualBox><Machine><Hardware/></Machine></VirtualBox>"#).unwrap().root;
        merge_document(&mut built, &orig);
        let d = built.child("Machine").unwrap().child("Hardware").unwrap().child("Display").unwrap();
        assert_eq!(d.attrs, vec![("future".to_string(), "1".to_string())]);
    }

    #[test]
    fn removed_list_items_drop_their_unknowns() {
        let orig = parse(r#"<VirtualBox><Machine><ExtraData><ExtraDataItem name="a" value="1" x="2"/></ExtraData></Machine></VirtualBox>"#).unwrap().root;
        let mut built = parse(r#"<VirtualBox><Machine/></VirtualBox>"#).unwrap().root;
        merge_document(&mut built, &orig);
        assert!(built.child("Machine").unwrap().children.is_empty());
    }
}
