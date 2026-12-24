# vboxwebsrv on the oxy engine

`vboxwebsrv` (crate `oxy-svc`) serves VirtualBox's SOAP API over HTTP (and HTTPS with `--ssl`) for clients written against VirtualBox's WSDL: the SDK bindings, zeep, Vagrant plugins, management scripts.

## How it is built

- `oxy-idl` reads VirtualBox's interface description (`VirtualBox.xidl`) at build time and generates the WSDL served at `?wsdl` and `vboxwebService.wsdl`, the enums and result codes, one Rust trait per interface whose methods answer `E_NOTIMPL` until implemented, and the SOAP glue for every web-mapped operation. The description is in this repository (`crates/oxy-idl/idl`, with its origin); `VBOX_XIDL` names another version's file.
- `src/impls` implements the interfaces the clients use: `IVirtualBox`, `IMachine` (registered, session and new machines, snapshots), `ISession`, `IConsole`, `IProgress`, `IEventSource` and events, `IMedium`, storage controllers and attachments, network adapters and NAT engines, graphics, audio, VRDE, USB filters, firmware and platform settings, `INvramStore` and `IUefiVariableStore`, `IAppliance` and virtual system descriptions, `IHost` with host interfaces and USB devices, `ISystemProperties`, DHCP servers and their configs, NAT and host-only networks, `IVirtualBoxErrorInfo`, and the web-only `IWebsessionManager` and `IManagedObjectRef`.
- `src/core` is what those objects stand on. It keeps machines and media in the same store `VBoxManage` uses, so both front ends see the same machines. Operations `VBoxManage` has (start, power off, save state, snapshots, clones, media, appliances, guest properties, shared folders, encryption) run that command in-process through `vbox-cli`, with its output captured and its error turned back into the API error; settings changes edit the machine model and push it to the engine. Sessions, locks, transient machine states and events live in the service process.
- DHCP servers, NAT networks and host-only networks are kept in `VirtualBox.xml` with VirtualBox's rules; a started NAT network is an engine private network (`natnet-<name>`), a host-only interface an engine host network (`hostonly-<name>`), with IPv4 only.

## UEFI variable store

`IMachine::nonVolatileStore` gives the store of a registered EFI machine that is off: variables listed, read, added, changed and deleted, platform key, KEK, db, dbx and machine owner key entries added (certificates in DER, SHA-256 hashes), secure boot switched. It is the code of `modifynvram` (see `vboxmanage-mapping.md`). Changes need the session machine and take effect at once, not with `saveSettings`; when EFI firmware was chosen in the same session, the session's settings are saved first. A machine that is not registered has no store yet (`VBOX_E_INVALID_OBJECT_STATE`). `addVariable` takes the attributes `NonVolatile`, `BootServiceAccess` and `RuntimeAccess`; the authenticated ones and `HwErrorRecord` answer `VBOX_E_NOT_SUPPORTED`.

`launchVMProcess` starts every machine without a window, whatever type is asked for: this is a service. Settings without effect are not reported; `VBoxManage` says them.

## Not offered, and why

| API | Why |
|---|---|
| `IMedium::mergeTo` from a parent into its child | the engine merges a layer into its parent only; merging towards the parent, `IMedium::reset` and `createDiffStorage` work |
| `IUnattended` | not offered |
| Cloud providers, extension packs, VRDE bitmaps | nothing in the engine to serve them; the methods answer `E_NOTIMPL` |
| `IConsole::attachUSBDevice` capture file | the device is passed to the guest; its traffic is not recorded |

## Tests

`cargo test -p oxy-svc` runs the service in-process on a temporary store with the stand-in for `oxy`: WSDL, logon and references, authentication, fault shapes, reference expiry, machine life cycle, start, pause, snapshot and power off with events, launch failure, unregister and delete, appliance export and import, cloning, SOAP 1.2, DHCP, NAT and host-only networks, medium operations, autostart, encryption of media and machines, TLS with an encrypted key, PAM and external authentication, and the binary. Ignored until asked for: the UEFI variable store (needs the engine, `make test-engine`) and a zeep client generated from the served WSDL (needs `python3` with zeep).
