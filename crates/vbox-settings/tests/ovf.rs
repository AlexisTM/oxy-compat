// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::fs;
use std::path::{Path, PathBuf};

use vbox_model::enums::*;
use vbox_model::storage::{Attachment, StorageController};
use vbox_model::{Machine, Uuid};
use vbox_settings::ovf::*;

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(name)
}

fn read_sample(name: &str) -> String {
    fs::read_to_string(sample(name)).unwrap()
}

fn strip_vbox_machine(text: &str) -> String {
    let start = text.find("<vbox:Machine").expect("has vbox:Machine");
    let end = text.find("</vbox:Machine>").expect("closes vbox:Machine") + "</vbox:Machine>".len();
    format!("{}{}", &text[..start], &text[end..])
}

fn keep_macs() -> ImportOptions {
    ImportOptions { macs: MacImportPolicy::KeepAll, ..ImportOptions::default() }
}

fn ctrl<'a>(m: &'a Machine, name: &str) -> &'a StorageController {
    m.hardware
        .controller(name)
        .unwrap_or_else(|| panic!("controller {name} missing: {:?}", m.hardware.storage_controllers))
}

fn uuid(s: &str) -> Uuid {
    Uuid::parse_str(s).unwrap()
}

#[test]
fn ovf09_sample() {
    let d = parse_descriptor(&read_sample("two-disks-0.9.ovf")).unwrap();
    assert_eq!(d.version, OvfVersion::V0_9);
    assert_eq!(d.files.len(), 2);
    assert_eq!(d.disks.len(), 2);
    assert_eq!(d.disks[0].capacity, 2_147_483_648);
    assert_eq!(d.disks[0].populated_size, Some(734_003_200));
    assert_eq!(d.disks[0].href.as_deref(), Some("shop-0.vmdk"));
    assert_eq!(d.disks[0].file_size, Some(1_048_576));
    assert_eq!(d.disks[1].capacity, 4_294_967_296);
    assert_eq!(d.disks[0].format, "VMDK");
    assert_eq!(d.networks[0].name, "Shop floor");

    assert_eq!(d.systems.len(), 1);
    let s = &d.systems[0];
    assert!(!s.vbox_machine);
    assert_eq!(s.id, "shop");
    assert_eq!(s.cim_os_type, Some(101));
    let m = &s.machine;
    assert_eq!(m.name, "shop");
    assert_eq!(m.os_type, "Linux26_64");
    assert_eq!(m.hardware.cpu.count, 1);
    assert_eq!(m.hardware.memory.size_mb, 192);
    assert_eq!(m.description.trim(), "Stock and orders.");
    assert_eq!(m.hardware.storage_controllers.len(), 1);
    let scsi = ctrl(m, "SCSI");
    assert_eq!(scsi.kind, StorageControllerType::LsiLogic);
    assert_eq!(scsi.attachments.len(), 2);
    assert_eq!((scsi.attachments[0].port, scsi.attachments[1].port), (0, 1));

    assert_eq!(s.disks.len(), 2);
    for (r, att) in s.disks.iter().zip(&scsi.attachments) {
        assert_eq!(att.medium, Some(r.medium));
        let medium = m.media.hard_disks.iter().find(|x| x.uuid == r.medium).unwrap();
        assert_eq!(Some(&medium.location), r.href.as_ref());
        assert_eq!(medium.format, "VMDK");
    }
    let nics: Vec<_> = m.hardware.network_adapters.iter().filter(|a| a.enabled).collect();
    assert_eq!(nics.len(), 1);
    assert_eq!(nics[0].attachment, NetworkAttachmentType::Bridged);
    assert_eq!(nics[0].kind, NetworkAdapterType::Am79C970A);
    assert!(m.hardware.usb.controllers.is_empty());
    assert!(!m.hardware.audio.enabled);
}

#[test]
fn ovf09_import_without_disk_files_fails() {
    let err = import_ovf(&sample("two-disks-0.9.ovf")).unwrap_err();
    assert!(err.to_string().contains("missing from the package"), "{err}");
}

