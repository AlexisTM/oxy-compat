# VMware tools on the oxy engine

`vmrun`, `ovftool` and `vmware-vdiskmanager` (crate `vmware-cli`) work on `.vmx` machines. The translation lives in `crates/oxy-vmware/src/translate.rs` (`to_engine`), the OVF side in `ovf.rs`. Disks are made and converted by the engine (`oxy disk`), the compressed sequential VMDK included.

## A `.vmx` as an engine machine

Every `vmrun start` (and any command that needs the machine) translates the whole `.vmx` into an engine machine file and applies it, so edits made to the `.vmx` by Vagrant, Packer or a person take effect at the next start. A disk whose `fileName` did not change keeps the file the engine uses now (a snapshot layer or a clone's copy).

| `.vmx` | Engine key | Notes |
|---|---|---|
| `guestOS` | `os` | through the guest OS table to the closest engine guest kind; `dos` and `win31` are `ms-dos`, `win95`, `win98` and `winMe` `windows-9x`, OS/2 and NetWare `old-pc`, FreeBSD `freebsd-14` for the numbered ids (11 and later) or a UEFI machine and `freebsd-old` otherwise; an id that gives `other` takes the kind the engine finds on the first hard disk (`guest_kind` of `oxy disk show`) |
| `memsize`, `numvcpus`, `cpuid.coresPerSocket` | `memory`, `cpu.count`, `cpu.sockets`, `cpu.cores`, `cpu.threads` | memory at least 4 MB. Any shape (2 sockets of 3 cores, 5 cores): `numvcpus / coresPerSocket` sockets of `coresPerSocket` cores, one thread; without the key one core per socket, as the vendor does. A count above 255, a key that does not divide the count, or a shape whose last APIC id would pass 254 gets a note and the engine's shape |
| `firmware`, `uefi.secureBoot.enabled`, `bios.bootOrder` | `firmware`, `boot.secure`, `boot.order` | secure boot with UEFI only. The engine's store is enrolled with Microsoft's KEK and db and its own platform key, and is read only to the guest on this board while secure boot is on (the engine protects a writable store with system management mode, which the firmware supports on the ICH9 only): what the guest then writes to firmware variables (boot entries, machine owner keys, key updates) is gone at power off, where the vendor keeps it in the `.nvram` file. With secure boot off it is kept, and turning secure boot on for a guest that is installed adds the engine's keys to its store (`oxy uefi enroll`) and leaves the rest |
| `scsiN`, `sataN`, `nvmeN`, `ideN`, `floppy0` and their `X:Y` drives | `disk.<n>.bus`, `.port`, `.kind`, `.file`, `.readonly` | hard disks first; IDE port is channel times two plus unit; each SCSI, SATA and NVMe controller is its own engine controller (`disk.<n>.controller`, at most four of a kind, all with the first SCSI controller's model) |
| `ethernetN.connectionType`, `.vnet` | `net.<n>.network` | `nat` and `vmnet8` NAT; `hostonly` and `vmnetN` engine private networks (created on demand); `bridged` joins an interface of the host, `bridge:<if>`: the one `OXY_VMWARE_BRIDGE` names, else the one with the default route; the engine then needs the right to use it and says so at start. Without such an interface, or with `OXY_VMWARE_BRIDGE=nat`, NAT with a note |
| `ethernetN.addressType`, `.address`, `.generatedAddress` | `net.<n>.mac` | generated addresses `00:0c:29` plus the last three bytes of `uuid.bios` and the adapter offset |
| `ethernetN.startConnected` | `net.<n>.link` | `connectNamedDevice` and `disconnectNamedDevice` change it |
| `svga.present`, `svga.vramSize` | `display.model`, `display.memory` | at most 256 MB |
| `RemoteDisplay.vnc.enabled`, `.port`, `.ip`, `.password` | `screen.listen`, `screen.password` | what Packer's VNC boot commands connect to |
| `usb.present`, `ehci.present`, `usb_xhci.present`, `mouse.vusb.enable` | `usb.controller`, `input.pointer` | `mouse.vusb.enable` gives the USB tablet; without it the pointer is the engine's default for the guest kind (an absolute pointer where the guest drives one and the machine has the controller for it) |
| `usb.autoConnect.deviceN` (`vid:0x.... pid:0x....`, `serialnum:...`) | `usb.<n>.host` `VID:PID` or `VID:PID/SERIAL`, `usb.<n>.optional` true | taken when present at power on or plugged in later; at most 8; an entry with a path alone gets a note |
| `isolation.tools.copy.disable`, `isolation.tools.paste.disable` | `agent.clipboard` | copying is guest to host, pasting host to guest; text only. A `.vmx` that names neither keeps the engine's default, which shares nothing |
| `vtpm.present` | `tpm.model` `tis` | a TPM 2.0 behind the TIS interface (Linux guests bind `tpm_tis`); the engine runs it with swtpm |
| `sched.cpu.affinity` | `cpu.pinning` | one contiguous range of host CPUs for every vCPU; other sets get a note |
| `sched.<drive>.throughputCap` (`NIOPS`, `NKBps`, `NMBps`) | `disk.<n>.iops`, `disk.<n>.bps` | live |
| `rtc.diffFromUTC` | `clock.rtc` `utc`, `clock.offset_ms` | seconds ahead of UTC |
| `sound.virtualDev`, `sound.startConnected` | `audio.model`, `audio.output`, `audio.input` | a connected card plays on and records from the host's default sound device; `startConnected` false leaves both off |
| `serialN.fileType`, `.fileName` | `serial.<n>.mode`, `.path` | file to `file`, pipe to `socket` |
| `parallelN.fileType`, `.fileName` | `parallel.<n>.mode`, `.path` | file to `file`, anything else to the machine log |
| `sharedFolderN.*` | `share.<n>.host`, `.guest` (`/mnt/hgfs/<name>`), `.tag`, `.readonly` | dropped while `isolation.tools.hgfs.disable` is true |

## Hardware identity presented

| What the guest reads | Value |
|---|---|
| SMBIOS BIOS | `Phoenix Technologies LTD`, `6.00`, `11/12/2020` with BIOS firmware; `VMware, Inc.` with UEFI |
| SMBIOS system | `VMware, Inc.`, product `VMware Virtual Platform` (BIOS) or `VMware<hw>,1` (UEFI), version `None`, serial `VMware-` plus `uuid.bios` in VMware's spelling, UUID `uuid.bios` |
| SMBIOS board and chassis | `Intel Corporation`, `440BX Desktop Reference Platform`; `No Enclosure`, type 1 |
| SMBIOS OEM strings | the two strings VMware's firmware carries |
| ACPI table header | OEM id `INTEL`, table id `440BX`, OEM revision 0x06040000, creator `VMW` |
| PCI | subsystem 15ad:1976 on the host bridge, ISA bridge, power management and IDE functions; LSI SCSI 1000:0030 or 1000:0054 at 00:10.0; SATA 15ad:07e0 at 00:11.0; NVMe 15ad:07f0 at 00:12.0; USB 15ad:0770 (EHCI) or 15ad:0779 (xHCI) at 00:13.0; Intel 82545EM NICs with subsystem 15ad:0750 from 00:14.0; VGA at 00:0f.0; HD Audio 15ad:1977 |
| Drive strings | SCSI vendor `VMware,` model `VMware Virtual S`; `VMware Virtual IDE Hard Drive`, `VMware Virtual SATA Hard Drive`, `VMware Virtual NVMe Disk`, and the CD-ROM equivalents |
| MAC addresses | `00:0c:29` (generated) and `00:50:56` (static) prefixes |

Checked inside a Debian 13 guest booted by `vmrun` (`crates/vmware-cli/tests/real_guest.rs`).

## What the engine cannot present, and what replaces it

| VMware device | Presented instead | Why it works |
|---|---|---|
| vmxnet, vmxnet2, vmxnet3 paravirtual NIC | Intel 82545EM (e1000) | every current guest has the driver in-box |
| e1000e (82574L) | Intel 82545EM | same driver family in Linux and Windows |
| pvscsi paravirtual SCSI | LSI SAS1068 | Linux `mptsas` and Windows in-box drivers |
| SVGA II display | the engine's VGA (Bochs VBE interface) with its own ids | the guest falls back to the VESA or Bochs driver |
| UHCI USB controller | OHCI | |
| es1371 sound | HD Audio | |
| backdoor port, VMCI, VMware Tools channel | the engine's guest agent on its virtio channel | guest operations go through the agent; the virtio RNG and balloon are left out |
| 440BX host bridge ids (8086:7190) | the engine's i440FX-compatible ids with VMware's subsystem id | the engine's firmware identifies the platform by them |
| PCI Express root ports (`pciBridgeN`, 15ad:07a0) | the PC platform's ACPI hot plug slots | the engine's 440FX-class platform has no root ports to give VMware's ids |
| virtual watchdog (`vwdt.present`) | none, with a note | the engine's watchdog is the i6300ESB, another device |
| host CD/DVD and raw disks | empty tray | the engine has no host drive passthrough |

Disks in other folders than the `.vmx`, split and flat VMDKs, links, spaces and umlauts work as they are. `ovftool` takes a package's files only from the package (`oxy disk convert --own-folder`): a reference or an extent that leads outside is refused; it names disks after the `.vmx` it writes and overwrites one only with `--overwrite`.

A machine with `vtpm.present` is suspended and snapshotted like any other; the TPM keeps its state through it. UEFI boots from an LSI controller only with the engine's own firmware build, whose OVMF has the MPT SCSI driver; the distribution's OVMF has none, and `vmrun start` then prints the engine's warning about it as a `Warning:` line on standard error.
Each replacement is printed as a `note:` line on standard error when the machine is first created, and later only for what a changed `.vmx` adds (silence with `OXY_VMWARE_QUIET`).

## vmrun

Flags `-T`, `-h`, `-P`, `-u`, `-p`, `-vp` are accepted. `-gu` and `-gp` name the guest account: guest programs (`runProgramInGuest`, `runScriptInGuest`, `readVariable guestEnv`) run as that user through `oxy exec --user --password-file`, the agent checking the password; a refused login is `Error: Invalid user name or password for the guest OS`. File operations (`CopyFileFromHostToGuest`, `CopyFileFromGuestToHost`, `createDirectoryInGuest`, `deleteFileInGuest`, `deleteDirectoryInGuest`, `CreateTempfileInGuest`, `listDirectoryInGuest`, `renameFileInGuest`, `fileExistsInGuest`, `directoryExistsInGuest`) run as that account too (`--user --password-file` on `oxy cp` and `oxy guest`), so its ownership and permissions apply; the engine's `wrong_password` is the refused login, on these as on guest programs. Errors print `Error: ...` on standard output and exit 255; when the engine names the command that solves the problem (`fix_command`), a `run: COMMAND` line follows, else a `hint: ...` line with the engine's advice when it has one.

| vmrun | Engine |
|---|---|
| `start [gui\|nogui]` | translate and `oxy apply`, then `oxy start --no-wait`; a saved machine resumes. Without `nogui` the screen window opens (`oxy screen`) when there is a graphical session, else a `Warning:` says there is none |
| `stop`, `reset`, `suspend` `[hard\|soft]`, `pause`, `unpause` | `oxy stop --force` or `oxy stop`, `oxy restart` (soft) or `oxy reset` (hard: same process and memory), `oxy save`, `oxy pause`, `oxy resume` |
| `list`, `listRegisteredVM`, `register`, `unregister`, `deleteVM` | the registry and `oxy ls`; `deleteVM` removes the engine machine and the machine's files, then its folder when empty |
| `getGuestIPAddress [-wait]`, `checkToolsState`, `installTools` | `oxy ip [--wait]`, the agent's presence (`running` when connected; else `installed` on a running machine whose kind runs the agent, `agent_capable` in the engine's machine object, and `unknown` otherwise), `oxy agent update` for a guest with the agent, `oxy tools install` for Windows: the disc is then in the optical drive and setup has to be run there |
| `snapshot`, `listSnapshots [showTree]`, `revertToSnapshot`, `deleteSnapshot [andDeleteChildren]` | `oxy snapshot` (with memory when running), `snapshot ls`, `rollback`, `snapshot rm` |
| `clone DEST full\|linked [-snapshot=] [-cloneName=]` | `oxy clone [--linked] [--from-snapshot]`; the new `.vmx` gets a new `uuid.bios`, fresh generated MACs and the clone's disk files |
| `runProgramInGuest`, `runScriptInGuest`, `listProcessesInGuest`, `killProcessInGuest` | `oxy exec`, `oxy guest ps`, `oxy guest kill` |
| `fileExistsInGuest`, `directoryExistsInGuest`, `createDirectoryInGuest`, `deleteFileInGuest`, `deleteDirectoryInGuest`, `CreateTempfileInGuest`, `listDirectoryInGuest`, `renameFileInGuest`, `CopyFileFromHostToGuest`, `CopyFileFromGuestToHost` | `oxy guest stat/mkdir/rm/mktemp/ls/mv`, `oxy cp` |
| `addSharedFolder`, `removeSharedFolder`, `setSharedFolderState`, `enableSharedFolders`, `disableSharedFolders` | the `.vmx` is edited and applied (live when running) |
| `typeKeystrokesInGuest`, `captureScreen` | `oxy type`, `oxy screen --png` |
| `readVariable`/`writeVariable` `guestVar` | guest data `guest/guestinfo/<name>` (read), `host/guestinfo/<name>` (write), else `guestinfo.<name>` from the `.vmx` |
| `readVariable`/`writeVariable` `runtimeConfig`, `guestEnv` | the `.vmx` key; `printenv` in the guest and `/etc/environment` |
| `connectNamedDevice`, `disconnectNamedDevice`, `upgradevm` | the `.vmx` is edited and applied |

## ovftool

`ovftool SOURCE [TARGET]` with `.vmx`, `.ovf` and `.ova` on either side (a target folder receives `<name>/<name>.vmx`). A source alone prints what it holds. Options: `--lax` (packages of another hardware family, for example `virtualbox-2.2`), `-o`/`--overwrite`, `-q`, `-n`/`--name`, `-dm`/`--diskMode` (thin and sparse kinds to a sparse VMDK, thick and flat kinds to a preallocated one, `streamOptimized`), `-tt`/`-st`, `--skipManifestCheck`, `--skipManifestGeneration`, `--shaAlgorithm`, `--allowExtraConfig`, `--powerOffSource`, `--version`; `--acceptAllEulas`, `--noSSLVerify`, `--compress`, `--X:...` and `--net:...` are accepted. Packages written here carry streamOptimized VMDKs written by the engine (each descriptor names the adapter of the disk's controller: `ide`, `buslogic`, or `lsilogic` for LSI, SATA and NVMe), a `vmx-NN` hardware family, `vmw:osType`, `vmw:Config` items and a manifest; gzip-compressed package files are read. `--version` prints `VMware ovftool 4.6.3`, the form Packer parses.

## vmware-vdiskmanager

`-c -s SIZE -a ADAPTER -t TYPE` (types 0 and 1 sparse, 2 to 4 preallocated, 5 streamOptimized, 6 sparse; `-a` `ide`, `buslogic`, `lsilogic` becomes the descriptor's `ddb.adapterType`), `-r SOURCE -t TYPE` convert (keeping the source's adapter type), `-x SIZE` grow, `-d` and `-k` compact (`oxy disk compact` of sparse VMDKs; flat and stream disks are left as they are), `-n` rename (extents included), `-e` check.

## Tests

`cargo test -p oxy-vmware` (codec, VMSD, VMDK descriptor, translation, OVF) and `cargo test -p vmware-cli` (the calls Packer's `vmware-iso` and `vmware-vmx` and Vagrant's `vmware_desktop` make, guest operations and errors, `ovftool` checks) run without the engine. `real_guest` boots Debian 13 with UEFI from a `.vmx` through `vmrun` and checks the identity from inside the guest; see `guest-images.md`.

The plugins themselves, `vagrant-vmware-desktop` with its utility service and `packer-plugin-vmware`, have never been run with these tools.
