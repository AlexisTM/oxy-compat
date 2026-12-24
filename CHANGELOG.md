# Changelog

## Unreleased

The repository stands alone: it builds and is tested without `oxy`, its sources or a VirtualBox tree. `oxy` is needed only to run machines, and a missing one is named with what to do.

Fixed

- `controlvm reboot --force` powered the machine off for good. It restarts the guest at once.
- Settings without effect were dropped in silence. `VBoxManage` warns about each once, on the command that makes it; `vmrun` prints notes again for what a changed `.vmx` adds.
- `startvm` without `--type` or with `--type gui`, and `vmrun start` without `nogui`, opened no window. They open the machine's screen where there is a graphical session, and say so where there is none.
- `setvideomodehint` reported success without effect on the VGA adapter: an error now. `--monitorcount` and `--accelerate3d` had no effect at all: a current Linux guest with VMSVGA gets a card that has them, others a warning.
- Text that begins with a dash was refused: `keyboardputstring`, `keyboardputfile`, `guestproperty set`, `typeKeystrokesInGuest`, `writeVariable`, snapshot names and guest paths.
- `hostonlyif ipconfig --ip` and `natnetwork modify --network` and `--dhcp` changed the record only. The engine's network follows. IPv6 and DHCP settings it cannot follow are said or refused, in the web service too.
- A host-only interface made through the web service did not reach the machines on it.
- `modifymedium --resize` and `--compact` and `vmware-vdiskmanager -x`, `-d` and `-k` failed on a disk a machine uses, which is when Packer compacts it.
- `snapshot restore` failed after going back to a snapshot with memory.
- A `createvm` that failed left its settings file behind, so the next one failed too.
- When `vmrun` fails after printing notes, the error is on standard error too: Packer shows nothing else then.
- `make install` writes the real path of `vboxwebsrv` into its unit.

Added

- `controlvm webcam`, `list webcams`, the `clipboard` command for text, USB filters by serial number and by port path.
- `vmrun`: bridged adapters on an interface of the host (`OXY_VMWARE_BRIDGE`), `isolation.tools.copy.disable` and `paste.disable`, serial numbers in `usb.autoConnect`, `installTools` for Windows guests.

Changed

- Disks in other folders than their parents, full clones of disks in several files and disks of appliances are left to the engine. The links once put beside child disks are gone.

## 0.1.0

First version: `VBoxManage`, `vboxwebsrv`, `vmrun`, `ovftool`, `vmware-vdiskmanager` and `oxyc`.