#[test]
fn ovf10_vbox_machine_sample() {
    let d = parse_descriptor_with(&read_sample("vbox-machine.ovf"), &keep_macs()).unwrap();
    assert_eq!(d.version, OvfVersion::V1_0);
    let s = &d.systems[0];
    assert!(s.vbox_machine);
    assert_eq!(s.cim_os_type, Some(67));
    let m = &s.machine;
    assert_eq!(m.name, "Front desk");
    assert_eq!(m.os_type, "WindowsXP");
    assert_eq!(m.uuid, uuid("0b000000-0000-4000-8000-000000000003"));
    assert_eq!(m.hardware.memory.size_mb, 700);
    assert_eq!(m.hardware.cpu.count, 1);
    assert_eq!(m.hardware.display.vram_mb, 20);
    assert_eq!(m.hardware.shared_folders.len(), 1);
    assert!(m.hardware.audio.enabled);
    assert_eq!(m.hardware.network_adapters[0].mac_address, "0800270A0B0C");

    let ide = ctrl(m, "IDE Controller");
    assert_eq!(ide.kind, StorageControllerType::Piix3);
    let a = ide.attachment(0, 0).unwrap();
    let b = ide.attachment(0, 1).unwrap();
    let dvd = ide.attachment(1, 0).unwrap();
    assert_eq!(a.medium, Some(uuid("0b000000-0000-4000-8000-0000000000e1")));
    assert_eq!(b.medium, Some(uuid("0b000000-0000-4000-8000-0000000000e2")));
    assert_eq!(dvd.kind, DeviceType::Dvd);
    assert_eq!(dvd.medium, None);
    assert_eq!(ctrl(m, "Floppy Controller").attachments[0].kind, DeviceType::Floppy);

    assert_eq!(s.disks.len(), 2);
    assert_eq!(s.disks[0].href.as_deref(), Some("Front desk system.vmdk"));
    assert_eq!(s.disks[0].capacity, 10_737_418_240);
    assert_eq!(s.disks[0].file_size, Some(5_000_000_000));
    assert_eq!(s.disks[0].format_uri, FORMAT_VMDK_STREAM);
    assert_eq!(s.disks[0].medium, a.medium.unwrap());
    assert_eq!(s.disks[1].medium, b.medium.unwrap());
    let locs: Vec<_> = m.media.hard_disks.iter().map(|x| (x.uuid, x.location.as_str())).collect();
    assert_eq!(locs, vec![(a.medium.unwrap(), "Front desk system.vmdk"), (b.medium.unwrap(), "data.vmdk")]);

    let fresh = parse_descriptor(&read_sample("vbox-machine.ovf")).unwrap();
    assert_ne!(fresh.systems[0].machine.hardware.network_adapters[0].mac_address, "0800270A0B0C");
}

#[test]
fn ovf10_generic_path() {
    let text = strip_vbox_machine(&read_sample("vbox-machine.ovf"));
    let d = parse_descriptor(&text).unwrap();
    let s = &d.systems[0];
    assert!(!s.vbox_machine);
    let m = &s.machine;
    assert_eq!(m.name, "Front desk");
    assert_eq!(m.os_type, "WindowsXP");
    assert_eq!(m.hardware.memory.size_mb, 700);
    assert_eq!(m.hardware.cpu.count, 1);
    assert!(m.hardware.firmware.ioapic);
    assert_eq!(m.profile, HardwareProfile::Compat);

    let ide = ctrl(m, "IDE");
    assert_eq!(ide.kind, StorageControllerType::Piix3);
    assert_eq!(ide.attachment(0, 0).unwrap().medium, Some(uuid("0b000000-0000-4000-8000-0000000000e1")));
    assert_eq!(ide.attachment(0, 1).unwrap().medium, Some(uuid("0b000000-0000-4000-8000-0000000000e2")));
    let dvd = ide.attachment(1, 0).unwrap();
    assert_eq!((dvd.kind, dvd.medium), (DeviceType::Dvd, None));
    let floppy = ctrl(m, "Floppy");
    assert_eq!(floppy.kind, StorageControllerType::I82078);
    assert_eq!(m.hardware.storage_controllers.len(), 2);

    assert_eq!(m.hardware.usb.controllers.len(), 1);
    assert_eq!(m.hardware.usb.controllers[0].kind, UsbControllerType::Ohci);
    assert!(m.hardware.audio.enabled);
    assert_eq!(m.hardware.audio.controller, AudioControllerType::Ac97);
    assert_eq!(s.sound_card.as_deref(), Some("ensoniq1371"));
    let nics: Vec<_> = m.hardware.network_adapters.iter().filter(|a| a.enabled).collect();
    assert_eq!(nics.len(), 1);
    assert_eq!((nics[0].slot, nics[0].attachment), (0, NetworkAttachmentType::Nat));
    assert_eq!(nics[0].kind, NetworkAdapterType::Am79C973);
    assert_eq!(m.media.hard_disks.len(), 2);
}

#[test]
fn ovf10_nodisks_sample() {
    let d = parse_descriptor(&read_sample("no-disks.ovf")).unwrap();
    assert_eq!(d.version, OvfVersion::V1_0);
    assert!(d.files.is_empty());
    assert!(d.disks.is_empty());
    let s = &d.systems[0];
    assert!(s.vbox_machine);
    assert!(s.disks.is_empty());
    assert_eq!(s.machine.name, "Kiosk");
    assert_eq!(s.machine.os_type, "WindowsXP");
    assert_eq!(s.machine.hardware.memory.size_mb, 300);
    assert!(s.machine.media.hard_disks.is_empty());
    assert!(s.machine.hardware.audio.enabled);
}

#[test]
fn cim_os_mapping_both_ways() {
    assert_eq!(cim_os_type("Ubuntu_64", true), 94);
    assert_eq!(cim_os_type("WindowsXP", false), 67);
    assert_eq!(cim_os_type("WindowsXP", true), 71);
    assert_eq!(cim_os_type("NoSuchOS", true), 102);
    assert_eq!(vbox_os_type(67, ""), "WindowsXP");
    assert_eq!(vbox_os_type(1, "Microsoft Windows 7 Professional"), "Windows7");
    assert_eq!(vbox_os_type(102, "Ubuntu Linux"), "Ubuntu_64");
    assert_eq!(vbox_os_type(9999, ""), "Other");
}

