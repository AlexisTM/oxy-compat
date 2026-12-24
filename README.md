# oxy-compat

VirtualBox's and VMware's command line tools for people who run their virtual machines with `oxy`. Vagrant, Packer and your own scripts go on calling `VBoxManage` or `vmrun`; each call becomes `oxy` commands.

| Program | Stands in for | Crate |
|---|---|---|
| `oxyc` | one command in front of the others: `oxyc VBoxManage ...`, `oxyc vmrun ...`, `oxyc vagrant up`, `oxyc packer build ...`, and `oxyc run FILE` for a `.vmx`, a `.vbox`, a Vagrantfile, a Packer template or a folder with one; `oxyc --show ...` prints the `oxy` commands a call becomes | `oxyc` |
| `VBoxManage` | VirtualBox's command line, with its `.vbox`, `VirtualBox.xml`, OVF and OVA formats | `vbox-cli` |
| `vboxwebsrv` | VirtualBox's SOAP web service | `oxy-svc` |
| `vmrun` | VMware's machine control command, machines named by their `.vmx` | `vmware-cli` |
| `ovftool` | VMware's OVF and OVA converter | `vmware-cli` |
| `vmware-vdiskmanager` | VMware's disk tool | `vmware-cli` |

This is a layer over `oxy` and nothing more: it runs no virtual machine itself, links no code of the engine and needs none to build. `oxy`, a virtual machine engine for Linux and KVM, is a separate program. It is not public yet; without it the tools build, install and pass their tests, and answer that `oxy` was not found when asked to run something.

Not affiliated with Oracle, VirtualBox, VMware or Broadcom.

## Build, test, install

Needed: Linux, Rust 1.88 or later, a C compiler, `pkgconf` and the OpenSSL headers (`libssl-dev`).

    make                 # every program, release build
    make test            # no oxy and no virtual machine needed
    make check           # clippy
    make install         # under /usr/local; PREFIX, BINDIR and DESTDIR change that

`make install` also puts a systemd user unit for `vboxwebsrv` in place. `packaging/debian` builds the package `oxy-compat`: copy it to `debian/` at the top of the tree and run `dpkg-buildpackage -us -uc`. The package takes the place of Debian's `virtualbox`, whose commands have the same names.

## Finding oxy

Every program runs `oxy` from `OXY_BIN` when set, else the `oxy` next to its own binary, else `oxy` on `PATH`. Everything `oxy` reads (`OXY_HOME`, `XDG_RUNTIME_DIR`, ...) is passed through.

## What has been run, and what not

The tests drive the tools against a stand-in for `oxy` that records the calls and answers them; it runs no guest. Tests that need the engine are shown as ignored, with `NOT RUN` and the reason:

- `make test-engine OXY_BIN=...`: UEFI variables, disk contents and more on an `oxy` built with its simulated runtime.
- `make test-guests OXY_BIN=...`: real guests; `docs/guest-images.md` names the variables and says what has been run so far, and when.

Vagrant and Packer have been run with their VirtualBox providers. **Their VMware plugins have never been run with these tools**, only the command sequences those plugins issue. **No current Windows guest has been run** through them either.

A setting the engine has no counterpart for is said once, on the command that makes it, as a warning on standard error. The documents list them all.

## Crates

| Crate | What it is |
|---|---|
| `oxy-client` | runs `oxy` and reads its JSON output, `oxy exec` included; typed engine error codes |
| `vbox-cli` | the `VBoxManage` binary and library: command executor, store, translation between VirtualBox machines and engine machine files |
| `vbox-manage` | `VBoxManage` argument parser, help text, report and error formatters (no I/O) |
| `vbox-model` | VirtualBox's object model: machines, hardware, media, OS types and their default hardware |
| `vbox-settings` | `.vbox` and `VirtualBox.xml` (settings 1.3 to 1.22), encrypted settings and key stores, OVF and OVA |
| `oxy-idl` | reads VirtualBox's interface description (a copy is in `idl/`) and generates the web service's WSDL and Rust API at build time |
| `oxy-svc` | `vboxwebsrv`: HTTP and SOAP, object references and web sessions, the API objects on a core over `vbox-cli` |
| `oxy-vmware` | `.vmx` and `.vmsd` codec, guest OS ids, VMDK descriptors, `.vmx` to engine translation, VMware-flavoured OVF |
| `vmware-cli` | `vmrun`, `ovftool`, `vmware-vdiskmanager` |
| `fake-oxy` | what the tests run in place of `oxy`; not installed |
| `oxyc` | the front door: starts this package's tools, or Vagrant and Packer with these tools first on their PATH, and opens machine files |

## Where each tool keeps its state

The engine knows nothing about other products. What only those products have is kept by the tools:

- `VBoxManage` and `vboxwebsrv` share one store: `VBOX_USER_HOME` when set, else `oxy-vbox` next to the engine's `OXY_HOME`, else `$XDG_CONFIG_HOME/oxy-vbox`. It holds `VirtualBox.xml` (registry of machines and media, global extra data, networks) and `notes.json` (which settings without effect were already said). The engine machine that runs a VirtualBox machine is created with that machine's UUID, so nothing more is stored to link them. Each machine's `.vbox` lives in the machine folder (`~/VirtualBox VMs` unless `setproperty machinefolder` changed it). Secure boot keys enrolled by the user (`modifynvram enrollpk`, the web service) stand beside it as `<name>.uefi-keys.json` and `<name>.uefi-vars.fd`. Passwords given to `encryptvm addpassword` are kept in `$XDG_RUNTIME_DIR/oxy-vbox/passwords.json` (mode 0600, gone at logout).
- `vmrun`, `ovftool` and `vmware-vdiskmanager` keep `machines.json` (which engine machine runs which `.vmx`, and the notes already printed) in `OXY_VMWARE_HOME`, else `oxy-vmware` next to `OXY_HOME`, else `$XDG_CONFIG_HOME/oxy-vmware`. The `.vmx` stays the user's file; every start translates it again.

## Documents

- `docs/vboxmanage-mapping.md`: VirtualBox settings and commands in engine terms, and what is not supported.
- `docs/webservice.md`: how `vboxwebsrv` is built and what it serves.
- `docs/vmware-mapping.md`: `.vmx` settings, the hardware identity presented, the devices replaced, and the `vmrun`, `ovftool` and `vmware-vdiskmanager` commands.
- `docs/guest-images.md`: guests and provider tools run on the real engine.
- `CHANGELOG.md`: what changed.

## Licence

GNU General Public License, version 3 only (`LICENSE`).

Parts derive from the GPL-3.0-only sources of VirtualBox, Copyright (C) 2006-2026 Oracle and/or its affiliates: `crates/vbox-manage` follows VBoxManage's option parsing, messages and reports, `crates/vbox-manage/src/help/generated.rs` is made from the VirtualBox manual by `tools/gen_help.py`, `crates/vbox-model`, `crates/vbox-settings` and `crates/vbox-cli` follow its settings, file formats and calls, `crates/oxy-svc` its web service, and `crates/oxy-idl/idl/VirtualBox.xidl` is an unchanged copy of its interface description, with its origin beside it. Those files name Oracle's copyright. What is known of VMware's tools and files comes from public documentation and from files they wrote.
