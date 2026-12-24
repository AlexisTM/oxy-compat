// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Parser coverage against a raw scan of VirtualBox.xidl, WSDL structure
//! checks derived from the websrv-wsdl.xsl rules, and, asked for, a byte
//! comparison with the output of VirtualBox's own stylesheets.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use oxy_idl::{parse, parse_wsdl, Dir, Target, WsMap};

fn xidl() -> String {
    std::fs::read_to_string(oxy_idl::XIDL).unwrap()
}

/// Count `<tag` openings outside comments, the way a grep would see them
/// once comments are stripped.
fn raw_count(text: &str, tag: &str) -> usize {
    let mut n = 0;
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            match rest.find("-->") {
                Some(e) => rest = &rest[e + 3..],
                None => break,
            }
            continue;
        }
        let after = &rest[1..];
        if after.starts_with(tag) && after[tag.len()..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            n += 1;
        }
        rest = after;
    }
    n
}

#[test]
fn counts_match_raw_scan() {
    let text = xidl();
    let all = parse(&text, Target::All).unwrap();
    let interfaces = raw_count(&text, "interface");
    assert_eq!(all.interfaces.len() + all.class_interface_refs.len(), interfaces, "every <interface> is a definition or a class reference");
    let methods: usize = all.interfaces.iter().map(|i| i.methods.len()).sum();
    assert_eq!(methods, raw_count(&text, "method"));
    let attributes: usize = all.interfaces.iter().map(|i| i.attributes.len()).sum();
    assert_eq!(attributes, raw_count(&text, "attribute"));
    let params: usize = all.interfaces.iter().flat_map(|i| &i.methods).map(|m| m.params.len()).sum();
    assert_eq!(params, raw_count(&text, "param"));
    assert_eq!(all.enums.len(), raw_count(&text, "enum"));
    let consts: usize = all.enums.iter().map(|e| e.consts.len()).sum();
    assert_eq!(consts, raw_count(&text, "const"));
    let wsmaps = ["managed", "struct", "global", "suppress", "explicit"];
    for w in wsmaps {
        let raw = text.matches(&format!("wsmap=\"{w}\"")).count();
        let iface = all.interfaces.iter().filter(|i| i.wsmap.as_str() == w).count();
        let members = if w == "suppress" {
            all.interfaces.iter().map(|i| i.attributes.iter().filter(|a| a.suppressed).count() + i.methods.iter().filter(|m| m.suppressed).count()).sum::<usize>()
                + all.enums.iter().flat_map(|e| &e.consts).filter(|c| c.suppressed).count()
        } else {
            0
        };
        assert_eq!(iface + members, raw, "wsmap=\"{w}\"");
    }
    assert!(all.results.len() >= 20);
    assert!(all.results.iter().any(|r| r.name == "VBOX_E_OBJECT_NOT_FOUND" && r.value == 0x80BB_0001));
}

#[test]
fn wsdl_target_view() {
    let text = xidl();
    let all = parse(&text, Target::All).unwrap();
    let web = parse_wsdl(&text).unwrap();
    assert!(web.interface("IManagedObjectRef").is_some_and(|i| i.hardcoded && i.wsmap == WsMap::Managed));
    assert!(web.interface("IWebsessionManager").is_some_and(|i| i.hardcoded && i.wsmap == WsMap::Global));
    assert!(web.interface("IVBoxSVCRegistration").is_none(), "midl-only application is dropped");
    assert!(all.interface("IVBoxSVCRegistration").is_some());
    let session = web.interface("IInternalSessionControl").unwrap();
    let assign = session.methods.iter().filter(|m| m.name == "assignMachine").count();
    assert_eq!(assign, 0, "assignMachine exists only for midl and xpidl");
    let m = web.interface("IVirtualBox").unwrap().methods.iter().find(|m| m.name == "createMachine").unwrap();
    assert_eq!(m.params.iter().filter(|p| p.dir == Dir::In).count(), 9);
    assert!(m.params.iter().any(|p| p.name == "groups" && p.safearray));
    assert_eq!(web.ancestry("IMachineStateChangedEvent").iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), vec!["IMachineStateChangedEvent", "IMachineEvent", "IEvent"]);
    let ms = web.enumeration("MachineState").unwrap();
    assert!(ms.consts.iter().any(|c| c.name == "FirstOnline" && c.suppressed && c.value == 6));
}