const HANDMADE: &str = r#"<?xml version="1.0"?>
<Envelope ovf:version="1.0" xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData">
  <References>
    <File ovf:href="a.vmdk" ovf:id="f1"/>
    <File ovf:href="b.iso" ovf:id="f2" ovf:size="2048"/>
  </References>
  <DiskSection>
    <Info>disks</Info>
    <Disk ovf:capacity="20" ovf:capacityAllocationUnits="byte * 2^30" ovf:diskId="d1" ovf:fileRef="f1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/>
    <Disk ovf:capacity="2048" ovf:diskId="cd" ovf:fileRef="f2" ovf:format="http://www.ecma-international.org/publications/standards/Ecma-119.htm"/>
    <Disk ovf:capacity="1" ovf:capacityAllocationUnits="byte * 2^20" ovf:diskId="blank" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/>
  </DiskSection>
  <VirtualSystemCollection ovf:id="coll">
    <Info>two machines</Info>
    <VirtualSystem ovf:id="first">
      <Info>vm</Info>
      <ProductSection><Info>p</Info><Product>Prod</Product><Vendor>Acme</Vendor><Version>2.0</Version></ProductSection>
      <EulaSection><Info>e</Info><License>Be nice.</License></EulaSection>
      <OperatingSystemSection ovf:id="94"><Info>os</Info><Description>Ubuntu</Description></OperatingSystemSection>
      <VirtualHardwareSection>
        <Info>hw</Info>
        <System><vssd:VirtualSystemType>vmx-07</vssd:VirtualSystemType></System>
        <Item><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>4</rasd:VirtualQuantity></Item>
        <Item><rasd:AllocationUnits>byte * 2^30</rasd:AllocationUnits><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>2</rasd:VirtualQuantity></Item>
        <Item><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceSubType>lsilogicsas</rasd:ResourceSubType><rasd:ResourceType>6</rasd:ResourceType></Item>
        <Item><rasd:InstanceID>4</rasd:InstanceID><rasd:ResourceSubType>NVMe</rasd:ResourceSubType><rasd:ResourceType>20</rasd:ResourceType></Item>
        <Item><rasd:InstanceID>5</rasd:InstanceID><rasd:ResourceSubType>vmware.sata.ahci</rasd:ResourceSubType><rasd:ResourceType>20</rasd:ResourceType></Item>
        <Item><rasd:AddressOnParent>2</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/d1</rasd:HostResource><rasd:InstanceID>6</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
        <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/blank</rasd:HostResource><rasd:InstanceID>7</rasd:InstanceID><rasd:Parent>4</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
        <Item><rasd:AddressOnParent>1</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/cd</rasd:HostResource><rasd:InstanceID>8</rasd:InstanceID><rasd:Parent>5</rasd:Parent><rasd:ResourceType>16</rasd:ResourceType></Item>
        <Item><rasd:Connection>VM Network</rasd:Connection><rasd:InstanceID>9</rasd:InstanceID><rasd:ResourceSubType>E1000</rasd:ResourceSubType><rasd:ResourceType>10</rasd:ResourceType></Item>
        <Item><rasd:Connection>HostOnly</rasd:Connection><rasd:InstanceID>10</rasd:InstanceID><rasd:ResourceSubType>virtio-net</rasd:ResourceSubType><rasd:ResourceType>10</rasd:ResourceType></Item>
        <Item ovf:required="false"><rasd:InstanceID>11</rasd:InstanceID><rasd:ResourceType>24</rasd:ResourceType></Item>
      </VirtualHardwareSection>
    </VirtualSystem>
    <VirtualSystem ovf:id="second">
      <Info>vm</Info>
      <AnnotationSection><Info>a</Info><Annotation>Second one</Annotation></AnnotationSection>
      <OperatingSystemSection ovf:id="1"><Info>os</Info><Description>Debian GNU/Linux</Description></OperatingSystemSection>
      <VirtualHardwareSection>
        <Info>hw</Info>
        <Item><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>1</rasd:VirtualQuantity></Item>
        <Item><rasd:AllocationUnits>MB</rasd:AllocationUnits><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>512</rasd:VirtualQuantity></Item>
        <Item><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceSubType>VirtioSCSI</rasd:ResourceSubType><rasd:ResourceType>6</rasd:ResourceType></Item>
        <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>/disk/d1</rasd:HostResource><rasd:InstanceID>4</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
      </VirtualHardwareSection>
    </VirtualSystem>
  </VirtualSystemCollection>
</Envelope>
"#;

