// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `<MediaRegistry>` (and the pre-1.4 `<DiskRegistry>`) in both
//! VirtualBox.xml and machine files.

use vbox_model::{MediaRegistry, Medium, MediumType};

use crate::attr::{fmt_uuid, Attrs};
use crate::error::{invalid, Result};
use crate::version::SettingsVersion as V;
use crate::xml::Element;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    HardDisk,
    Dvd,
    Floppy,
}

pub(crate) fn read_registry(el: &Element, sv: V) -> Result<MediaRegistry> {
    let mut mr = MediaRegistry::default();
    for group in el.elements() {
        let (kind, item) = match group.name.as_str() {
            "HardDisks" => (Kind::HardDisk, "HardDisk"),
            "DVDImages" => (Kind::Dvd, "Image"),
            "FloppyImages" => (Kind::Floppy, "Image"),
            _ => continue,
        };
        for m in group.children_named(item) {
            let medium = read_medium(kind, m, sv, 1)?;
            match kind {
                Kind::HardDisk => mr.hard_disks.push(medium),
                Kind::Dvd => mr.dvd_images.push(medium),
                Kind::Floppy => mr.floppy_images.push(medium),
            }
        }
    }
    Ok(mr)
}

fn read_medium(kind: Kind, el: &Element, sv: V, depth: usize) -> Result<Medium> {
    if depth > vbox_model::validate::MEDIUM_DEPTH_MAX {
        return Err(invalid(&el.name, format!("maximum medium tree depth of {} exceeded", vbox_model::validate::MEDIUM_DEPTH_MAX)));
    }
    let mut m = Medium { uuid: el.req_uuid("uuid")?, ..Medium::default() };
    let mut needs_location = true;
    if kind == Kind::HardDisk {
        if sv < V::V1_4 {
            needs_location = false;
            read_legacy_disk(el, &mut m)?;
        }
        if m.format.is_empty() {
            m.format = el.req_str("format")?;
        }
        m.auto_reset = el.bool_or("autoReset", false)?;
        if let Some(t) = el.attr("type") {
            m.kind = MediumType::parse_ci(t).map_err(|_| {
                invalid(&el.name, "type must be one of Normal, Immutable, Writethrough, Shareable, Readonly or MultiAttach")
            })?;
        }
    } else {
        if sv < V::V1_4 {
            m.location = el.req_str("src")?;
            needs_location = false;
        }
        m.format = el.str_or("format", "RAW");
        m.kind = if kind == Kind::Dvd { MediumType::Readonly } else { MediumType::Writethrough };
        // Not a VirtualBox attribute for images, but harmless and lossless.
        if let Some(t) = el.attr("type")
            && let Ok(k) = MediumType::parse_ci(t) {
                m.kind = k;
            }
    }
    if needs_location && m.location.is_empty() {
        m.location = el.req_str("location")?;
    }
    if let Some(d) = el.attr("Description") {
        m.description = d.to_string();
    }
    for c in el.elements() {
        match c.name.as_str() {
            "Description" => m.description = c.text(),
            "Property" => {
                let (Some(n), Some(v)) = (c.attr("name"), c.attr("value")) else {
                    return Err(invalid(&c.name, "required name or value attribute is missing"));
                };
                m.properties.insert(n.to_string(), v.to_string());
            }
            _ => {}
        }
    }
    if kind == Kind::HardDisk {
        let child_name = if sv >= V::V1_4 { "HardDisk" } else { "DiffHardDisk" };
        for c in el.children_named(child_name) {
            m.children.push(read_medium(kind, c, sv, depth + 1)?);
        }
    }
    Ok(m)
}

