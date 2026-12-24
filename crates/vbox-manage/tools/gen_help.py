#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
# SPDX-FileCopyrightText: 2026 Alexis Paques
# SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates
"""Regenerate src/help/generated.rs from the VirtualBox manual refentries.

Runs the same xsltproc pipeline VirtualBox uses for VBoxManage's built-in help
(entities, remark preprocessing, xref replacement, refentry-to-C-help), then
converts the resulting C string tables into Rust statics.

Usage: gen_help.py PATH-TO-VIRTUALBOX-TREE
Requires xsltproc and xmllint.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.dirname(HERE)
if len(sys.argv) != 2:
    sys.exit(__doc__)
VBOX = os.path.abspath(sys.argv[1])
MANUAL = os.path.join(VBOX, "doc/manual")
OUT = os.path.join(CRATE, "src/help/generated.rs")

VERSION = "7.2.97"

# Same order as VBOX_MANUAL_XML_REFENTRY_FILES in doc/manual/Config.kmk.
REFENTRIES = """common list showvminfo registervm unregistervm createvm modifyvm snapshot clonevm movevm
encryptvm startvm controlvm clipboard import export mediumio sharedfolder dhcpserver debugvm extpack
unattended cloud cloudprofile signova modifynvram hostonlynet updatecheck discardstate adoptstate
closemedium storageattach storagectl bandwidthctl showmediuminfo createmedium modifymedium clonemedium
mediumproperty encryptmedium checkmediumpwd convertfromraw setextradata getextradata setproperty
usbfilter guestproperty guestcontrol metrics natnetwork hostonlyif usbdevsource objtracker""".split()

ENTITIES = """<!ENTITY product-version "%(v)s">
<!ENTITY product-name "Oracle VirtualBox">
<!ENTITY extpack-name "Oracle VirtualBox Extension Pack">
<!ENTITY vbox-mgr "VirtualBox Manager">
<!ENTITY oci "Oracle Cloud Infrastructure">
<!ENTITY VBOX_VERSION_MAJOR "7" >
<!ENTITY VBOX_VERSION_MINOR "2" >
<!ENTITY VBOX_VERSION_BUILD "97" >
<!ENTITY VBOX_VERSION_STRING "%(v)s" >
<!ENTITY VBOX_VENDOR "Oracle and/or its affiliates" >
<!ENTITY VBOX_C_YEAR "2026" >
<!ENTITY VBOX_PRODUCT '<trademark class="registered">Oracle</trademark> <trademark class="registered">VirtualBox</trademark>' >
<!ENTITY ohc-base-url "https://docs.oracle.com/en">
<!ENTITY ohc-doc-page "&ohc-base-url;/virtualization/virtualbox/index.html">
""" % {"v": VERSION}


def xslt(*args, **kw):
    cmd = ["xsltproc", "--nonet", "--xinclude"] + list(args)
    return subprocess.run(cmd, check=True, capture_output=True, text=True, **kw).stdout


def build_c(work):
    en = os.path.join(work, "en_US")
    os.makedirs(en)
    with open(os.path.join(en, "all-entities.ent"), "w") as f:
        f.write(ENTITIES)
    for name in os.listdir(os.path.join(MANUAL, "en_US")):
        if name.startswith("man_") and name.endswith(".xml"):
            shutil.copy(os.path.join(MANUAL, "en_US", name), en)

    dita = os.path.join(work, "dita")
    shutil.copytree(os.path.join(MANUAL, "en_US/dita"), dita)
    single = os.path.join(dita, "single.xml")
    subprocess.run(["xsltproc", "--nonet", "--novalid", "--output", single,
                    os.path.join(MANUAL, "ditamap-to-single-xml.xsl"),
                    os.path.join(dita, "UserManual.ditamap")], check=True, capture_output=True)
    full = subprocess.run(["xmllint", "--nonet", "--xinclude", single],
                          capture_output=True, text=True).stdout
    full_path = os.path.join(work, "full.xml")
    with open(full_path, "w") as f:
        f.write(full)

    xref = subprocess.run(["xsltproc", "--nonet", "--novalid", "--stringparam", "g_sMode", "first",
                           os.path.join(MANUAL, "en_US/dita-refentry-link-replacement-xsl-gen.xsl"), full_path],
                          check=True, capture_output=True, text=True).stdout
    for name in sorted(os.listdir(en)):
        if name.startswith("man_") and name.endswith(".xml"):
            xref += xslt("--stringparam", "g_sMode", "append",
                         os.path.join(MANUAL, "en_US/docbook-refentry-link-replacement-xsl-gen.xsl"),
                         os.path.join(en, name))
    xref += "\n</xsl:stylesheet>\n"
    xref_path = os.path.join(work, "xref.xsl")
    with open(xref_path, "w") as f:
        f.write(xref)

    pre = os.path.join(work, "pre")
    os.makedirs(pre)
    c_parts, h_cmd, h_sub = [], "", ""
    for ent in REFENTRIES:
        name = "man_VBoxManage-%s.xml" % ent
        p1 = os.path.join(pre, name)
        xslt("--output", p1, os.path.join(MANUAL, "docbook-refentry-to-manpage-preprocessing.xsl"), os.path.join(en, name))
        p2 = p1 + ".x"
        xslt("--output", p2, xref_path, p1)
        os.replace(p2, p1)
        c_parts.append((ent, xslt("--path", "%s %s" % (os.path.join(MANUAL, "en_US"), MANUAL),
                                  os.path.join(MANUAL, "docbook-refentry-to-C-help.xsl"), p1)))
        h_cmd += xslt("--stringparam", "g_sMode", "cmd", os.path.join(MANUAL, "docbook-refentry-to-H-help.xsl"), p1)
        h_sub += xslt("--stringparam", "g_sMode", "subcmd", os.path.join(MANUAL, "docbook-refentry-to-H-help.xsl"), p1)
    return c_parts, h_cmd, h_sub


C_STR = re.compile(r'"((?:[^"\\]|\\.)*)"')


def c_unescape(s):
    out, i = [], 0
    while i < len(s):
        ch = s[i]
        if ch == "\\":
            nxt = s[i + 1]
            out.append({"b": "\b", "n": "\n", "t": "\t", '"': '"', "\\": "\\", "'": "'"}[nxt])
            i += 2
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def rust_str(s):
    r = s.replace("\\", "\\\\").replace('"', '\\"').replace("\b", "\\u{8}").replace("\n", "\\n").replace("\t", "\\t")
    return '"%s"' % r


def scope_expr(expr, consts):
    expr = expr.strip()
    parts = [p.strip() for p in expr.split("|")]
    val = 0
    for p in parts:
        if p == "RTMSGREFENTRYSTR_SCOPE_SAME":
            val |= 0
        elif p == "RTMSGREFENTRYSTR_SCOPE_GLOBAL":
            val |= 0x0FFFFFFFFFFFFFFF
        elif p == "RTMSGREFENTRYSTR_FLAGS_SYNOPSIS":
            val |= 1 << 63
        else:
            val |= consts[p]
    return val


def parse_table(body, consts):
    entries = []
    for m in re.finditer(r'\{\s*([A-Z_0-9 |]+?)\s*,\s*((?:"(?:[^"\\]|\\.)*"\s*)+)\}', body):
        text = "".join(c_unescape(x) for x in C_STR.findall(m.group(2)))
        entries.append((scope_expr(m.group(1), consts), text))
    return entries


def camel(name):
    return "".join(w.capitalize() for w in name.lower().split("_"))


def main():
    work = tempfile.mkdtemp(prefix="oxy-gen-help-")
    try:
        c_parts, h_cmd, h_sub = build_c(work)
    finally:
        shutil.rmtree(work, ignore_errors=True)

    cmds = re.findall(r"HELP_CMD_([A-Z0-9_]+)", h_cmd)
    consts = {}
    order = []
    bit = 0
    for line in h_sub.splitlines():
        m = re.match(r"\s+HELP_SCOPE_([A-Z0-9_]+)_BIT( = 0)?,", line)
        if m:
            bit = 0 if m.group(2) else bit + 1
            name = "HELP_SCOPE_" + m.group(1)
            consts[name] = 1 << bit
            order.append(name)

    o = []
    o.append("// SPDX-License-Identifier: GPL-3.0-only\n")
    o.append("// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates\n")
    o.append("// @generated by tools/gen_help.py from the VirtualBox %s manual (doc/manual/en_US/man_VBoxManage-*.xml).\n" % VERSION)
    o.append("// The text is Oracle's, under the GNU General Public License version 3 like the manual. Do not edit.\n")
    o.append("use super::{HelpStr, RefEntry};\n\n")
    o.append("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum HelpCmd {\n")
    o.append("".join("    %s,\n" % camel(c) for c in cmds))
    o.append("}\n\n")
    for name in order:
        o.append("pub const %s: u64 = 0x%x;\n" % (name, consts[name]))
    o.append("\n")
    entry_names = []
    for ent, c in c_parts:
        ident = ent.upper().replace("-", "_")
        cmd_m = re.search(r"\.idInternal = \*/\s*HELP_CMD_([A-Z0-9_]+)", c)
        brief_m = re.search(r'pszBrief\s*= \*/\s*((?:"(?:[^"\\]|\\.)*"\s*)+)', c)
        syn_m = re.search(r"_synopsis\[\] =\s*\{(.*?)\n\};", c, re.S)
        full_m = re.search(r"_full_help\[\] =\s*\{(.*?)\n\};", c, re.S)
        syn = parse_table(syn_m.group(1), consts)
        full = parse_table(full_m.group(1), consts)
        brief = "".join(c_unescape(x) for x in C_STR.findall(brief_m.group(1)))
        for kind, tab in (("SYN", syn), ("FULL", full)):
            o.append("static %s_%s: &[HelpStr] = &[\n" % (ident, kind))
            for scope, text in tab:
                o.append("    HelpStr { scope: 0x%x, text: %s },\n" % (scope, rust_str(text)))
            o.append("];\n")
        o.append("static %s: RefEntry = RefEntry { cmd: HelpCmd::%s, brief: %s, synopsis: %s_SYN, help: %s_FULL };\n\n"
                 % (ident, camel(cmd_m.group(1)), rust_str(brief), ident, ident))
        entry_names.append(ident)
    o.append("pub static ENTRIES: &[&RefEntry] = &[\n")
    o.append("".join("    &%s,\n" % n for n in entry_names))
    o.append("];\n")
    with open(OUT, "w") as f:
        f.write("".join(o))
    print("wrote", OUT)


if __name__ == "__main__":
    main()