#[test]
fn ovf10_generic_collection_units_and_controllers() {
    let d = parse_descriptor(HANDMADE).unwrap();
    assert_eq!(d.disk("d1").unwrap().capacity, 20 << 30);
    assert_eq!(d.disk("blank").unwrap().capacity, 1 << 20);
    assert_eq!(d.disk("blank").unwrap().href, None);
    assert_eq!(d.disk("cd").unwrap().format, "RAW");
    assert_eq!(d.systems.len(), 2);

    let s = &d.systems[0];
    let m = &s.machine;
    assert_eq!(s.product.product, "Prod");
    assert_eq!(s.product.vendor, "Acme");
    assert_eq!(s.license.as_deref(), Some("Be nice."));
    assert_eq!(s.virtual_system_type, "vmx-07");
    assert_eq!(m.os_type, "Ubuntu_64");
    assert_eq!(m.hardware.cpu.count, 4);
    assert_eq!(m.hardware.memory.size_mb, 2048);
    let names: Vec<_> = m.hardware.storage_controllers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["SATA", "SAS", "NVMe"]);
    let sas = ctrl(m, "SAS");
    assert_eq!(sas.kind, StorageControllerType::LsiLogicSas);
    assert_eq!(sas.attachments[0].port, 2);
    assert_eq!(ctrl(m, "NVMe").kind, StorageControllerType::NVMe);
    let cd = ctrl(m, "SATA").attachment(1, 0).unwrap();
    assert_eq!(cd.kind, DeviceType::Dvd);
    let iso = m.media.dvd_images.iter().find(|x| Some(x.uuid) == cd.medium).unwrap();
    assert_eq!(iso.location, "b.iso");
    let blank = m.media.hard_disks.iter().find(|x| Some(x.uuid) == ctrl(m, "NVMe").attachments[0].medium).unwrap();
    assert_eq!(blank.location, "blank.vmdk");
    assert_eq!(s.disks.len(), 3);

    let nics: Vec<_> = m.hardware.network_adapters.iter().filter(|a| a.enabled).collect();
    assert_eq!(nics.len(), 2);
    assert_eq!((nics[0].kind, nics[0].attachment), (NetworkAdapterType::I82545EM, NetworkAttachmentType::Bridged));
    assert_eq!((nics[1].kind, nics[1].attachment), (NetworkAdapterType::Virtio, NetworkAttachmentType::HostOnly));

    let s2 = &d.systems[1];
    assert_eq!(s2.machine.os_type, "Debian");
    assert_eq!(s2.machine.description, "Second one");
    assert_eq!(s2.machine.hardware.memory.size_mb, 512);
    assert_eq!(ctrl(&s2.machine, "VirtioSCSI").kind, StorageControllerType::VirtioScsi);
    assert_eq!(s2.disks[0].medium, s.disks.iter().find(|r| r.disk_id == "d1").unwrap().medium);
}

#[test]
fn rejects_required_unknown_resource_and_bad_href() {
    let unknown = HANDMADE.replace(
        r#"<Item ovf:required="false"><rasd:InstanceID>11</rasd:InstanceID>"#,
        r#"<Item><rasd:InstanceID>11</rasd:InstanceID>"#,
    );
    assert!(parse_descriptor(&unknown).unwrap_err().to_string().contains("unknown required resource type 24"));
    let escape = HANDMADE.replace(r#"ovf:href="a.vmdk""#, r#"ovf:href="../etc/passwd""#);
    assert!(parse_descriptor(&escape).unwrap_err().to_string().contains("outside the package"));
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    machine: Machine,
    disks: Vec<ExportDisk>,
    a: Uuid,
    b: Uuid,
}

fn fake_vmdk(sectors: u64, marker: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; 512];
    v[..4].copy_from_slice(b"KDMV");
    v[4..8].copy_from_slice(&1u32.to_le_bytes());
    v[12..20].copy_from_slice(&sectors.to_le_bytes());
    v.extend_from_slice(marker);
    v.extend(std::iter::repeat_n(0xabu8, 3000));
    v
}

fn fake_vdi(bytes: u64, marker: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; 512];
    v[0x40..0x44].copy_from_slice(&0xbeda_107fu32.to_le_bytes());
    v[0x44..0x48].copy_from_slice(&0x0001_0001u32.to_le_bytes());
    v[0x170..0x178].copy_from_slice(&bytes.to_le_bytes());
    v.extend_from_slice(marker);
    v.extend(std::iter::repeat_n(0x5au8, 5000));
    v
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let src = root.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("system.vmdk"), fake_vmdk(2048, b"MARKER-DISK-A")).unwrap();
    fs::write(src.join("data.vdi"), fake_vdi(4 << 20, b"MARKER-DISK-B")).unwrap();

    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let mut m = Machine::new("rt-vm", "Ubuntu_64", HardwareProfile::Compat);
    m.description = "round trip".into();
    m.hardware.cpu.count = 2;
    m.hardware.firmware.ioapic = true;
    m.hardware.memory.size_mb = 2048;
    let mut sata = StorageController::new("SATA", StorageControllerType::IntelAhci);
    sata.port_count = 2;
    sata.attachments.push(Attachment::disk(0, 0, a));
    sata.attachments.push(Attachment::disk(1, 0, b));
    let mut ide = StorageController::new("IDE", StorageControllerType::Piix4);
    ide.attachments.push(Attachment::dvd(1, 0, None));
    m.hardware.storage_controllers = vec![ide, sata];
    let nic1 = &mut m.hardware.network_adapters[1];
    nic1.enabled = true;
    nic1.kind = NetworkAdapterType::Virtio;
    nic1.attachment = NetworkAttachmentType::Bridged;
    nic1.bridged_interface = "eth0".into();
    m.hardware.audio.enabled = true;

    let disks = vec![
        ExportDisk { medium: a, source: src.join("system.vmdk"), capacity: None },
        ExportDisk { medium: b, source: src.join("data.vdi"), capacity: None },
    ];
    Fixture { _dir: dir, root, machine: m, disks, a, b }
}

