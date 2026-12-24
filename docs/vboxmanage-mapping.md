# VBoxManage on the oxy engine: mapping

How `VBoxManage` (crate `vbox-cli`) expresses VirtualBox machines and commands in the engine's terms. The translation lives in `crates/vbox-cli/src/translate.rs` (`to_engine`, `absorb`); guest property names in `gp.rs`; result codes in `api.rs`.

## Machine settings to engine keys

Each change rewrites the whole engine machine file from the `.vbox` model and applies it with `oxy apply`. What has no counterpart is a `VBoxManage: warning:` line on standard error, on the command that makes the setting and not again until the setting was gone in between (`notes.json` in the store remembers). Vagrant and Packer take a command that ended well for failed only when its standard error holds `VBoxManage: error:`, so warnings do not stop them. The web service writes no warnings.

| VirtualBox (`modifyvm` option / `.vbox`) | Engine key | Notes |
|---|---|---|
| UUID | `uuid` | the engine machine is created with the VirtualBox machine's UUID and found by it; nothing else is stored to link the two |
| name | `name` | lower case, `[a-z0-9-]`, at most 59 characters plus a uniqueness suffix (the engine takes 63), unique; the VirtualBox name is kept in the `.vbox` |
| `--ostype` | `os` | closest engine guest kind: `dos` (DOS), `ms-dos` (Windows 3.1), `windows-9x` (95, 98, Me), `windows-xp` (NT to 2003), `windows-7`, `windows-10`, `windows-11`, `linux-2.4`, `linux-2.6`, the engine's distribution kinds for current Debian, Ubuntu, Fedora, Red Hat and Oracle, openSUSE and Arch releases, `linux` for the rest, `freebsd-14` when the machine has UEFI, xHCI, NVMe or virtio hardware and `freebsd-old` otherwise, `openbsd-7`, `old-pc` (OS/2, NetWare, L4, QNX), `other`; the OS type id stays in the `.vbox`. A machine whose type gives `other` gets the kind the engine finds on its first hard disk (`guest_kind` of `oxy disk show`), looked up at each change while the machine is stopped; nothing found leaves `other`. Every hardware setting is written from the VirtualBox machine, so the kind changes no device; it decides the balloon and agent defaults and what the engine says about the guest |
| `--description` | `description` | |
| `--autostart-enabled` | `autostart` | delay and autostop type stay in the `.vbox` |
| `--cpus`, `--cpuhotplug`, `--plugcpu` | `cpu.max`, `cpu.count`, `cpu.<n>.online` | with hot plug, `cpu.max` is the CPU count and `cpu.count` the plugged CPUs; any count, the guest sees one socket of that many cores as VirtualBox shows it (the engine's default shape); plugged CPUs that are not the first ones are named by `cpu.<n>.online` |
| `--cpuexecutioncap` | `cpu.cap` | |
| `--x2apic` | `cpu.x2apic` | |
| `--paravirtprovider` | `cpu.hypervisor` | `kvm`, `hyperv`; `default` follows the OS (Windows `hyperv`, DOS/other `none`, else `kvm`); legacy/minimal/none `none` |
| `--memory` | `memory` | as given |
| `--firmware` | `firmware` | BIOS `bios`, any EFI `uefi` |
| `--boot1..4` | `boot.order` | none slots dropped |
| `--bios-boot-menu` | `boot.menu` | disabled `false`, else `true` |
| secure boot (`modifynvram secureboot`) | `boot.secure` | UEFI only. The engine's secure boot store is enrolled already (Microsoft's KEK and db, the engine build's own platform key in place of Oracle's). On ICH9 without CPU hot plug what the guest writes to firmware variables is kept, as VirtualBox keeps it in the NVRAM file (`platform.smm`, the engine's default there). On PIIX3 (whose chipset the firmware's protection of the store does not support), and with CPU hot plug, the store is read only to the guest while secure boot is on: its boot entries, machine owner keys and key updates last until power off. With secure boot off they are kept on every chipset |
| `modifynvram enrollpk`, `enrollmok`, own KEK, db and dbx through the web service | `boot.uefi_vars` | see UEFI variables below |
| `--chipset` | `platform.kind` | PIIX3 `pc-piix3`, ICH9 `pc-ich9` |
| `--acpi`, `--ioapic`, `--hpet` | `platform.acpi`, `platform.ioapic`, `platform.hpet` | |
| (board) | `platform.hotplug_ports` 0; `platform.host_bridge`, `isa_bridge`, `pm` subsystem 0000:0000 | a VirtualBox board has no hot plug root ports or reserved slots; the platform functions' own ids (8086:1237, 7000, 7113 on PIIX3; Q35 host and 8086:2918 LPC on ICH9) are the ones the engine's firmware knows the board by and are left as they are |
| storage controller PIIX3/PIIX4/ICH6 | `storage.ide.model`, `storage.ide.pci.*` | slot 00:01.1 on PIIX3; ids 8086:7010, 8086:7111, 8086:269e, no subsystem |
| storage controller IntelAhci | `storage.sata.*` | slot 00:0d.0, ids 8086:2829 (ICH8M) with no subsystem, `storage.sata.ports` from `--portcount` |
| LsiLogic, LsiLogicSas, BusLogic, VirtioSCSI | `storage.scsi.model` (`lsi-spi`, `lsi-sas`, `buslogic`, `virtio-scsi`), `storage.scsi.pci.*` | slots 00:14.0, 00:16.0, 00:15.0; ids 1000:0030 and 1000:0054 with subsystem 1000:8000, 104b:1040 with 104b:1040; virtio-scsi keeps the engine's |
| NVMe | `storage.nvme.*` | slot 00:0e.0, ids 80ee:4e56 |
| a second to fourth SATA, SCSI or NVMe controller | `disk.<n>.controller` 1 to 3 | each its own PCI function, placed by the engine, with the first controller's model, ids and options |
| I82078 floppy, USB, VirtioBlk | `disk.<n>.bus` `floppy`, `usb`, `virtio` | |
| `storageattach --port --device` | `disk.<n>.bus`, `disk.<n>.port` | IDE port is `port*2+device` (primary master 0 ... secondary slave 3) |
| `--type hdd/dvddrive/fdd` | `disk.<n>.kind` `disk`/`cdrom`/`floppy` | |
| `--medium` | `disk.<n>.file` | the medium's location from the registry; snapshot overlays the engine made are kept |
| `--nonrotational`, `--discard` | `disk.<n>.ssd`, `disk.<n>.discard` (`on`/`off`) | |
| `--hostiocache` | `disk.<n>.cache` (`host`/`direct`) | |
| `bandwidthctl` disk group, `storageattach --bandwidthgroup` | `disk.<n>.bps` | each disk of the group gets the group's limit on its own (the engine limits drives, not groups); live |
| drive identity | `disk.<n>.ident.model` `VBOX HARDDISK`/`VBOX CD-ROM`, `.firmware` `1.0`, `.serial` from the medium UUID (`VB`, the UUID's first group as written, a dash, its last four bytes in reverse order), `.vendor` `VBOX` (SCSI, USB) | |
| `--nicN`, `--nictypeN` | `net.<n>.network`, `net.<n>.model` | enabled adapters in slot order; NAT `nat`, null `none`, bridged `bridge:<if>`, host-only and internal and NAT network to engine networks `hostonly-*`, `intnet-*`, `natnet-*` (created on demand); `controlvm nicN` moves the adapter of a running machine (the guest sees the cable go and come back); an adapter that was started on a host tap queue cannot be moved while running: `VBOX_E_INVALID_VM_STATE`, and the `.vbox` keeps the old attachment |
| adapter types | Am79C970A `pcnet-pci`, Am79C973 `pcnet-fast`, 82540EM/82543GC/82545EM the e1000 models, virtio `virtio-net` | others shown as 82540EM |
| `--macaddressN` | `net.<n>.mac` | `080027AABBCC` becomes `08:00:27:aa:bb:cc` |
| `--cableconnectedN`, `controlvm setlinkstate` | `net.<n>.link` | live |
| adapter slot and ids | `net.<n>.pci.*` | slots 00:03.0, 00:08.0, 00:09.0, 00:0a.0, 00:10.0 to 00:13.0; ids as VirtualBox's: PCnet 1022:2000, 82540EM 8086:100e with 8086:001e, 82543GC 8086:1004 with 8086:1004, 82545EM 8086:100f with 15ad:0750; virtio keeps the engine's (its subsystem must stay at 0x40 or above, VirtualBox's is 1) |
| `--natpfN`, `controlvm natpf` | `forward.<n>.host/guest/proto/address/net` | empty host IP is `0.0.0.0`; live |
| `sharedfolder add` | `share.<n>.host/guest/readonly/tag` | guest path from `--auto-mount-point`, else `/media/sf_<name>`; tag is the share name |
| `--graphicscontroller`, `--vram` | `display.model`, `display.memory` (up to 256M), `display.pci.slot` 00:02.0 | VBoxVGA, VMSVGA, VBoxSVGA `vga`; none `none`; VMSVGA and VBoxSVGA become `virtio-gpu` when the guest is a current Linux and the machine has `--accelerate3d on` or more than one monitor |
| `--monitorcount`, `--accelerate3d` | `display.monitors`, `display.acceleration` | with `virtio-gpu` as above; on any other guest a warning. A machine that draws with the host's graphics card cannot be saved or snapshotted while it runs |
| `--vrde`, `--vrdeport`, `--vrdeaddress`, `VNCPassword` property | `screen.listen`, `screen.password` | default loopback |
| `--usbohci/ehci/xhci` | `usb.controller`, `usb.pci.*` | the newest one; slots 00:06.0, 00:0b.0, 00:0c.0; ids 106b:003f, 8086:265c, 8086:1e31, no subsystem |
| `--keyboard`, `--mouse` | `input.keyboard`, `input.pointer` | VirtualBox's setting as it is (PS/2 mouse unless a USB mouse or tablet is set); USB devices need a USB controller, else PS/2 |
| `--audio-controller`, `--audio-enabled` | `audio.model`, `audio.pci.*` | AC97 (8086:2415, subsystem 8086:0000), HDA (8086:2668, subsystem 8384:7680, the codec's id as VirtualBox gives it), both at 00:05.0; SB16 |
| `--audio-out`, `--audio-in`, `--audio-driver` | `audio.output`, `audio.input`, `audio.mute` | output and input connect the card to the host's default sound device (both off with the `null` driver; the other driver names all mean the host's default); output off also mutes the card, live: the guest plays at its pace and the host hears silence. No guest was heard or recorded in a test |
| `--tpm-type 2.0`, `swtpm` | `tpm.model` `tis` | a TPM 2.0 behind the TIS interface, as VirtualBox's; the engine runs its own swtpm (`--tpm-location` is not used) |
| `--pciattach HOST[@GUEST]` | `pci.<n>.host` | the host function by address; the engine places it in the guest |
| `--uartN`, `--uartmodeN` | `serial.<n>.mode/path/io_base/irq` | file `file`, server pipe `socket`, disconnected `log` |
| `--lptN`, `--lptmodeN` | `parallel.<n>.mode/path/io_base/irq` | a path `file`, none `log`, off `none` |
| `--biossystemtimeoffset` | `clock.offset_ms` | |
| `--rtcuseutc` | `clock.rtc` (`utc`/`local`) | a Linux guest on the KVM clock reads host time and ignores both |
| `--guestmemoryballoon`, `controlvm guestmemoryballoon` | `balloon.enabled` true and `balloon.target` | a machine that asks for a balloon gets one whatever its kind |
| `--clipboard-mode`, `clipboard set-mode` | `agent.clipboard` | text only; dormant on a guest kind without the agent port |
| (engine devices) | `balloon.enabled` and `agent.enabled` are not written: the engine's default for the guest kind applies (on for current Linux and BSD kinds); `rng.enabled` false | `guestcontrol` on a machine whose kind runs no agent (`agent_capable` false in the engine's machine object) and that has none connected answers at once that the guest execution service is not ready |
| firmware identity | `identity.dmi.*`: BIOS `innotek GmbH`/`VirtualBox`/`12/01/2006`, system `innotek GmbH`/`VirtualBox`/`1.2`/serial `0`/family `Virtual Machine`, UUID the hardware UUID, board and chassis `Oracle Corporation`, OEM strings `vboxVer_*`, `vboxRev_*` | each overridable with the `VBoxInternal/Devices/pcbios/0/Config/Dmi*` (or `efi`) extra data VirtualBox itself reads |
| ACPI identity | `identity.acpi.oem_id` `VBOX`, `oem_table_id` `VBOX` with `oem_table_id_signature` (each table's id is `VBOX` and its signature), `creator_id` `ASL `, `creator_revision` 0x61 | |
| USB device filters | `usb.<n>.host`, `usb.<n>.optional` true | active filters with one exact vendor and product id: `VID:PID`, or `VID:PID/SERIAL` when the filter has a serial number; a filter with a port path (`1-2.3`): that port, whatever is in it. At most 8. Manufacturer, product name and revision are not compared. Any other filter takes no device, with a warning. The engine takes the device when it is present at power on or plugged in later, and starts without it; changes reach a running machine |

## Commands to engine calls

| VBoxManage | Engine |
|---|---|
| `createvm --register`, `registervm`, any settings change | `.vbox` written, then `oxy apply -f` of the translated machine file |
| `unregistervm [--delete]` | `oxy rm --force`; disk files deleted by this tool with `--delete` |
| `startvm` | `oxy apply` then `oxy start --no-wait`; what the engine warns about while starting is printed as `VBoxManage: warning:` lines |
| `startvm --type gui`, or no type | then `oxy screen` as a program of its own, when `WAYLAND_DISPLAY` or `DISPLAY` is set; else, or when no window opens, a warning and the machine runs without one. Without a type the machine's `--default-frontend` counts, then the system property, then a window. `headless` opens none |
| `controlvm pause/resume/poweroff/savestate` | `oxy pause`, `resume`, `stop --force`, `save` |
| `controlvm reset`, `reboot --force` | `oxy reset`: the guest starts anew in the same process |
| `controlvm reboot` | `oxy restart` |
| `controlvm acpipowerbutton`, `shutdown` | `oxy stop --no-wait` |
| `controlvm usbattach/usbdetach UUID\|ADDRESS`, `list usbhost` | `oxy usb attach/detach`, `oxy usb ls`; the address is the host port path, the UUID the one `list usbhost` shows; a device attached this way is marked optional and kept through settings changes while the machine runs, so it never blocks a later start |
| `controlvm keyboardputscancode/putstring/putfile` | `oxy key --scancode`, `oxy type` |
| `controlvm screenshotpng` | `oxy screen --png` |
| `controlvm plugcpu/unplugcpu/guestmemoryballoon` | `oxy set` of `cpu.<n>.online`, `balloon.target` |
| `controlvm setvideomodehint` | `oxy set display.mode`, for the first monitor of a `virtio-gpu`; an error on the VGA adapter |
| `controlvm webcam attach/detach/list`, `list webcams` | `oxy set` of `camera.enabled`, `camera.device`: one camera, for a machine with a USB controller, until it is detached or powered off; the camera settings (`MaxFramerate` and the like) are not taken |
| `clipboard copy/paste/reset/formats` | `oxy clip`: plain text, when the clipboard mode allows the direction; file transfers, `serve` and `listen` answer with an error |
| `discardstate` | `oxy stop --force` on the saved machine, which drops its saved state |
| `snapshot take/list/restore/restorecurrent/delete/edit` | `oxy snapshot NAME [--memory]`, `snapshot ls`, `rollback`, `snapshot rm` (online for a running machine), `snapshot edit --name --description`; the tree is mirrored into the `.vbox` with the settings at each snapshot |
| `createmedium`, `clonemedium`, `convertfromraw` | `oxy disk create`, `oxy disk convert` (VDI, VMDK, VHD, VHDX, QCOW2, raw) |
| `createmedium --diffparent`, `clonevm --options link` | `oxy disk create --backing`; the new medium is the parent's child in the registry |
| `modifymedium --resize/--compact` | `oxy disk resize`, `oxy disk compact`, of the file, or as the machine's disk (`MACHINE INDEX`) when one uses it; the guest's partitions stay as they are |
| `showmediuminfo`, `list hdds` | `oxy disk show` |
| `closemedium --delete` | `oxy disk rm` |
| `encryptmedium`, `checkmediumpwd` | `oxy disk encrypt/decrypt/passwd/check-password` with `MACHINE INDEX` for a disk attached to a machine (machine key store), with the file for a detached one (key store beside it); the password id is the medium's `CRYPT/KeyId` property |
| `encryptvm setencryption` | settings sealed as VirtualBox seals them (key store with AES-GCM256 data key, PBKDF2-SHA256, `<MachineEncrypted>`), an NVRAM key store for the chosen cipher, attached disks encrypted, re-keyed or decrypted by the engine with the same password |
| `encryptvm checkpassword/addpassword/removepassword`, `startvm --password` | the key store is opened locally; passwords are kept for later commands in `$XDG_RUNTIME_DIR/oxy-vbox/passwords.json`; `startvm` hands the password to `oxy start --password-file` |
| `guestproperty get/set/delete/enumerate/wait` | `oxy prop get/set/rm/ls` (names below); on a stopped machine host entries are stored by the engine for the next start |
| `guestcontrol` logon | `oxy exec --user U --password-file F -- true`: the agent checks the password with the guest's own accounts; the engine's `wrong_password` is the refused logon, any other failure is shown with the engine's words |
| `guestcontrol run/start` | `oxy exec --user U --password-file F` (exit code passed through) |
| `guestcontrol copyto/copyfrom/mkdir/rmdir/rm/mv/mktemp/stat` | `oxy cp`, `oxy guest mkdir/rm/mv/mktemp/stat` with `--user U --password-file F`: the session user's ownership and permissions apply |
| `guestcontrol list sessions/processes` | `oxy guest sessions`: the agent's sessions open at that moment, with their process counts |
| `sharedfolder add --transient` | `oxy share --transient` |
| `natnetwork add/modify/remove`, `hostonlyif create/ipconfig/remove` | `oxy net create --kind private/host`, `oxy net rm`; a changed address range or DHCP switch makes the network anew, which the engine refuses while a machine is on it. The host has the first address of a host-only network, whatever `--ip` says. `hostonlyif ipconfig --ipv6` and `--dhcp` are refused |
| `natnetwork` IPv6 options, `--port-forward-6`, `--loopback-4/6`; `dhcpserver` addresses, range, options and `--disable` | none, a warning: the engine's networks have IPv4 and a DHCP service of their own over the whole range |
| `natnetwork --port-forward-4` | `oxy net forward NET HOST GUEST_ADDRESS:GUEST` (`--public` when the rule names no host address or 0.0.0.0, else loopback), `oxy net forward rm` |
| `metrics query`, `debugvm statistics` | `oxy top -n 1` |
| `import` | OVF read by `vbox-settings`, disks converted by `oxy disk convert`, machine registered and applied |
| `export` | disks converted to the compressed streamOptimized VMDK by `oxy disk convert --variant stream` (adapter type `ide`, as VirtualBox writes in every VMDK it creates), OVF/OVA written by `vbox-settings` |

## Guest properties

Facts the engine's agent publishes appear under VirtualBox's names: `/VirtualBox/GuestInfo/Net/Count`, `Net/<n>/V4/IP`, `Net/<n>/V4/Broadcast`, `Net/<n>/MAC` (without colons, upper case), `Net/<n>/Status` (`Up`/`Down`), `Net/<n>/Name`, `OS/Product`, `OS/Version`, `OS/Release`, `OS/LoggedInUsers`, `OS/LoggedInUsersList`, `/VirtualBox/HostInfo/Hostname`. Any other property is stored as `host/vbox/<name>`, each byte outside `[a-z0-9.-]` written `_xx` and an empty segment written `_`, so names round trip within the engine's key alphabet. Properties are also kept in the `.vbox`; those a `.vbox` brings along become the engine machine's host entries when it is created.

## Result codes

Engine errors become VirtualBox's error report: the message, a `run: COMMAND` line when the engine names the one command that solves the problem (`fix_command`, for example `sudo oxy setup kvm`), else a `hint: ...` line with the engine's advice when it has one, `Details: code NAME (0xHRESULT), component C, interface I, callee nsISupports`, and `Context: "call" at line N of file F`. Exit code 1 for a failed call, 2 for a syntax error, as VirtualBox.

| Engine code | VirtualBox result | HRESULT |
|---|---|---|
| `not_found` | `VBOX_E_OBJECT_NOT_FOUND` | 0x80bb0001 |
| `conflict`, `needs_stop`, `template`, `interrupted` | `VBOX_E_INVALID_VM_STATE` | 0x80bb0002 |
| `runtime` | `VBOX_E_VM_ERROR` | 0x80bb0003 |
| `exists`, `storage`, `io`, `no_space`, `checksum_mismatch` | `VBOX_E_FILE_ERROR` | 0x80bb0004 |
| `download_failed`, `bad_signature` | `VBOX_E_IPRT_ERROR` | 0x80bb0005 |
| `in_use`, `port_in_use` | `VBOX_E_OBJECT_IN_USE` | 0x80bb000c |
| `wrong_password` | `VBOX_E_PASSWORD_INCORRECT` | 0x80bb000d |
| `guest_unreachable` | `VBOX_E_GSTCTL_GUEST_ERROR` | 0x80bb0011 |
| `usage`, `invalid_spec`, `ambiguous` | `E_INVALIDARG` | 0x80070057 |
| `permission_denied`, `unsafe_home` | `E_ACCESSDENIED` | 0x80070005 |
| `failed`, `timeout`, `host_not_ready`, unknown | `E_FAIL` | 0x80004005 |

## Image files people already have

The engine writes down what every image is when a machine is given it, and refuses one that takes content from outside its own folder, except from another image. The tools add nothing to weaken this. Checked on the engine with a disk whose boot sector prints a mark read from the disk (2026-12-22): VDI, VMDK, VHD, VHDX and QCOW2; children in another folder than their parent (VDI, VMDK, VHD, QCOW2 over QCOW2); split and flat VMDKs; a VMDK naming a raw extent beside it; images, children and folders reached through symbolic links; spaces and umlauts everywhere.

- A VDI names its parent by UUID alone, and the engine looks in the child's folder and the one above. A parent elsewhere, which the registry knows, is named to the engine with `oxy disk link`, once; children made by `createmedium --diffparent` need no telling.
- An image without a UUID of its own (flat and split VMDK, QCOW2, raw) gets one in the registry. A file with the UUID of another registered file is refused, as VirtualBox does.
- A child in another folder than a raw, flat or split parent starts when the engine made it (`createmedium --diffparent`, `clonevm --options link`) or was told of the parent.
- `import` takes a disk only when it is whole in the appliance (`oxy disk convert --own-folder`): no layer over another image, no extent outside the package.

## UEFI variables

`modifynvram` (`crates/vbox-cli/src/nvram.rs`) works on a powered off EFI machine; the web service's variable store object runs the same code.

| `modifynvram` | Engine | Notes |
|---|---|---|
| `listvars`, `queryvar`, `changevar`, `deletevar` | `oxy uefi ls`, `get`, `set`, `rm` | a name alone means the first variable of that name; `changevar` keeps owner and attributes and takes at most 32 KiB; a sealed machine's password is the one `encryptvm addpassword` keeps |
| `inituefivarstore` | `oxy uefi rm` of every variable, `boot.secure` false | enrolled keys are forgotten |
| `enrollpk` | `oxy uefi enroll --pk` on a machine that has a variable store, and `oxy uefi template --pk` with `boot.uefi_vars` for one that never had one | everything else in the store stays. The key files and the template stand beside the settings file (`<name>.uefi-keys.json`, `<name>.uefi-vars.fd`) and go with it when the machine is moved, cloned or deleted |
| `enrollmssignatures`, `enrollorclpk` | the engine's own store has these | with own KEK or db entries (web service) Microsoft's are put beside them (`--keep-engine-keys`) |
| `enrollmok` | `oxy uefi set MokList`, the shim's list of machine owner keys | added to the entries that are there |
| `secureboot` | `boot.secure` | |

Differences: with a platform key of the user's and no KEK or db (the command line has no way to add those) the engine's, Microsoft's, stay; a warning says so when `enrollmssignatures` was not given. `secureboot --enable` on a machine that has run without secure boot writes the enrolled keys, or the engine's, into its store (`oxy uefi enroll`) and keeps every other variable. `changevar` of `MokList` takes a certificate or signature lists only, as the engine does. `clonevm` copies the variables of an EFI machine that is off.

## Not supported, and why

`modifynvram` on a machine that runs or is saved, and deleting or rewriting `PK`, `KEK`, `db` or `dbx` as plain variables while secure boot is on (the engine refuses it: enroll keys instead, or turn secure boot off first). Oracle's platform key and Microsoft's certificates are the engine's to give: `enrollorclpk` enrolls the engine build's own platform key.

| VirtualBox | Why |
|---|---|
| `extpack`, `cloud`, `cloudprofile` | nothing to serve: the engine has no extension packs and no cloud providers; a fixed error, exit 1 |
| `unattended` | not offered; fixed error, exit 1 |
| global USB filters, filters with wildcards, ranges, a port number alone or a remote device | the engine names a host device by `VID:PID`, with a serial number, or by port path, for one machine; such filters stay in the `.vbox` without effect |
| host DVD/floppy passthrough, iSCSI | no engine counterpart |
| VMSVGA and VBoxSVGA themselves | the engine has no display with that register interface; the guest sees its VGA or virtio card. 3D and several monitors only on the latter |
| network bandwidth groups | the engine limits disks only; kept in the `.vbox` |
| a second IDE or floppy controller, controllers past the fourth of a kind | the engine has one IDE and one floppy controller and four of the others; the drives join the last controller there is |
| a second SCSI controller of another model | every controller of a bus kind has the first one's model |
| merging a parent into its child (`IMedium::mergeTo` downwards in the tree) | the engine merges a layer into its parent only |
| network adapter types other than PCnet, the three e1000 and virtio | no engine model; shown as 82540EM |
| TPM 1.2, host TPM | the engine offers a TPM 2.0 run by swtpm only |
| VBoxVGA, VMSVGA and VBoxSVGA PCI ids, virtio subsystem ids | the display keeps the engine's VGA and ids; a virtio function's subsystem id must be at least 0x40, VirtualBox's is the device type (1, 2, ...) |
| generic and cloud attachments, NIC tracing, page fusion, IOMMU, recording, teleporting, tracing, nested virtualisation switches, CPUID overrides | no engine key used by this tool; kept in the `.vbox` and shown by `showvminfo`, without effect |
| `mediumproperty`, `mediumio`, `adoptstate`, `signova`, `usbdevsource`, `updatecheck`, `objtracker`, `internalcommands`, `hostonlynet` | no engine counterpart; fixed error, exit 1 |