fn tag_names<'a>(wsdl: &'a str, open: &str) -> Vec<&'a str> {
    wsdl.split(open).skip(1).map(|s| &s[..s.find('"').unwrap()]).collect()
}

#[test]
fn wsdl_structure_follows_the_xslt_rules() {
    let web = parse_wsdl(&xidl()).unwrap();
    let w = oxy_idl::wsdl::vboxweb_wsdl(&web);
    assert!(w.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"));
    assert!(w.contains("<wsdl:definitions xmlns:wsdl=\"http://schemas.xmlsoap.org/wsdl/\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:soap=\"http://schemas.xmlsoap.org/wsdl/soap/\" xmlns:vbox=\"http://www.virtualbox.org/\" name=\"VirtualBox\" targetNamespace=\"http://www.virtualbox.org/\">"));
    roxmltree::Document::parse(&w).expect("well-formed");

    let ops = web.operations();
    let expected: Vec<String> = ops.iter().map(|o| o.soap_name()).collect();
    let pt = &w[w.find("<wsdl:portType").unwrap()..w.find("</wsdl:portType>").unwrap()];
    let bd = &w[w.find("<wsdl:binding").unwrap()..w.find("</wsdl:binding>").unwrap()];
    assert_eq!(tag_names(pt, "<wsdl:operation name=\""), expected);
    assert_eq!(tag_names(bd, "<wsdl:operation name=\""), expected);

    let mut messages = vec!["InvalidObjectFaultMsg".to_string(), "RuntimeFaultMsg".to_string()];
    for e in &expected {
        messages.push(format!("{e}RequestMsg"));
        messages.push(format!("{e}ResultMsg"));
    }
    assert_eq!(tag_names(&w, "<wsdl:message name=\""), messages);

    let elements: BTreeSet<&str> = tag_names(&w, "<xsd:element name=\"").into_iter().collect();
    for e in &expected {
        assert!(elements.contains(e.as_str()), "{e}");
        assert!(elements.contains(format!("{e}Response").as_str()), "{e}Response");
    }
    for e in &web.enums {
        assert!(w.contains(&format!("<xsd:simpleType name=\"{}\">", e.name)));
    }
    for i in web.interfaces.iter().filter(|i| i.wsmap == WsMap::Struct) {
        assert!(w.contains(&format!("<xsd:complexType name=\"{}\">", i.name)));
    }
    for i in web.interfaces.iter().filter(|i| i.wsmap == WsMap::Suppress) {
        assert!(!expected.iter().any(|e| e.starts_with(&format!("{}_", i.name))), "{} is suppressed", i.name);
    }
    let get_version = w.find("<xsd:element name=\"IVirtualBox_getVersion\">").unwrap();
    assert!(w[get_version..].starts_with("<xsd:element name=\"IVirtualBox_getVersion\">\n        <xsd:complexType>\n          <xsd:sequence>\n            <xsd:element name=\"_this\" type=\"xsd:string\"/>"));
    assert!(w.contains("<xsd:element name=\"IWebsessionManager_logon\">\n        <xsd:complexType>\n          <xsd:sequence>\n            <xsd:element name=\"username\" type=\"xsd:string\"/>"), "global interfaces have no _this");
    assert!(w.contains("<xsd:element name=\"groups\" minOccurs=\"0\" maxOccurs=\"unbounded\" type=\"xsd:string\"/>"));
    assert!(w.contains("<xsd:element name=\"returnval\" type=\"vbox:IGuestOSType\"/>"));
    assert!(w.contains("<soap:binding style=\"document\" transport=\"http://schemas.xmlsoap.org/soap/http\"/>"));

    let svc = oxy_idl::wsdl::vboxweb_service_wsdl(oxy_idl::wsdl::DEFAULT_LOCATION);
    assert!(svc.contains("<import location=\"vboxweb.wsdl\" namespace=\"http://www.virtualbox.org/\"/>"));
    assert!(svc.contains("<port binding=\"vbox:vboxBinding\" name=\"vboxServicePort\">"));
    assert!(svc.contains("<soap:address location=\"http://localhost:18083/\"/>"));
}

/// Run VirtualBox's own pipeline (docstrip, platform-xidl, websrv-wsdl,
/// websrv-wsdl-service) and compare bytes.
#[test]
#[ignore = "NOT RUN: needs xsltproc and VBOX_SRC, a VirtualBox source tree"]
fn wsdl_matches_virtualbox_xslt_output() {
    let tree = std::env::var_os("VBOX_SRC").map(PathBuf::from).expect("NOT RUN: set VBOX_SRC to a VirtualBox source tree");
    let main = tree.join("src/VBox/Main");
    let src = main.join("idl/VirtualBox.xidl");
    let tmp = std::env::temp_dir().join(format!("oxy-idl-xslt-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let run = |xsl: PathBuf, input: &Path, out: &Path| {
        let st = Command::new("xsltproc").arg("-o").arg(out).arg(xsl).arg(input).status().unwrap();
        assert!(st.success());
    };
    run(main.join("idl/docstrip.xsl"), &src, &tmp.join("strip.xidl"));
    let stripped: String = std::fs::read_to_string(tmp.join("strip.xidl"))
        .unwrap()
        .lines()
        .map(|l| l.trim_end_matches(' '))
        .filter(|l| !l.is_empty())
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(tmp.join("stripped.xidl"), stripped).unwrap();
    run(main.join("webservice/platform-xidl.xsl"), &tmp.join("stripped.xidl"), &tmp.join("VirtualBox.xidl"));
    run(main.join("webservice/websrv-wsdl.xsl"), &tmp.join("VirtualBox.xidl"), &tmp.join("vboxweb.wsdl"));
    run(main.join("webservice/websrv-wsdl-service.xsl"), &tmp.join("VirtualBox.xidl"), &tmp.join("vboxwebService.wsdl"));
    let reference = std::fs::read_to_string(tmp.join("vboxweb.wsdl")).unwrap();
    let reference_svc = std::fs::read_to_string(tmp.join("vboxwebService.wsdl")).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);

    let web = parse_wsdl(&std::fs::read_to_string(&src).unwrap()).unwrap();
    let ours = oxy_idl::wsdl::vboxweb_wsdl(&web);
    if ours != reference {
        let (a, b): (Vec<&str>, Vec<&str>) = (ours.lines().collect(), reference.lines().collect());
        let i = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        panic!("vboxweb.wsdl differs at line {}:\n ours: {:?}\n  ref: {:?}", i + 1, a.get(i), b.get(i));
    }
    assert_eq!(oxy_idl::wsdl::vboxweb_service_wsdl(oxy_idl::wsdl::DEFAULT_LOCATION), reference_svc);
}

#[test]
fn rust_generation_covers_every_operation() {
    let web = parse_wsdl(&xidl()).unwrap();
    let code = oxy_idl::rust::generate(&web, &oxy_idl::rust::RustOptions::default());
    let ops = web.operations();
    assert_eq!(code.matches("    OpInfo { name: ").count(), ops.len());
    for i in web.interfaces.iter().filter(|i| i.is_web_mapped()) {
        assert!(code.contains(&format!("pub trait {}: ", i.name)), "trait {}", i.name);
    }
    for i in web.interfaces.iter().filter(|i| i.wsmap == WsMap::Struct) {
        assert!(code.contains(&format!("pub struct {} {{", i.name)), "struct {}", i.name);
    }
    for e in &web.enums {
        assert!(code.contains(&format!("pub enum {} {{", e.name)), "enum {}", e.name);
    }
    let names = oxy_idl::rust::method_names(&web);
    assert_eq!(names[&("IVirtualBox".to_string(), "getAPIVersion".to_string())], "get_api_version");
    assert_eq!(names[&("IHost".to_string(), "getV6NameServers".to_string())], "get_v6_name_servers");
}