/// Pre-1.4 hard disks keep format and location in a typed child element.
fn read_legacy_disk(el: &Element, m: &mut Medium) -> Result<()> {
    let file_path = |c: &Element| -> Result<String> { c.req_str("filePath") };
    if let Some(c) = el.child("VirtualDiskImage") {
        m.format = "VDI".into();
        m.location = file_path(c)?;
    } else if let Some(c) = el.child("VMDKImage") {
        m.format = "VMDK".into();
        m.location = file_path(c)?;
    } else if let Some(c) = el.child("VHDImage") {
        m.format = "VHD".into();
        m.location = file_path(c)?;
    } else if let Some(c) = el.child("ISCSIHardDisk") {
        m.format = "iSCSI".into();
        let user = c.attr("userName").unwrap_or("");
        let server = c.attr("server").unwrap_or("");
        let port = c.attr("port").unwrap_or("");
        let target = c.attr("target").unwrap_or("");
        let lun = c.attr("lun").unwrap_or("");
        let mut loc = String::from("iscsi://");
        if !user.is_empty() {
            loc.push_str(user);
            loc.push('@');
        }
        let mut server_port = server.to_string();
        if !port.is_empty() {
            if !server_port.is_empty() {
                server_port.push(':');
            }
            server_port.push_str(port);
        }
        loc.push_str(&server_port);
        if !target.is_empty() {
            loc.push('/');
            loc.push_str(target);
        }
        if !lun.is_empty() {
            loc.push('/');
            loc.push_str(lun);
        }
        m.location = loc;
        if !server.is_empty() && !port.is_empty() {
            m.properties.insert("TargetAddress".into(), server_port);
        }
        if !target.is_empty() {
            m.properties.insert("TargetName".into(), target.into());
        }
        if !user.is_empty() {
            m.properties.insert("InitiatorUsername".into(), user.into());
        }
        if let Some(pw) = c.attr("password") {
            m.properties.insert("InitiatorSecret".into(), pw.into());
        }
        if !lun.is_empty() {
            m.properties.insert("LUN".into(), lun.into());
        }
    } else if let Some(c) = el.child("CustomHardDisk") {
        m.location = c.attr("location").or(el.attr("location")).map(str::to_string).unwrap_or_default();
        if let Some(f) = c.attr("format") {
            m.format = f.into();
        }
    } else if let Some(c) = el.child("PhysicalVolume") {
        // innotek 1.x host volume passthrough; closest modern form is a raw disk.
        m.format = "RAW".into();
        m.location = c.req_str("path")?;
    } else {
        return Err(invalid(&el.name, "required VirtualDiskImage element is missing"));
    }
    Ok(())
}

pub(crate) fn build_registry(mr: &MediaRegistry) -> Option<Element> {
    if mr.is_empty() {
        return None;
    }
    let mut reg = Element::new("MediaRegistry");
    if !mr.hard_disks.is_empty() {
        let g = reg.push(Element::new("HardDisks"));
        for m in &mr.hard_disks {
            g.push(build_medium(Kind::HardDisk, m, 1));
        }
    }
    if !mr.dvd_images.is_empty() {
        let g = reg.push(Element::new("DVDImages"));
        for m in &mr.dvd_images {
            g.push(build_medium(Kind::Dvd, m, 1));
        }
    }
    if !mr.floppy_images.is_empty() {
        let g = reg.push(Element::new("FloppyImages"));
        for m in &mr.floppy_images {
            g.push(build_medium(Kind::Floppy, m, 1));
        }
    }
    Some(reg)
}

fn build_medium(kind: Kind, m: &Medium, depth: usize) -> Element {
    let mut e = Element::new(if kind == Kind::HardDisk { "HardDisk" } else { "Image" });
    e.set_attr("uuid", fmt_uuid(&m.uuid));
    e.set_attr("location", m.location.clone());
    if kind == Kind::HardDisk || !m.format.eq_ignore_ascii_case("RAW") {
        e.set_attr("format", m.format.clone());
    }
    if kind == Kind::HardDisk && m.auto_reset {
        e.set_attr("autoReset", "true");
    }
    if !m.description.is_empty() {
        e.push(Element::new("Description")).push_text(m.description.clone());
    }
    for (k, v) in &m.properties {
        e.push(Element::new("Property").with_attr("name", k.clone()).with_attr("value", v.clone()));
    }
    if depth == 1 {
        let usual = match kind {
            Kind::Dvd => matches!(m.kind, MediumType::Readonly | MediumType::Writethrough),
            Kind::Floppy => m.kind == MediumType::Writethrough,
            Kind::HardDisk => false,
        };
        if !usual {
            e.set_attr("type", m.kind.as_str());
        }
    }
    for c in &m.children {
        e.push(build_medium(kind, c, depth + 1));
    }
    e
}