fn assert_same_machine(orig: &Machine, got: &Machine) {
    assert_eq!(got.name, orig.name);
    assert_eq!(got.uuid, orig.uuid);
    assert_eq!(got.os_type, orig.os_type);
    assert_eq!(got.description, orig.description);
    assert_eq!(got.hardware.cpu.count, orig.hardware.cpu.count);
    assert_eq!(got.hardware.memory.size_mb, orig.hardware.memory.size_mb);
    assert_eq!(got.hardware.storage_controllers, orig.hardware.storage_controllers);
    assert_eq!(got.hardware.network_adapters, orig.hardware.network_adapters);
    assert_eq!(got.hardware.audio, orig.hardware.audio);
    assert_eq!(got.hardware.usb, orig.hardware.usb);
}

fn assert_disk_mapping(f: &Fixture, s: &VirtualSystem) {
    let m = &s.machine;
    let locs: Vec<_> = m.media.hard_disks.iter().map(|x| (x.uuid, x.location.as_str(), x.format.as_str())).collect();
    assert_eq!(locs, vec![(f.a, "rt-vm-disk001.vmdk", "VMDK"), (f.b, "rt-vm-disk002.vdi", "VDI")]);
    assert_eq!(s.disks.len(), 2);
    assert_eq!((s.disks[0].medium, s.disks[0].capacity), (f.a, 2048 * 512));
    assert_eq!((s.disks[1].medium, s.disks[1].capacity), (f.b, 4 << 20));
    assert_eq!(s.disks[0].format_uri, FORMAT_VMDK_SPARSE);
    assert_eq!(s.disks[0].file_size, Some(fs::metadata(&f.disks[0].source).unwrap().len()));
    assert_eq!((s.disks[1].controller.as_str(), s.disks[1].port), ("SATA", 1));
}

fn tar_names(path: &Path) -> Vec<String> {
    let mut ar = tar::Archive::new(fs::File::open(path).unwrap());
    ar.entries().unwrap().map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned()).collect()
}

#[test]
fn ova_round_trip() {
    let f = fixture();
    let ova = f.root.join("out/rt.ova");
    let report = export_ova(&[ExportSystem::new(&f.machine)], &f.disks, &ova, &ExportOptions::default()).unwrap();
    assert_eq!(tar_names(&ova), ["rt.ovf", "rt.mf", "rt-vm-disk001.vmdk", "rt-vm-disk002.vdi"]);
    assert_eq!(report.manifest.as_ref().unwrap().entries.len(), 3);

    let app = import_ova_with(&ova, &keep_macs()).unwrap();
    assert_eq!(app.descriptor_name, "rt.ovf");
    assert_eq!(app.descriptor.version, OvfVersion::V1_0);
    assert!(
        matches!(&app.manifest, ManifestStatus::Verified(m) if m.entries.iter().all(|e| e.algorithm == ManifestAlgorithm::Sha256))
    );
    assert_eq!(app.certificate, CertificateStatus::Absent);
    let s = &app.systems()[0];
    assert!(s.vbox_machine);
    assert_same_machine(&f.machine, &s.machine);
    assert_disk_mapping(&f, s);

    let out = f.root.join("extracted");
    let files = extract_disks(&app, &out).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(fs::read(&files[0].path).unwrap(), fs::read(&f.disks[0].source).unwrap());
    assert_eq!(fs::read(out.join("rt-vm-disk002.vdi")).unwrap(), fs::read(&f.disks[1].source).unwrap());
}

#[test]
fn ovf_directory_round_trip_with_certificate() {
    let f = fixture();
    let ovf = f.root.join("pkg/rt.ovf");
    export_ovf(&[ExportSystem::new(&f.machine)], &f.disks, &ovf, &ExportOptions::default()).unwrap();
    fs::write(f.root.join("pkg/rt.cert"), "SHA256(rt.mf)= 00\n-----BEGIN CERTIFICATE-----\n").unwrap();
    let app = import_ovf_with(&ovf, &keep_macs()).unwrap();
    assert!(matches!(app.manifest, ManifestStatus::Verified(_)));
    assert_eq!(app.certificate, CertificateStatus::NotVerified { name: "rt.cert".into() });
    assert_eq!(app.file_path("rt-vm-disk001.vmdk"), Some(f.root.join("pkg/rt-vm-disk001.vmdk")));
    assert_same_machine(&f.machine, &app.systems()[0].machine);
    assert_disk_mapping(&f, &app.systems()[0]);
}

fn corrupt(path: &Path, marker: &[u8]) {
    let mut bytes = fs::read(path).unwrap();
    let pos = bytes.windows(marker.len()).position(|w| w == marker).expect("marker present");
    bytes[pos] ^= 0xff;
    fs::write(path, bytes).unwrap();
}

#[test]
fn manifest_mismatch_detected_in_directory() {
    let f = fixture();
    let ovf = f.root.join("pkg/rt.ovf");
    export_ovf(&[ExportSystem::new(&f.machine)], &f.disks, &ovf, &ExportOptions::default()).unwrap();
    corrupt(&f.root.join("pkg/rt-vm-disk002.vdi"), b"MARKER-DISK-B");
    let err = import_ovf(&ovf).unwrap_err().to_string();
    assert!(err.contains("digest mismatch") && err.contains("rt-vm-disk002.vdi"), "{err}");
    let opts = ImportOptions { verify_manifest: false, ..ImportOptions::default() };
    assert!(matches!(import_ovf_with(&ovf, &opts).unwrap().manifest, ManifestStatus::Unverified(_)));
}

#[test]
fn manifest_mismatch_detected_in_ova() {
    let f = fixture();
    let ova = f.root.join("rt.ova");
    export_ova(&[ExportSystem::new(&f.machine)], &f.disks, &ova, &ExportOptions::default()).unwrap();
    corrupt(&ova, b"MARKER-DISK-A");
    let err = import_ova(&ova).unwrap_err().to_string();
    assert!(err.contains("digest mismatch") && err.contains("rt-vm-disk001.vmdk"), "{err}");
}

#[test]
fn sha1_and_sha256_manifests_verify() {
    for (alg, prefix) in [(ManifestAlgorithm::Sha1, "SHA1 ("), (ManifestAlgorithm::Sha256, "SHA256 (")] {
        let f = fixture();
        let ovf = f.root.join("pkg/rt.ovf");
        let opts = ExportOptions { manifest: Some(alg), ..ExportOptions::default() };
        let report = export_ovf(&[ExportSystem::new(&f.machine)], &f.disks, &ovf, &opts).unwrap();
        let mf = fs::read_to_string(f.root.join("pkg/rt.mf")).unwrap();
        assert_eq!(mf.lines().count(), 3);
        assert!(mf.lines().all(|l| l.starts_with(prefix)), "{mf}");
        match import_ovf(&ovf).unwrap().manifest {
            ManifestStatus::Verified(m) => assert!(m.entries.iter().all(|e| e.algorithm == alg)),
            other => panic!("{other:?}"),
        }

        let ovftool: String = report
            .manifest
            .unwrap()
            .entries
            .iter()
            .map(|e| format!("{}({})= {}\r\n", e.algorithm.as_str(), e.file, e.digest.to_uppercase()))
            .collect();
        fs::write(f.root.join("pkg/rt.mf"), ovftool).unwrap();
        assert!(matches!(import_ovf(&ovf).unwrap().manifest, ManifestStatus::Verified(_)));
    }
}

#[test]
fn manifest_parser_forms_and_sha512() {
    let digest = "ab".repeat(64);
    let m = parse_manifest("x.mf", &format!("SHA512 (disk (1).vmdk) = {digest}\n\nSHA1(a.ovf)= {}\n", "CD".repeat(20)))
        .unwrap();
    assert_eq!(m.entries[0].algorithm, ManifestAlgorithm::Sha512);
    assert_eq!(m.entries[0].file, "disk (1).vmdk");
    assert_eq!(m.entries[1].digest, "cd".repeat(20));
    assert!(parse_manifest("x.mf", "MD5(a)= 00").is_err());
    assert!(parse_manifest("x.mf", "SHA1(a)= 1234").is_err());
}

#[test]
fn manifest_missing_listed_file_detected() {
    let f = fixture();
    let ovf = f.root.join("pkg/rt.ovf");
    export_ovf(&[ExportSystem::new(&f.machine)], &f.disks, &ovf, &ExportOptions::default()).unwrap();
    let mut mf = fs::read_to_string(f.root.join("pkg/rt.mf")).unwrap();
    mf.push_str(&format!("SHA256 (ghost.vmdk) = {}\n", "0".repeat(64)));
    fs::write(f.root.join("pkg/rt.mf"), mf).unwrap();
    let err = import_ovf(&ovf).unwrap_err().to_string();
    assert!(err.contains("ghost.vmdk") && err.contains("not in the package"), "{err}");
}

#[test]
fn ovf20_export_reimport_and_generic_path() {
    let f = fixture();
    let ovf = f.root.join("v2/rt.ovf");
    let opts = ExportOptions { version: OvfVersion::V2_0, ..ExportOptions::default() };
    let report = export_ovf(&[ExportSystem::new(&f.machine)], &f.disks, &ovf, &opts).unwrap();
    let text = &report.plan.descriptor;
    assert!(text.contains(OVF20_NAMESPACE));
    assert!(
        text.contains("<StorageItem>") && text.contains("<sasd:HostResource>ovf:/disk/vmdisk1</sasd:HostResource>")
    );
    assert!(text.contains("<EthernetPortItem>") && text.contains("<epasd:Connection>Bridged</epasd:Connection>"));

    let app = import_ovf_with(&ovf, &keep_macs()).unwrap();
    assert_eq!(app.descriptor.version, OvfVersion::V2_0);
    assert_same_machine(&f.machine, &app.systems()[0].machine);
    assert_disk_mapping(&f, &app.systems()[0]);

    let d = parse_descriptor(&strip_vbox_machine(text)).unwrap();
    assert_eq!(d.version, OvfVersion::V2_0);
    let s = &d.systems[0];
    assert!(!s.vbox_machine);
    let m = &s.machine;
    assert_eq!(m.name, "rt-vm");
    assert_eq!(m.os_type, "Ubuntu_64");
    assert_eq!(m.description, "round trip");
    assert_eq!(m.hardware.cpu.count, 2);
    assert_eq!(m.hardware.memory.size_mb, 2048);
    let names: Vec<_> = m.hardware.storage_controllers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["IDE", "SATA"]);
    assert_eq!(ctrl(m, "IDE").kind, StorageControllerType::Piix4);
    assert_eq!(ctrl(m, "IDE").attachment(1, 0).unwrap().kind, DeviceType::Dvd);
    let sata = ctrl(m, "SATA");
    assert_eq!(sata.attachment(0, 0).unwrap().medium, Some(f.a));
    assert_eq!(sata.attachment(1, 0).unwrap().medium, Some(f.b));
    let nics: Vec<_> = m.hardware.network_adapters.iter().filter(|a| a.enabled).collect();
    assert_eq!(nics.len(), 2);
    assert_eq!((nics[0].kind, nics[0].attachment), (NetworkAdapterType::I82540EM, NetworkAttachmentType::Nat));
    assert_eq!((nics[1].kind, nics[1].attachment), (NetworkAdapterType::Virtio, NetworkAttachmentType::Bridged));
    assert!(m.hardware.audio.enabled);
    assert_eq!(m.hardware.usb.controllers.len(), 1);
    assert_disk_mapping(&f, s);
}

#[test]
fn ovf09_export_and_multi_system_collection() {
    let f = fixture();
    let opts = ExportOptions { version: OvfVersion::V0_9, ..ExportOptions::default() };
    let plan = build_export(&[ExportSystem::new(&f.machine)], &f.disks, "x.ovf", &opts).unwrap();
    assert!(plan.descriptor.contains(r#"xsi:type="ovf:VirtualSystem_Type""#));
    let d = parse_descriptor(&plan.descriptor).unwrap();
    assert_eq!(d.version, OvfVersion::V0_9);
    assert_eq!(d.systems[0].machine.hardware.memory.size_mb, 2048);

    let mut other = Machine::new("second", "WindowsXP", HardwareProfile::Compat);
    other.hardware.storage_controllers.clear();
    let both = [ExportSystem::new(&f.machine), ExportSystem::new(&other)];
    assert!(build_export(&both, &f.disks, "x.ovf", &opts).is_err());
    let plan = build_export(&both, &f.disks, "x.ovf", &ExportOptions::default()).unwrap();
    assert!(plan.descriptor.contains("<VirtualSystemCollection"));
    let d = parse_descriptor(&plan.descriptor).unwrap();
    let names: Vec<_> = d.systems.iter().map(|s| s.machine.name.as_str()).collect();
    assert_eq!(names, ["rt-vm", "second"]);
}

#[test]
fn export_requires_source_for_every_disk() {
    let f = fixture();
    let err =
        build_export(&[ExportSystem::new(&f.machine)], &f.disks[..1], "x.ovf", &ExportOptions::default()).unwrap_err();
    assert!(err.to_string().contains(&f.b.to_string()), "{err}");
}

#[test]
fn ova_first_entry_must_be_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    let ova = dir.path().join("bad.ova");
    let mut b = tar::Builder::new(fs::File::create(&ova).unwrap());
    let mut h = tar::Header::new_ustar();
    h.set_size(3);
    h.set_mode(0o644);
    b.append_data(&mut h, "disk.vmdk", &b"abc"[..]).unwrap();
    b.finish().unwrap();
    drop(b);
    let err = import_ova(&ova).unwrap_err().to_string();
    assert!(err.contains("first entry"), "{err}");
}

#[test]
fn gzip_compressed_disk_is_verified_and_inflated() {
    use std::io::Write as _;
    use sha2::Digest as _;
    let dir = tempfile::tempdir().unwrap();
    let raw = fake_vmdk(2048, b"gzip-payload");
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(&raw).unwrap();
    let gz = enc.finish().unwrap();
    fs::write(dir.path().join("disk1.vmdk"), &gz).unwrap();
    let ovf = format!(
        r#"<?xml version="1.0"?>
<Envelope ovf:version="1.0" xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData">
  <References><File ovf:href="disk1.vmdk" ovf:id="file1" ovf:size="{}" ovf:compression="gzip"/></References>
  <DiskSection><Info>d</Info><Disk ovf:capacity="1048576" ovf:diskId="vmdisk1" ovf:fileRef="file1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/></DiskSection>
  <VirtualSystem ovf:id="gz">
    <Info>vm</Info>
    <VirtualHardwareSection><Info>hw</Info>
      <Item><rasd:ElementName>cpu</rasd:ElementName><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>1</rasd:VirtualQuantity></Item>
      <Item><rasd:AllocationUnits>MegaBytes</rasd:AllocationUnits><rasd:ElementName>mem</rasd:ElementName><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>256</rasd:VirtualQuantity></Item>
      <Item><rasd:Address>0</rasd:Address><rasd:ElementName>ide</rasd:ElementName><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceType>5</rasd:ResourceType><rasd:ResourceSubType>PIIX4</rasd:ResourceSubType></Item>
      <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:ElementName>disk</rasd:ElementName><rasd:HostResource>/disk/vmdisk1</rasd:HostResource><rasd:InstanceID>4</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
    </VirtualHardwareSection>
  </VirtualSystem>
</Envelope>
"#,
        gz.len()
    );
    fs::write(dir.path().join("gz.ovf"), &ovf).unwrap();
    let hex = |d: &[u8]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mf = format!("SHA256(gz.ovf)= {}\nSHA256(disk1.vmdk)= {}\n", hex(&sha2::Sha256::digest(ovf.as_bytes())), hex(&sha2::Sha256::digest(&gz)));
    fs::write(dir.path().join("gz.mf"), mf).unwrap();

    let app = import_ovf(&dir.path().join("gz.ovf")).unwrap();
    assert!(matches!(app.manifest, ManifestStatus::Verified(_)), "{:?}", app.manifest);
    let out = tempfile::tempdir().unwrap();
    let files = extract_disks(&app, out.path()).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(&files[0].path).unwrap(), raw, "stored gzip is inflated on extraction");
    assert_eq!(files[0].size, raw.len() as u64);
}

#[test]
fn vmware_subtypes_and_several_scsi_controllers() {
    let item = |id: u32, ty: u32, sub: &str, extra: &str| {
        format!("<Item><rasd:InstanceID>{id}</rasd:InstanceID><rasd:ResourceType>{ty}</rasd:ResourceType><rasd:ResourceSubType>{sub}</rasd:ResourceSubType><rasd:ElementName>i{id}</rasd:ElementName>{extra}</Item>")
    };
    let disk = |id: u32, parent: u32, disk: &str| {
        format!("<Item><rasd:InstanceID>{id}</rasd:InstanceID><rasd:ResourceType>17</rasd:ResourceType><rasd:ElementName>d{id}</rasd:ElementName><rasd:Parent>{parent}</rasd:Parent><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/{disk}</rasd:HostResource></Item>")
    };
    let nic = |id: u32, sub: &str| item(id, 10, sub, "<rasd:Connection>VM Network</rasd:Connection>");
    let items = [
        item(1, 3, "", "<rasd:VirtualQuantity>2</rasd:VirtualQuantity>"),
        item(2, 4, "", "<rasd:VirtualQuantity>1024</rasd:VirtualQuantity><rasd:AllocationUnits>byte * 2^20</rasd:AllocationUnits>"),
        item(3, 6, "lsilogic", "<rasd:Address>0</rasd:Address>"),
        item(4, 6, "VirtualSCSI", "<rasd:Address>1</rasd:Address>"),
        disk(5, 3, "d1"),
        disk(6, 4, "d2"),
        nic(7, "VirtualE1000"),
        nic(8, "VirtualE1000e"),
        nic(9, "VmxNet3"),
    ]
    .concat();
    let text = format!(
        r#"<?xml version="1.0"?>
<Envelope xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData">
  <References><File ovf:href="a.vmdk" ovf:id="f1"/><File ovf:href="b.vmdk" ovf:id="f2"/></References>
  <DiskSection><Info>d</Info><Disk ovf:capacity="1048576" ovf:diskId="d1" ovf:fileRef="f1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/><Disk ovf:capacity="1048576" ovf:diskId="d2" ovf:fileRef="f2" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/></DiskSection>
  <VirtualSystem ovf:id="vm"><Info>vm</Info><Name>vm</Name>
    <OperatingSystemSection ovf:id="101"><Info>os</Info></OperatingSystemSection>
    <VirtualHardwareSection><Info>hw</Info><System><vssd:ElementName>f</vssd:ElementName><vssd:InstanceID>0</vssd:InstanceID><vssd:VirtualSystemType>vmx-19</vssd:VirtualSystemType></System>{items}</VirtualHardwareSection>
  </VirtualSystem>
</Envelope>"#
    );
    let d = parse_descriptor(&text).unwrap();
    let s = &d.systems[0];
    let m = &s.machine;
    let first = ctrl(m, "SCSI");
    let second = ctrl(m, "SCSI 1");
    assert_eq!((first.kind, first.vmware_device), (StorageControllerType::LsiLogic, None));
    assert_eq!((second.kind, second.vmware_device), (StorageControllerType::LsiLogic, Some(VmwareDevice::PvScsi)));
    assert_eq!(first.attachments.len(), 1);
    assert_eq!(second.attachments.len(), 1);
    assert_eq!(m.hardware.platform.chipset, ChipsetType::Ich9);
    let a = |slot| m.hardware.adapter(slot).unwrap();
    assert_eq!((a(0).kind, a(0).vmware_device), (NetworkAdapterType::I82545EM, None));
    assert_eq!((a(1).kind, a(1).vmware_device), (NetworkAdapterType::I82574, None));
    assert_eq!((a(2).kind, a(2).vmware_device), (NetworkAdapterType::I82545EM, Some(VmwareDevice::Vmxnet3)));
    assert!(s.warnings.iter().all(|w| !w.contains("share the first")), "{:?}", s.warnings);
    vbox_model::validate_machine(m).unwrap();
}
