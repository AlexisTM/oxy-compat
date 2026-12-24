// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::*;
use crate::error::{Ctx, Unhandled, argument, failure};
use crate::getopt::{F_HEX, F_INDEX, GetOpt, INIT_NO_STD_OPTS, Next, Opt, OptDef, Req, opt, optf};
use crate::values::{self, NumStatus};

const NAME: i32 = 1000;
const GROUPS: i32 = 1001;
const DESCRIPTION: i32 = 1002;
const OSTYPE: i32 = 1003;
const ICONFILE: i32 = 1004;
const MEMORY: i32 = 1005;
const PAGEFUSION: i32 = 1006;
const VRAM: i32 = 1007;
const FIRMWARE: i32 = 1008;
const ACPI: i32 = 1009;
const IOAPIC: i32 = 1010;
const CPUID_PORTABILITY: i32 = 1011;
const PARAVIRTPROVIDER: i32 = 1012;
const PARAVIRTDEBUG: i32 = 1013;
const CPUS: i32 = 1014;
const CPUHOTPLUG: i32 = 1015;
const CPU_PROFILE: i32 = 1016;
const PLUGCPU: i32 = 1017;
const UNPLUGCPU: i32 = 1018;
const GRAPHICSCONTROLLER: i32 = 1019;
const MONITORCOUNT: i32 = 1020;
const ACCELERATE3D: i32 = 1021;
const ACCELERATE2DVIDEO: i32 = 1022;
const FWLOGOFADEIN: i32 = 1023;
const FWLOGOFADEOUT: i32 = 1024;
const FWLOGODISPLAYTIME: i32 = 1025;
const FWLOGOIMAGEPATH: i32 = 1026;
const FWBOOTMENU: i32 = 1027;
const FWAPIC: i32 = 1028;
const FWSYSTEMTIMEOFFSET: i32 = 1029;
const FWPXEDEBUG: i32 = 1030;
const SYSTEMUUIDLE: i32 = 1031;
const FWAUTOSERIALNUMGEN: i32 = 1032;
const BOOT: i32 = 1033;
const HDA: i32 = 1034;
const HDB: i32 = 1035;
const HDD: i32 = 1036;
const IDECONTROLLER: i32 = 1037;
const SATAPORTCOUNT: i32 = 1038;
const SATAPORT: i32 = 1039;
const SATA: i32 = 1040;
const SCSIPORT: i32 = 1041;
const SCSITYPE: i32 = 1042;
const SCSI: i32 = 1043;
const DVDPASSTHROUGH: i32 = 1044;
const DVD: i32 = 1045;
const FLOPPY: i32 = 1046;
const NICTRACEFILE: i32 = 1047;
const NICTRACE: i32 = 1048;
const NICPROPERTY: i32 = 1049;
const NICTYPE: i32 = 1050;
const NICSPEED: i32 = 1051;
const NICBOOTPRIO: i32 = 1052;
const NICPROMISC: i32 = 1053;
const NICBWGROUP: i32 = 1054;
const NIC: i32 = 1055;
const CABLECONNECTED: i32 = 1056;
const BRIDGEADAPTER: i32 = 1057;
const CLOUDNET: i32 = 1058;
const HOSTONLYADAPTER: i32 = 1059;
const INTNET: i32 = 1060;
const GENERICDRV: i32 = 1061;
const NATNETWORKNAME: i32 = 1062;
const NATNET: i32 = 1063;
const NATBINDIP: i32 = 1064;
const NATSETTINGS: i32 = 1065;
const NATPF: i32 = 1066;
const NATALIASMODE: i32 = 1067;
const NATTFTPPREFIX: i32 = 1068;
const NATTFTPFILE: i32 = 1069;
const NATTFTPSERVER: i32 = 1070;
const NATDNSPASSDOMAIN: i32 = 1071;
const NATDNSPROXY: i32 = 1072;
const NATDNSHOSTRESOLVER: i32 = 1073;
const NATLOCALHOSTREACHABLE: i32 = 1074;
const NATFORWARD_BROADCAST: i32 = 1075;
const NATENABLETFTP: i32 = 1076;
const MACADDRESS: i32 = 1077;
const HIDPTR: i32 = 1078;
const HIDKBD: i32 = 1079;
const UARTMODE: i32 = 1080;
const UARTTYPE: i32 = 1081;
const UART: i32 = 1082;
const LPTMODE: i32 = 1083;
const LPT: i32 = 1084;
const GUESTMEMORYBALLOON: i32 = 1085;
const AUDIOCONTROLLER: i32 = 1086;
const AUDIOCODEC: i32 = 1087;
const AUDIODRIVER: i32 = 1088;
const AUDIOENABLED: i32 = 1089;
const AUDIO: i32 = 1090;
const AUDIOIN: i32 = 1091;
const AUDIOOUT: i32 = 1092;
const CLIPBOARD_MODE: i32 = 1093;
const CLIPBOARD_FILE_TRANSFERS: i32 = 1094;
const DRAGANDDROP: i32 = 1095;
const VRDPPORT: i32 = 1096;
const VRDPADDRESS: i32 = 1097;
const VRDPAUTHTYPE: i32 = 1098;
const VRDPMULTICON: i32 = 1099;
const VRDPREUSECON: i32 = 1100;
const VRDPVIDEOCHANNEL: i32 = 1101;
const VRDPVIDEOCHANNELQUALITY: i32 = 1102;
const VRDP: i32 = 1103;
const VRDEPROPERTY: i32 = 1104;
const VRDEPORT: i32 = 1105;
const VRDEADDRESS: i32 = 1106;
const VRDEAUTHTYPE: i32 = 1107;
const VRDEAUTHLIBRARY: i32 = 1108;
const VRDEMULTICON: i32 = 1109;
const VRDEREUSECON: i32 = 1110;
const VRDEVIDEOCHANNEL: i32 = 1111;
const VRDEVIDEOCHANNELQUALITY: i32 = 1112;
const VRDE_EXTPACK: i32 = 1113;
const VRDE: i32 = 1114;
const RTCUSEUTC: i32 = 1115;
const USBRENAME: i32 = 1116;
const USBXHCI: i32 = 1117;
const USBEHCI: i32 = 1118;
const USBOHCI: i32 = 1119;
const SNAPSHOTFOLDER: i32 = 1120;
const TELEPORTER_ENABLED: i32 = 1121;
const TELEPORTER_PORT: i32 = 1122;
const TELEPORTER_ADDRESS: i32 = 1123;
const TELEPORTER_PASSWORD: i32 = 1124;
const TELEPORTER_PASSWORD_FILE: i32 = 1125;
const TRACING_ENABLED: i32 = 1126;
const TRACING_CONFIG: i32 = 1127;
const TRACING_ALLOW_VM_ACCESS: i32 = 1128;
const HARDWARE_UUID: i32 = 1129;
const IOCACHE: i32 = 1130;
const IOCACHESIZE: i32 = 1131;
const CPU_EXECUTION_CAP: i32 = 1132;
const AUTOSTART_ENABLED: i32 = 1133;
const AUTOSTART_DELAY: i32 = 1134;
const AUTOSTOP_TYPE: i32 = 1135;
const ATTACH_PCI: i32 = 1136;
const DETACH_PCI: i32 = 1137;
const USBCARDREADER: i32 = 1138;
const RECORDING: i32 = 1139;
const RECORDING_SCREENS: i32 = 1141;
const RECORDING_FILENAME: i32 = 1142;
const RECORDING_VIDEO_RES: i32 = 1145;
const RECORDING_VIDEO_RATE: i32 = 1146;
const RECORDING_VIDEO_FPS: i32 = 1147;
const RECORDING_VIDEO_SCALING_MODE: i32 = 1148;
const RECORDING_MAXTIME: i32 = 1149;
const RECORDING_MAXSIZE: i32 = 1150;
const RECORDING_OPTIONS: i32 = 1151;
const CHIPSET: i32 = 1152;
const IOMMU: i32 = 1153;
const TPM_LOCATION: i32 = 1154;
const TPM_TYPE: i32 = 1155;
const DEFAULTFRONTEND: i32 = 1156;
const VMPROC_PRIORITY: i32 = 1157;
const VMEXEC_ENGINE: i32 = 1158;
const TESTING_ENABLED: i32 = 1159;
const TESTING_MMIO: i32 = 1160;
const TESTING_CFG_DWORD: i32 = 1161;
const GUEST_DEBUG_PROVIDER: i32 = 1162;
const GUEST_DEBUG_IO_PROVIDER: i32 = 1163;
const GUEST_DEBUG_ADDRESS: i32 = 1164;
const GUEST_DEBUG_PORT: i32 = 1165;
const NESTED_HW_VIRT: i32 = 1166;
const X86_APIC: i32 = 1167;
const X86_DELCPUID: i32 = 1168;
const X86_DELCPUID_OLD: i32 = 1169;
const X86_DELALLCPUID: i32 = 1170;
const X86_HPET: i32 = 1171;
const X86_HWVIRTEX: i32 = 1172;
const X86_IBPB_ON_VM_ENTRY: i32 = 1173;
const X86_IBPB_ON_VM_EXIT: i32 = 1174;
const X86_L1D_FLUSH_ON_SCHED: i32 = 1175;
const X86_L1D_FLUSH_ON_VM_ENTRY: i32 = 1176;
const X86_LARGEPAGES: i32 = 1177;
const X86_LONGMODE: i32 = 1178;
const X86_MDS_CLEAR_ON_SCHED: i32 = 1179;
const X86_MDS_CLEAR_ON_VM_ENTRY: i32 = 1180;
const X86_NESTEDPAGING: i32 = 1181;
const X86_PAE: i32 = 1182;
const X86_SETCPUID: i32 = 1183;
const X86_SPEC_CTRL: i32 = 1184;
const X86_TFRESET: i32 = 1185;
const X86_VIRT_VMSAVE_VMLOAD: i32 = 1186;
const X86_VTXUX: i32 = 1187;
const X86_VTXVPID: i32 = 1188;
const X86_X2APIC: i32 = 1189;
const ARM_GIC_ITS: i32 = 1190;
// Darwin-only in VirtualBox (VBOX_WITH_VMNET); accepted here for Vagrant/Packer templates.
const HOSTONLYNET: i32 = 1191;

use Req::{BoolOnOff as ONOFF, I32, I64, Nothing as NOTHING, String as STR, U32, U32OptionalPair as U32OPTPAIR};

const IX: u32 = F_INDEX;

static OPTS: &[OptDef] = &[
    opt("--name", NAME, STR),
    opt("--groups", GROUPS, STR),
    opt("--description", DESCRIPTION, STR),
    opt("--os-type", OSTYPE, STR),
    opt("--ostype", OSTYPE, STR),
    opt("--icon-file", ICONFILE, STR),
    opt("--iconfile", ICONFILE, STR),
    opt("--memory", MEMORY, U32),
    opt("--page-fusion", PAGEFUSION, ONOFF),
    opt("--pagefusion", PAGEFUSION, ONOFF),
    opt("--vram", VRAM, U32),
    opt("--firmware", FIRMWARE, STR),
    opt("--acpi", ACPI, ONOFF),
    opt("--ioapic", IOAPIC, ONOFF),
    opt("--cpuid-portability-level", CPUID_PORTABILITY, U32),
    opt("--paravirt-provider", PARAVIRTPROVIDER, STR),
    opt("--paravirtprovider", PARAVIRTPROVIDER, STR),
    opt("--paravirt-debug", PARAVIRTDEBUG, STR),
    opt("--paravirtdebug", PARAVIRTDEBUG, STR),
    opt("--cpus", CPUS, U32),
    opt("--cpu-hotplug", CPUHOTPLUG, ONOFF),
    opt("--cpuhotplug", CPUHOTPLUG, ONOFF),
    opt("--cpu-profile", CPU_PROFILE, STR),
    opt("--plug-cpu", PLUGCPU, U32),
    opt("--plugcpu", PLUGCPU, U32),
    opt("--unplug-cpu", UNPLUGCPU, U32),
    opt("--unplugcpu", UNPLUGCPU, U32),
    opt("--cpu-execution-cap", CPU_EXECUTION_CAP, U32),
    opt("--cpuexecutioncap", CPU_EXECUTION_CAP, U32),
    opt("--rtc-use-utc", RTCUSEUTC, ONOFF),
    opt("--rtcuseutc", RTCUSEUTC, ONOFF),
    opt("--graphicscontroller", GRAPHICSCONTROLLER, STR),
    opt("--graphicscontroller", GRAPHICSCONTROLLER, STR),
    opt("--monitor-count", MONITORCOUNT, U32),
    opt("--monitorcount", MONITORCOUNT, U32),
    opt("--accelerate-3d", ACCELERATE3D, ONOFF),
    opt("--accelerate3d", ACCELERATE3D, ONOFF),
    opt("--accelerate-2d-video", ACCELERATE2DVIDEO, ONOFF),
    opt("--accelerate2dvideo", ACCELERATE2DVIDEO, ONOFF),
    opt("--firmware-logo-fade-in", FWLOGOFADEIN, ONOFF),
    opt("--firmware-logo-fade-out", FWLOGOFADEOUT, ONOFF),
    opt("--firmware-logo-image-path", FWLOGOIMAGEPATH, STR),
    opt("--firmware-logo-display-time", FWLOGODISPLAYTIME, U32),
    opt("--firmware-boot-menu", FWBOOTMENU, STR),
    opt("--firmware-system-time-offset", FWSYSTEMTIMEOFFSET, I64),
    opt("--firmware-apic", FWAPIC, STR),
    opt("--firmware-pxe-debug", FWPXEDEBUG, ONOFF),
    opt("--bios-logo-fade-in", FWLOGOFADEIN, ONOFF),
    opt("--bioslogofadein", FWLOGOFADEIN, ONOFF),
    opt("--firmware-fade-out", FWLOGOFADEOUT, ONOFF),
    opt("--bios-logo-fade-out", FWLOGOFADEOUT, ONOFF),
    opt("--bioslogofadeout", FWLOGOFADEOUT, ONOFF),
    opt("--bios-logo-display-time", FWLOGODISPLAYTIME, U32),
    opt("--bioslogodisplaytime", FWLOGODISPLAYTIME, U32),
    opt("--bios-logo-image-path", FWLOGOIMAGEPATH, STR),
    opt("--bioslogoimagepath", FWLOGOIMAGEPATH, STR),
    opt("--bios-boot-menu", FWBOOTMENU, STR),
    opt("--biosbootmenu", FWBOOTMENU, STR),
    opt("--bios-system-time-offset", FWSYSTEMTIMEOFFSET, I64),
    opt("--biossystemtimeoffset", FWSYSTEMTIMEOFFSET, I64),
    opt("--bios-apic", FWAPIC, STR),
    opt("--biosapic", FWAPIC, STR),
    opt("--bios-pxe-debug", FWPXEDEBUG, ONOFF),
    opt("--biospxedebug", FWPXEDEBUG, ONOFF),
    opt("--system-uuid-le", SYSTEMUUIDLE, ONOFF),
    opt("--system-uuid-le", SYSTEMUUIDLE, ONOFF),
    opt("--bios-auto-serial-num-gen", FWAUTOSERIALNUMGEN, ONOFF),
    opt("--biosautoserialnumgen", FWAUTOSERIALNUMGEN, ONOFF),
    optf("--boot", BOOT, STR, IX),
    opt("--hda", HDA, STR),
    opt("--hdb", HDB, STR),
    opt("--hdd", HDD, STR),
    opt("--idec-ontroller", IDECONTROLLER, STR),
    opt("--idecontroller", IDECONTROLLER, STR),
    opt("--sata-port-count", SATAPORTCOUNT, U32),
    opt("--sataportcount", SATAPORTCOUNT, U32),
    optf("--sata-port", SATAPORT, STR, IX),
    optf("--sataport", SATAPORT, STR, IX),
    opt("--sata", SATA, STR),
    optf("--scsi-port", SCSIPORT, STR, IX),
    optf("--scsiport", SCSIPORT, STR, IX),
    opt("--scsi-type", SCSITYPE, STR),
    opt("--scsitype", SCSITYPE, STR),
    opt("--scsi", SCSI, STR),
    opt("--dvd-pass-through", DVDPASSTHROUGH, STR),
    opt("--dvdpassthrough", DVDPASSTHROUGH, STR),
    opt("--dvd", DVD, STR),
    opt("--floppy", FLOPPY, STR),
    optf("--nic-trace-file", NICTRACEFILE, STR, IX),
    optf("--nictracefile", NICTRACEFILE, STR, IX),
    optf("--nic-trace", NICTRACE, ONOFF, IX),
    optf("--nictrace", NICTRACE, ONOFF, IX),
    optf("--nic-property", NICPROPERTY, STR, IX),
    optf("--nicproperty", NICPROPERTY, STR, IX),
    optf("--nic-type", NICTYPE, STR, IX),
    optf("--nictype", NICTYPE, STR, IX),
    optf("--nic-speed", NICSPEED, U32, IX),
    optf("--nicspeed", NICSPEED, U32, IX),
    optf("--nic-boot-prio", NICBOOTPRIO, U32, IX),
    optf("--nicbootprio", NICBOOTPRIO, U32, IX),
    optf("--nic-promisc", NICPROMISC, STR, IX),
    optf("--nicpromisc", NICPROMISC, STR, IX),
    optf("--nic-bandwidth-group", NICBWGROUP, STR, IX),
    optf("--nicbandwidthgroup", NICBWGROUP, STR, IX),
    optf("--nic", NIC, STR, IX),
    optf("--cable-connected", CABLECONNECTED, ONOFF, IX),
    optf("--cableconnected", CABLECONNECTED, ONOFF, IX),
    optf("--bridge-adapter", BRIDGEADAPTER, STR, IX),
    optf("--bridgeadapter", BRIDGEADAPTER, STR, IX),
    optf("--cloud-network", CLOUDNET, STR, IX),
    optf("--cloudnetwork", CLOUDNET, STR, IX),
    optf("--host-only-adapter", HOSTONLYADAPTER, STR, IX),
    optf("--hostonlyadapter", HOSTONLYADAPTER, STR, IX),
    optf("--host-only-net", HOSTONLYNET, STR, IX),
    optf("--hostonlynet", HOSTONLYNET, STR, IX),
    optf("--intnet", INTNET, STR, IX),
    optf("--nic-generic-drv", GENERICDRV, STR, IX),
    optf("--nicgenericdrv", GENERICDRV, STR, IX),
    optf("--nat-network", NATNETWORKNAME, STR, IX),
    optf("--natnetwork", NATNETWORKNAME, STR, IX),
    optf("--nat-net", NATNET, STR, IX),
    optf("--natnet", NATNET, STR, IX),
    optf("--nat-bind-ip", NATBINDIP, STR, IX),
    optf("--natbindip", NATBINDIP, STR, IX),
    optf("--nat-settings", NATSETTINGS, STR, IX),
    optf("--natsettings", NATSETTINGS, STR, IX),
    optf("--nat-pf", NATPF, STR, IX),
    optf("--natpf", NATPF, STR, IX),
    optf("--nat-alias-mode", NATALIASMODE, STR, IX),
    optf("--nataliasmode", NATALIASMODE, STR, IX),
    optf("--nat-tftp-prefix", NATTFTPPREFIX, STR, IX),
    optf("--nattftpprefix", NATTFTPPREFIX, STR, IX),
    optf("--nat-tftp-file", NATTFTPFILE, STR, IX),
    optf("--nattftpfile", NATTFTPFILE, STR, IX),
    optf("--nat-tftp-server", NATTFTPSERVER, STR, IX),
    optf("--nattftpserver", NATTFTPSERVER, STR, IX),
    optf("--nat-dns-pass-domain", NATDNSPASSDOMAIN, ONOFF, IX),
    optf("--natdnspassdomain", NATDNSPASSDOMAIN, ONOFF, IX),
    optf("--nat-dns-proxy", NATDNSPROXY, ONOFF, IX),
    optf("--natdnsproxy", NATDNSPROXY, ONOFF, IX),
    optf("--nat-dns-host-resolver", NATDNSHOSTRESOLVER, ONOFF, IX),
    optf("--natdnshostresolver", NATDNSHOSTRESOLVER, ONOFF, IX),
    optf("--nat-localhostreachable", NATLOCALHOSTREACHABLE, ONOFF, IX),
    optf("--natlocalhostreachable", NATLOCALHOSTREACHABLE, ONOFF, IX),
    optf("--nat-forward-broadcast", NATFORWARD_BROADCAST, ONOFF, IX),
    optf("--nat-enable-tftp", NATENABLETFTP, ONOFF, IX),
    optf("--mac-address", MACADDRESS, STR, IX),
    optf("--macaddress", MACADDRESS, STR, IX),
    opt("--mouse", HIDPTR, STR),
    opt("--keyboard", HIDKBD, STR),
    optf("--uart-mode", UARTMODE, STR, IX),
    optf("--uartmode", UARTMODE, STR, IX),
    optf("--uart-type", UARTTYPE, STR, IX),
    optf("--uarttype", UARTTYPE, STR, IX),
    optf("--uart", UART, STR, IX),
    optf("--lpt-mode", LPTMODE, STR, IX),
    optf("--lptmode", LPTMODE, STR, IX),
    optf("--lpt", LPT, STR, IX),
    opt("--guest-memory-balloon", GUESTMEMORYBALLOON, U32),
    opt("--guestmemoryballoon", GUESTMEMORYBALLOON, U32),
    opt("--audio-controller", AUDIOCONTROLLER, STR),
    opt("--audiocontroller", AUDIOCONTROLLER, STR),
    opt("--audio-codec", AUDIOCODEC, STR),
    opt("--audiocodec", AUDIOCODEC, STR),
    opt("--audio", AUDIO, STR),
    opt("--audio-driver", AUDIODRIVER, STR),
    opt("--audiodriver", AUDIODRIVER, STR),
    opt("--audio-enabled", AUDIOENABLED, ONOFF),
    opt("--audioenabled", AUDIOENABLED, ONOFF),
    opt("--audio-in", AUDIOIN, ONOFF),
    opt("--audioin", AUDIOIN, ONOFF),
    opt("--audio-out", AUDIOOUT, ONOFF),
    opt("--audioout", AUDIOOUT, ONOFF),
    opt("--clipboard-mode", CLIPBOARD_MODE, STR),
    opt("--clipboard", CLIPBOARD_MODE, STR),
    opt("--clipboard-file-transfers", CLIPBOARD_FILE_TRANSFERS, STR),
    opt("--drag-and-drop", DRAGANDDROP, STR),
    opt("--draganddrop", DRAGANDDROP, STR),
    opt("--vrdp-port", VRDPPORT, STR),
    opt("--vrdpport", VRDPPORT, STR),
    opt("--vrdp-address", VRDPADDRESS, STR),
    opt("--vrdpaddress", VRDPADDRESS, STR),
    opt("--vrdp-auth-type", VRDPAUTHTYPE, STR),
    opt("--vrdpauthtype", VRDPAUTHTYPE, STR),
    opt("--vrdp-multi-con", VRDPMULTICON, ONOFF),
    opt("--vrdpmulticon", VRDPMULTICON, ONOFF),
    opt("--vrdp-reuse-con", VRDPREUSECON, ONOFF),
    opt("--vrdpreusecon", VRDPREUSECON, ONOFF),
    opt("--vrdp-video-channel", VRDPVIDEOCHANNEL, ONOFF),
    opt("--vrdpvideochannel", VRDPVIDEOCHANNEL, ONOFF),
    opt("--vrdp-video-channel-quality", VRDPVIDEOCHANNELQUALITY, STR),
    opt("--vrdpvideochannelquality", VRDPVIDEOCHANNELQUALITY, STR),
    opt("--vrdp", VRDP, ONOFF),
    opt("--vrde-property", VRDEPROPERTY, STR),
    opt("--vrdeproperty", VRDEPROPERTY, STR),
    opt("--vrde-port", VRDEPORT, STR),
    opt("--vrdeport", VRDEPORT, STR),
    opt("--vrde-address", VRDEADDRESS, STR),
    opt("--vrdeaddress", VRDEADDRESS, STR),
    opt("--vrde-auth-type", VRDEAUTHTYPE, STR),
    opt("--vrdeauthtype", VRDEAUTHTYPE, STR),
    opt("--vrde-auth-library", VRDEAUTHLIBRARY, STR),
    opt("--vrdeauthlibrary", VRDEAUTHLIBRARY, STR),
    opt("--vrde-multi-con", VRDEMULTICON, ONOFF),
    opt("--vrdemulticon", VRDEMULTICON, ONOFF),
    opt("--vrde-reuse-con", VRDEREUSECON, ONOFF),
    opt("--vrdereusecon", VRDEREUSECON, ONOFF),
    opt("--vrde-video-channel", VRDEVIDEOCHANNEL, ONOFF),
    opt("--vrdevideochannel", VRDEVIDEOCHANNEL, ONOFF),
    opt("--vrde-video-channel-quality", VRDEVIDEOCHANNELQUALITY, STR),
    opt("--vrdevideochannelquality", VRDEVIDEOCHANNELQUALITY, STR),
    opt("--vrde-extpack", VRDE_EXTPACK, STR),
    opt("--vrdeextpack", VRDE_EXTPACK, STR),
    opt("--vrde", VRDE, ONOFF),
    opt("--usb-rename", USBRENAME, STR),
    opt("--usbrename", USBRENAME, STR),
    opt("--usb-xhci", USBXHCI, ONOFF),
    opt("--usbxhci", USBXHCI, ONOFF),
    opt("--usb-ehci", USBEHCI, ONOFF),
    opt("--usbehci", USBEHCI, ONOFF),
    opt("--usb-ohci", USBOHCI, ONOFF),
    opt("--usbohci", USBOHCI, ONOFF),
    opt("--usb", USBOHCI, ONOFF),
    opt("--snapshot-folder", SNAPSHOTFOLDER, STR),
    opt("--snapshotfolder", SNAPSHOTFOLDER, STR),
    opt("--teleporter", TELEPORTER_ENABLED, ONOFF),
    opt("--teleporter-enabled", TELEPORTER_ENABLED, ONOFF),
    opt("--teleporterenabled", TELEPORTER_ENABLED, ONOFF),
    opt("--teleporter-port", TELEPORTER_PORT, U32),
    opt("--teleporterport", TELEPORTER_PORT, U32),
    opt("--teleporter-address", TELEPORTER_ADDRESS, STR),
    opt("--teleporteraddress", TELEPORTER_ADDRESS, STR),
    opt("--teleporter-password", TELEPORTER_PASSWORD, STR),
    opt("--teleporterpassword", TELEPORTER_PASSWORD, STR),
    opt("--teleporter-password-file", TELEPORTER_PASSWORD_FILE, STR),
    opt("--teleporterpasswordfile", TELEPORTER_PASSWORD_FILE, STR),
    opt("--tracing-enabled", TRACING_ENABLED, ONOFF),
    opt("--tracing-config", TRACING_CONFIG, STR),
    opt("--tracing-allow-vm-access", TRACING_ALLOW_VM_ACCESS, ONOFF),
    opt("--hardware-uuid", HARDWARE_UUID, STR),
    opt("--hardwareuuid", HARDWARE_UUID, STR),
    opt("--iocache", IOCACHE, ONOFF),
    opt("--iocache-size", IOCACHESIZE, U32),
    opt("--iocachesize", IOCACHESIZE, U32),
    opt("--chipset", CHIPSET, STR),
    opt("--iommu", IOMMU, STR),
    opt("--tpm-type", TPM_TYPE, STR),
    opt("--tpm-location", TPM_LOCATION, STR),
    opt("--recording", RECORDING, ONOFF),
    opt("--recording-screens", RECORDING_SCREENS, STR),
    opt("--recordingscreens", RECORDING_SCREENS, STR),
    opt("--recording-file", RECORDING_FILENAME, STR),
    opt("--recordingfile", RECORDING_FILENAME, STR),
    opt("--recording-max-time", RECORDING_MAXTIME, I32),
    opt("--recordingmaxtime", RECORDING_MAXTIME, I32),
    opt("--recording-max-size", RECORDING_MAXSIZE, I32),
    opt("--recordingmaxsize", RECORDING_MAXSIZE, I32),
    opt("--recording-opts", RECORDING_OPTIONS, STR),
    opt("--recordingopts", RECORDING_OPTIONS, STR),
    opt("--recording-options", RECORDING_OPTIONS, STR),
    opt("--recordingoptions", RECORDING_OPTIONS, STR),
    opt("--recording-video-res", RECORDING_VIDEO_RES, STR),
    opt("--recordingvideores", RECORDING_VIDEO_RES, STR),
    opt("--recording-video-resolution", RECORDING_VIDEO_RES, STR),
    opt("--recordingvideoresolution", RECORDING_VIDEO_RES, STR),
    opt("--recording-video-rate", RECORDING_VIDEO_RATE, U32),
    opt("--recordingvideorate", RECORDING_VIDEO_RATE, U32),
    opt("--recording-video-fps", RECORDING_VIDEO_FPS, U32),
    opt("--recordingvideofps", RECORDING_VIDEO_FPS, U32),
    opt("--recording-video-scaling-mode", RECORDING_VIDEO_SCALING_MODE, STR),
    opt("--recordingvideoscalingmode", RECORDING_VIDEO_SCALING_MODE, STR),
    opt("--autostart-enabled", AUTOSTART_ENABLED, ONOFF),
    opt("--autostart-delay", AUTOSTART_DELAY, U32),
    opt("--autostop-type", AUTOSTOP_TYPE, STR),
    opt("--pci-attach", ATTACH_PCI, STR),
    opt("--pciattach", ATTACH_PCI, STR),
    opt("--pci-detach", DETACH_PCI, STR),
    opt("--pcidetach", DETACH_PCI, STR),
    opt("--usb-card-reader", USBCARDREADER, ONOFF),
    opt("--usbcardreader", USBCARDREADER, ONOFF),
    opt("--default-frontend", DEFAULTFRONTEND, STR),
    opt("--defaultfrontend", DEFAULTFRONTEND, STR),
    opt("--vm-process-priority", VMPROC_PRIORITY, STR),
    opt("--vm-execution-engine", VMEXEC_ENGINE, STR),
    opt("--testing-enabled", TESTING_ENABLED, ONOFF),
    opt("--testing-mmio", TESTING_MMIO, ONOFF),
    optf("--testing-cfg-dword", TESTING_CFG_DWORD, U32, IX),
    opt("--guest-debug-provider", GUEST_DEBUG_PROVIDER, STR),
    opt("--guest-debug-io-provider", GUEST_DEBUG_IO_PROVIDER, STR),
    opt("--guest-debug-address", GUEST_DEBUG_ADDRESS, STR),
    opt("--guest-debug-port", GUEST_DEBUG_PORT, U32),
    opt("--x86-apic", X86_APIC, ONOFF),
    opt("--apic", X86_APIC, ONOFF),
    optf("--x86-cpuid-remove", X86_DELCPUID, U32OPTPAIR, F_HEX),
    optf("--cpuid-remove", X86_DELCPUID, U32OPTPAIR, F_HEX),
    optf("--cpuidremove", X86_DELCPUID_OLD, U32, F_HEX),
    opt("--x86-cpuid-remove-all", X86_DELALLCPUID, NOTHING),
    opt("--cpuid-remove-all", X86_DELALLCPUID, NOTHING),
    opt("--cpuidremoveall", X86_DELALLCPUID, NOTHING),
    opt("--x86-hpet", X86_HPET, ONOFF),
    opt("--hpet", X86_HPET, ONOFF),
    opt("--x86-hwvirtex", X86_HWVIRTEX, ONOFF),
    opt("--hwvirtex", X86_HWVIRTEX, ONOFF),
    opt("--x86-ibpb-on-vm-entry", X86_IBPB_ON_VM_ENTRY, ONOFF),
    opt("--ibpb-on-vm-entry", X86_IBPB_ON_VM_ENTRY, ONOFF),
    opt("--x86-ibpb-on-vm-exit", X86_IBPB_ON_VM_EXIT, ONOFF),
    opt("--ibpb-on-vm-exit", X86_IBPB_ON_VM_EXIT, ONOFF),
    opt("--x86-l1d-flush-on-sched", X86_L1D_FLUSH_ON_SCHED, ONOFF),
    opt("--l1d-flush-on-sched", X86_L1D_FLUSH_ON_SCHED, ONOFF),
    opt("--x86-l1d-flush-on-vm-entry", X86_L1D_FLUSH_ON_VM_ENTRY, ONOFF),
    opt("--l1d-flush-on-vm-entry", X86_L1D_FLUSH_ON_VM_ENTRY, ONOFF),
    opt("--x86-large-pages", X86_LARGEPAGES, ONOFF),
    opt("--large-pages", X86_LARGEPAGES, ONOFF),
    opt("--largepages", X86_LARGEPAGES, ONOFF),
    opt("--x86-long-mode", X86_LONGMODE, ONOFF),
    opt("--long-mode", X86_LONGMODE, ONOFF),
    opt("--longmode", X86_LONGMODE, ONOFF),
    opt("--x86-mds-clear-on-sched", X86_MDS_CLEAR_ON_SCHED, ONOFF),
    opt("--mds-clear-on-sched", X86_MDS_CLEAR_ON_SCHED, ONOFF),
    opt("--x86-mds-clear-on-vm-entry", X86_MDS_CLEAR_ON_VM_ENTRY, ONOFF),
    opt("--mds-clear-on-vm-entry", X86_MDS_CLEAR_ON_VM_ENTRY, ONOFF),
    opt("--x86-nested-hw-virt", NESTED_HW_VIRT, ONOFF),
    opt("--nested-hw-virt", NESTED_HW_VIRT, ONOFF),
    opt("--x86-nested-paging", X86_NESTEDPAGING, ONOFF),
    opt("--nested-paging", X86_NESTEDPAGING, ONOFF),
    opt("--nestedpaging", X86_NESTEDPAGING, ONOFF),
    opt("--x86-pae", X86_PAE, ONOFF),
    opt("--pae", X86_PAE, ONOFF),
    optf("--x86-cpuid-set", X86_SETCPUID, U32OPTPAIR, F_HEX),
    optf("--cpuid-set", X86_SETCPUID, U32OPTPAIR, F_HEX),
    optf("--cpuidset", X86_SETCPUID, U32OPTPAIR, F_HEX),
    opt("--x86-spec-ctrl", X86_SPEC_CTRL, ONOFF),
    opt("--spec-ctrl", X86_SPEC_CTRL, ONOFF),
    opt("--x86-triple-fault-reset", X86_TFRESET, ONOFF),
    opt("--triple-fault-reset", X86_TFRESET, ONOFF),
    opt("--triplefaultreset", X86_TFRESET, ONOFF),
    opt("--virt-vmsave-vmload", X86_VIRT_VMSAVE_VMLOAD, ONOFF),
    opt("--x86-virt-vmsave-vmload", X86_VIRT_VMSAVE_VMLOAD, ONOFF),
    opt("--x86-vtx-ux", X86_VTXUX, ONOFF),
    opt("--vtx-ux", X86_VTXUX, ONOFF),
    opt("--vtxux", X86_VTXUX, ONOFF),
    opt("--x86-vtx-vpid", X86_VTXVPID, ONOFF),
    opt("--vtx-vpid", X86_VTXVPID, ONOFF),
    opt("--vtxvpid", X86_VTXVPID, ONOFF),
    opt("--x86-x2apic", X86_X2APIC, ONOFF),
    opt("--x2apic", X86_X2APIC, ONOFF),
    opt("--arm-gic-its", ARM_GIC_ITS, ONOFF),
];

fn ieq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Maps a value case-insensitively through a keyword table.
fn lookup<T: Copy>(v: &str, table: &[(&str, T)]) -> Option<T> {
    table.iter().find(|(k, _)| ieq(v, k)).map(|&(_, t)| t)
}

fn none_to_opt(v: &str) -> Option<String> {
    if ieq(v, "none") { None } else { Some(v.to_string()) }
}

/// RT_C_IS_SPACE.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

/// The comma separated terms as ITERATE_TO_NEXT_TERM and RTStrStrip cut
/// them: leading blanks go from every term, trailing blanks only from the
/// last one, which keeps any further commas. `None` when there are fewer
/// than `n` terms.
fn split_terms(s: &str, n: usize) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(n);
    let mut rest = s;
    for _ in 0..n - 1 {
        let comma = rest.find(',')?;
        out.push(rest[..comma].trim_start_matches(is_space).to_string());
        rest = &rest[comma + 1..];
    }
    out.push(rest.trim_matches(is_space).to_string());
    Some(out)
}

/// parsePci: `dom:bus:dev.fn` in hex, `u32::MAX` on error.
fn parse_pci(s: &str) -> u32 {
    let p = values::str_to_u16_ex(s, 16);
    if !p.status.is_success() || !s[p.consumed..].starts_with(':') {
        return u32::MAX;
    }
    let domain = p.value as u32;
    let mut rest = &s[p.consumed + 1..];
    let mut vals = [0u32; 3];
    for (i, sep) in [Some(':'), Some('.'), None].into_iter().enumerate() {
        let p = values::str_to_u8_ex(rest, 16);
        if !p.status.is_success() {
            return u32::MAX;
        }
        vals[i] = p.value as u32;
        rest = &rest[p.consumed..];
        if let Some(sep) = sep {
            if !rest.starts_with(sep) {
                return u32::MAX;
            }
            rest = &rest[1..];
        }
    }
    (domain << 16) | (vals[0] << 8) | (vals[1] << 3) | vals[2]
}

/// parseScreens, without the monitor count check.
fn parse_screens(s: &str) -> Option<RecordingScreens> {
    if ieq(s, "all") {
        return Some(RecordingScreens::All);
    }
    if ieq(s, "none") {
        return Some(RecordingScreens::None);
    }
    let mut list = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let p = values::str_to_u32_ex(rest, 0);
        if !p.status.is_success() {
            return None;
        }
        rest = &rest[p.consumed..];
        if !rest.is_empty() {
            rest = rest.trim_start_matches(is_space);
            rest = rest.strip_prefix(',')?;
        }
        list.push(p.value);
    }
    Some(RecordingScreens::List(list))
}

/// RTPathAbs against the current directory.
fn path_abs(p: &str) -> Option<String> {
    let full = if p.starts_with('/') {
        p.to_string()
    } else {
        let cwd = std::env::current_dir().ok()?;
        format!("{}/{}", cwd.to_str()?, p)
    };
    let mut parts: Vec<&str> = Vec::new();
    for c in full.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// RTStrToUInt32Ex(psz, NULL, 0) == VINF_SUCCESS and non-zero.
fn io_base(s: &str) -> Option<u32> {
    let p = values::str_to_u32_ex(s, 0);
    (p.status == NumStatus::Ok && p.value != 0).then_some(p.value)
}

/// CHECK_ERROR output (errorprint.cpp) for a session machine call failing with E_INVALIDARG.
fn com_invalid_arg(msg: String, call: &str, line: u32) -> CliError {
    CliError::new(ExitCode::Failure)
        .push(
            Stream::Stderr,
            Piece::Error(format!(
                "{msg}\nDetails: code NS_ERROR_INVALID_ARG (0x80070057), component SessionMachine, interface IMachine, callee nsISupports\n"
            )),
        )
        .push(Stream::Stderr, Piece::Error(format!("Context: \"{call}\" at line {line} of file VBoxManageModifyVM.cpp\n")))
}

const SERIAL_PORTS: u32 = 4;
const PARALLEL_PORTS: u32 = 2;

fn check_serial(port: u32, line: u32) -> Result<(), CliError> {
    let slot = port.wrapping_sub(1);
    if slot < SERIAL_PORTS {
        return Ok(());
    }
    Err(com_invalid_arg(
        format!("Serial port slot {slot} is out of bounds (max {SERIAL_PORTS})"),
        "GetSerialPort(GetOptState.uIndex - 1, uart.asOutParam())",
        line,
    ))
}

fn check_parallel(port: u32, line: u32) -> Result<(), CliError> {
    let slot = port.wrapping_sub(1);
    if slot < PARALLEL_PORTS {
        return Ok(());
    }
    Err(com_invalid_arg(
        format!("Parallel port slot {slot} is out of bounds (max {PARALLEL_PORTS})"),
        "GetParallelPort(GetOptState.uIndex - 1, lpt.asOutParam())",
        line,
    ))
}

/// RTGetOpt failures land in the C default case, which reports them through
/// errorGetOpt but then exits with RTEXITCODE_FAILURE.
fn getopt_failure(ctx: &Ctx, u: Unhandled) -> CliError {
    let mut e = ctx.get_opt(u);
    e.code = ExitCode::Failure;
    e
}

fn missing_or_invalid(ctx: &Ctx, o: &Opt) -> CliError {
    ctx.syntax(format!("Missing or invalid argument to '{}'", o.def.long))
}

/// Parses `modifyvm <uuid|vmname> [options]`.
pub fn parse_modifyvm(_name: &str, args: &[String]) -> Result<ModifyVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Modifyvm);
    if args.len() < 2 {
        return Err(ctx.syntax("Not enough parameters"));
    }
    let mut g = GetOpt::new(args, OPTS, 1, INIT_NO_STD_OPTS);
    let mut ops: Vec<ModifyVmOp> = Vec::new();
    loop {
        let r = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => handle(&ctx, &mut g, o, &mut ops),
            Ok(Next::NonOption(s)) => Err(getopt_failure(&ctx, Unhandled::NonOption(s))),
            Err(e) => Err(getopt_failure(&ctx, e.into())),
        };
        if let Err(mut e) = r {
            // Warnings for the options already applied come out first.
            let mut pieces: Vec<(Stream, Piece)> = ops
                .iter()
                .filter_map(|op| match op {
                    ModifyVmOp::Warning(w) => Some((Stream::Stderr, Piece::Text(w.clone()))),
                    _ => None,
                })
                .collect();
            pieces.append(&mut e.pieces);
            e.pieces = pieces;
            return Err(e);
        }
    }
    Ok(ModifyVm { vm: args[0].clone(), ops })
}

fn vrdp_warning(ops: &mut Vec<ModifyVmOp>, suffix: &str) {
    ops.push(ModifyVmOp::Warning(format!("Warning: '--vrdp{suffix}' is deprecated. Use '--vrde{suffix}'.\n")));
}

fn handle(ctx: &Ctx, g: &mut GetOpt, o: Opt, ops: &mut Vec<ModifyVmOp>) -> Result<(), CliError> {
    use ModifyVmOp as Op;
    let s = o.value.as_str().to_string();
    let f = o.value.bool();
    let u = o.value.u32();
    let idx = o.index.unwrap_or(u32::MAX);
    let op = match o.id {
        NAME => Op::Name(s),
        GROUPS => Op::Groups(s.split(',').map(str::to_string).collect()),
        DESCRIPTION => Op::Description(s),
        OSTYPE => Op::OsType(s),
        ICONFILE => Op::IconFile(s),
        MEMORY => Op::Memory(u),
        PAGEFUSION => Op::PageFusion(f),
        VRAM => Op::Vram(u),
        FIRMWARE => {
            use FirmwareType::*;
            let t = [("efi", Efi), ("efi32", Efi32), ("efi64", Efi64), ("efidual", EfiDual), ("bios", Bios)];
            Op::Firmware(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --firmware argument '{s}'")))?)
        }
        ACPI => Op::Acpi(f),
        IOAPIC => Op::IoApic(f),
        CPUID_PORTABILITY => Op::CpuIdPortabilityLevel(u),
        PARAVIRTPROVIDER => {
            use ParavirtProvider::*;
            let t = [
                ("none", None),
                ("disabled", None),
                ("default", Default),
                ("legacy", Legacy),
                ("minimal", Minimal),
                ("hyperv", HyperV),
                ("kvm", Kvm),
            ];
            Op::ParavirtProvider(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --paravirtprovider argument '{s}'")))?)
        }
        PARAVIRTDEBUG => Op::ParavirtDebug(s),
        CPUS => Op::Cpus(u),
        RTCUSEUTC => Op::RtcUseUtc(f),
        CPUHOTPLUG => Op::CpuHotPlug(f),
        CPU_PROFILE => Op::CpuProfile(s),
        PLUGCPU => Op::PlugCpu(u),
        UNPLUGCPU => Op::UnplugCpu(u),
        CPU_EXECUTION_CAP => Op::CpuExecutionCap(u),
        GRAPHICSCONTROLLER => {
            use GraphicsController::*;
            let t = [
                ("none", Null),
                ("disabled", Null),
                ("vboxvga", VBoxVga),
                ("vbox", VBoxVga),
                ("vga", VBoxVga),
                ("vesa", VBoxVga),
                ("vmsvga", VmSvga),
                ("vmware", VmSvga),
                ("vboxsvga", VBoxSvga),
                ("svga", VBoxSvga),
                ("qemuramfb", QemuRamFb),
                ("qemu-ramfb", QemuRamFb),
            ];
            Op::GraphicsController(
                lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --graphicscontroller argument '{s}'")))?,
            )
        }
        MONITORCOUNT => Op::MonitorCount(u),
        ACCELERATE3D => Op::Accelerate3d(f),
        ACCELERATE2DVIDEO => {
            Op::Warning("Warning: '--accelerate-2d-video' is deprecated and will be removed in a future version\n".into())
        }
        FWLOGOFADEIN => Op::FirmwareLogoFadeIn(f),
        FWLOGOFADEOUT => Op::FirmwareLogoFadeOut(f),
        FWLOGODISPLAYTIME => Op::FirmwareLogoDisplayTime(u),
        FWLOGOIMAGEPATH => Op::FirmwareLogoImagePath(s),
        FWBOOTMENU => {
            use BootMenuMode::*;
            let t = [("disabled", Disabled), ("menuonly", MenuOnly), ("messageandmenu", MessageAndMenu)];
            Op::FirmwareBootMenu(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --biosbootmenu argument '{s}'")))?)
        }
        FWAPIC => {
            use ApicMode::*;
            let t = [("disabled", Disabled), ("apic", Apic), ("lapic", Apic), ("xapic", Apic), ("x2apic", X2Apic)];
            Op::FirmwareApic(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --biosapic argument '{s}'")))?)
        }
        FWSYSTEMTIMEOFFSET => Op::FirmwareSystemTimeOffset(o.value.i64()),
        FWPXEDEBUG => Op::FirmwarePxeDebug(f),
        SYSTEMUUIDLE => Op::SystemUuidLe(f),
        FWAUTOSERIALNUMGEN => Op::FirmwareAutoSerialNumGen(f),
        BOOT => {
            use BootDevice::*;
            let t = [("none", (None, 1274)), ("floppy", (Floppy, 1278)), ("dvd", (Dvd, 1282)), ("disk", (Disk, 1286)), ("net", (Net, 1290))];
            let (device, line) = lookup(&s, &t).ok_or_else(|| argument(format!("Invalid boot device '{s}'")))?;
            if !(1..=4).contains(&idx) {
                let ty = match device {
                    None => "Null",
                    Floppy => "Floppy",
                    Dvd => "DVD",
                    Disk => "HardDisk",
                    Net => "Network",
                };
                return Err(com_invalid_arg(
                    format!("Invalid boot position: {idx} (must be in range [1, 4])"),
                    &format!("SetBootOrder(GetOptState.uIndex, DeviceType_{ty})"),
                    line,
                ));
            }
            Op::Boot { position: idx, device }
        }
        HDA | HDB | HDD | SATAPORT => {
            let slot = match o.id {
                HDA => LegacyDiskSlot::Hda,
                HDB => LegacyDiskSlot::Hdb,
                HDD => LegacyDiskSlot::Hdd,
                _ => LegacyDiskSlot::SataPort(idx),
            };
            Op::LegacyDisk { slot, medium: none_to_opt(&s) }
        }
        IDECONTROLLER => {
            use IdeControllerType::*;
            let t = [("PIIX3", Piix3), ("PIIX4", Piix4), ("ICH6", Ich6)];
            Op::IdeController(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --idecontroller argument '{s}'")))?)
        }
        SATAPORTCOUNT => Op::SataPortCount(u),
        SATA => {
            let t = [("on", true), ("enable", true), ("off", false), ("disable", false)];
            Op::Sata(lookup(&s, &t).ok_or_else(|| argument(format!("Invalid --usb argument '{s}'")))?)
        }
        SCSIPORT => Op::ScsiPort { port: idx, medium: none_to_opt(&s) },
        SCSITYPE => {
            let t = [("LsiLogic", ScsiType::LsiLogic), ("BusLogic", ScsiType::BusLogic)];
            Op::ScsiType(lookup(&s, &t).ok_or_else(|| argument(format!("Invalid --scsitype argument '{s}'")))?)
        }
        SCSI => {
            let t = [("on", true), ("enable", true), ("off", false), ("disable", false)];
            // Anything else is silently ignored.
            match lookup(&s, &t) {
                Some(v) => Op::Scsi(v),
                None => return Ok(()),
            }
        }
        DVDPASSTHROUGH => Op::DvdPassthrough(ieq(&s, "on")),
        DVD => Op::Dvd(if ieq(&s, "none") {
            DvdMedium::Empty
        } else if s.len() >= 5 && s.is_char_boundary(5) && ieq(&s[..5], "host:") {
            DvdMedium::Host(s[5..].to_string())
        } else {
            DvdMedium::Medium(s)
        }),
        FLOPPY => Op::Floppy(if ieq(&s, "disabled") {
            FloppyMedium::Disabled
        } else if ieq(&s, "none") || ieq(&s, "empty") {
            FloppyMedium::Empty
        } else if s.len() >= 5 && s.is_char_boundary(5) && ieq(&s[..5], "host:") {
            FloppyMedium::Host(s[5..].to_string())
        } else {
            FloppyMedium::Medium(s)
        }),
        NICTRACEFILE => Op::NicTraceFile { nic: idx, file: s },
        NICTRACE => Op::NicTrace { nic: idx, enabled: f },
        NICPROPERTY => match s.split_once('=') {
            Some((name, value)) => Op::NicProperty { nic: idx, name: name.into(), value: value.into() },
            None => return Err(failure(format!("Invalid --nicproperty{idx} argument '{s}'"))),
        },
        NICTYPE => {
            use NicType::*;
            let t = [
                ("Am79C970A", Am79C970A),
                ("Am79C973", Am79C973),
                ("Am79C960", Am79C960),
                ("82540EM", I82540EM),
                ("82543GC", I82543GC),
                ("82545EM", I82545EM),
                ("82583V", I82583V),
                ("82574", I82574),
                ("virtio", Virtio),
                ("NE1000", Ne1000),
                ("NE2000", Ne2000),
                ("WD8003", Wd8003),
                ("WD8013", Wd8013),
                ("3C503", Elnk2),
                ("3C501", Elnk1),
                ("usbnet", UsbNet),
            ];
            let nic_type =
                lookup(&s, &t).ok_or_else(|| failure(format!("Invalid NIC type '{s}' specified for NIC {idx}")))?;
            Op::NicType { nic: idx, nic_type }
        }
        NICSPEED => Op::NicSpeed { nic: idx, kbps: u },
        NICBOOTPRIO => {
            if u > 4 {
                return Err(failure(format!("Invalid boot priority '{u}' specfied for NIC {idx}")));
            }
            Op::NicBootPriority { nic: idx, priority: u }
        }
        NICPROMISC => {
            use PromiscPolicy::*;
            let t = [("deny", Deny), ("allow-vms", AllowNetwork), ("allow-network", AllowNetwork), ("allow-all", AllowAll)];
            let policy = lookup(&s, &t).ok_or_else(|| failure(format!("Unknown promiscuous mode policy '{s}'")))?;
            Op::NicPromisc { nic: idx, policy }
        }
        NICBWGROUP => Op::NicBandwidthGroup { nic: idx, group: none_to_opt(&s) },
        NIC => {
            use NicAttachment::*;
            let t = [
                ("none", None),
                ("null", Null),
                ("nat", Nat),
                ("bridged", Bridged),
                ("hostif", Bridged),
                ("intnet", Internal),
                ("hostonly", HostOnly),
                ("hostonlynet", HostOnlyNetwork),
                ("generic", Generic),
                ("natnetwork", NatNetwork),
                ("cloud", Cloud),
            ];
            let attachment =
                lookup(&s, &t).ok_or_else(|| failure(format!("Invalid type '{s}' specfied for NIC {idx}")))?;
            Op::Nic { nic: idx, attachment }
        }
        CABLECONNECTED => Op::CableConnected { nic: idx, connected: f },
        BRIDGEADAPTER => Op::BridgeAdapter { nic: idx, adapter: none_to_opt(&s) },
        CLOUDNET => Op::CloudNetwork { nic: idx, network: none_to_opt(&s) },
        HOSTONLYADAPTER => Op::HostOnlyAdapter { nic: idx, adapter: none_to_opt(&s) },
        HOSTONLYNET => Op::HostOnlyNetwork { nic: idx, network: none_to_opt(&s) },
        INTNET => Op::IntNet { nic: idx, network: none_to_opt(&s) },
        GENERICDRV => Op::NicGenericDriver { nic: idx, driver: s },
        NATNETWORKNAME => Op::NatNetwork { nic: idx, network: s },
        NATNET => Op::NatNet { nic: idx, network: if ieq(&s, "default") { String::new() } else { s } },
        NATBINDIP => Op::NatBindIp { nic: idx, ip: s },
        NATSETTINGS => {
            let t = split_terms(&s, 5).ok_or_else(|| missing_or_invalid(ctx, &o))?;
            let n = |i: usize| values::rt_str_to_u32(&t[i]);
            let settings = NatSettings { mtu: n(0), sock_snd: n(1), sock_rcv: n(2), tcp_snd: n(3), tcp_rcv: n(4) };
            Op::NatSettings { nic: idx, settings }
        }
        NATPF => {
            if s == "delete" {
                let (_, name) = g.fetch_value(Req::String, 0).map_err(|_| ctx.syntax("Not enough parameters"))?;
                Op::NatPfDelete { nic: idx, name }
            } else {
                let t = split_terms(&s, 6).ok_or_else(|| missing_or_invalid(ctx, &o))?;
                let proto = if ieq(&t[1], "udp") {
                    NatProtocol::Udp
                } else if ieq(&t[1], "tcp") {
                    NatProtocol::Tcp
                } else {
                    return Err(failure(format!("Invalid proto '{s}' specfied for NIC {idx}")));
                };
                let rule = NatPfRule {
                    name: t[0].clone(),
                    proto,
                    host_ip: t[2].clone(),
                    host_port: values::rt_str_to_u16(&t[3]),
                    guest_ip: t[4].clone(),
                    guest_port: values::rt_str_to_u16(&t[5]),
                };
                Op::NatPfAdd { nic: idx, rule }
            }
        }
        NATALIASMODE => {
            let mut mode = 0;
            if s != "default" {
                for token in s.split(',') {
                    if token.starts_with("log") {
                        mode |= NAT_ALIAS_LOG;
                    } else if token.starts_with("proxyonly") {
                        mode |= NAT_ALIAS_PROXY_ONLY;
                    } else if token.starts_with("sameports") {
                        mode |= NAT_ALIAS_USE_SAME_PORTS;
                    }
                }
            }
            Op::NatAliasMode { nic: idx, mode }
        }
        NATTFTPPREFIX => Op::NatTftpPrefix { nic: idx, prefix: s },
        NATTFTPFILE => Op::NatTftpFile { nic: idx, file: s },
        NATTFTPSERVER => Op::NatTftpServer { nic: idx, server: s },
        NATDNSPASSDOMAIN => Op::NatDnsPassDomain { nic: idx, enabled: f },
        NATDNSPROXY => Op::NatDnsProxy { nic: idx, enabled: f },
        NATDNSHOSTRESOLVER => Op::NatDnsHostResolver { nic: idx, enabled: f },
        NATLOCALHOSTREACHABLE => Op::NatLocalhostReachable { nic: idx, enabled: f },
        NATFORWARD_BROADCAST => Op::NatForwardBroadcast { nic: idx, enabled: f },
        NATENABLETFTP => Op::NatEnableTftp { nic: idx, enabled: f },
        MACADDRESS => Op::MacAddress { nic: idx, mac: if ieq(&s, "auto") { None } else { Some(s) } },
        HIDPTR => {
            use PointingHid::*;
            let t = [
                ("ps2", Ps2Mouse),
                ("usb", UsbMouse),
                ("usbtablet", UsbTablet),
                ("usbmultitouch", UsbMultiTouch),
                ("usbmtscreenpluspad", UsbMultiTouchScreenPlusPad),
                ("none", None),
            ];
            Op::Mouse(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid type '{s}' specfied for pointing device")))?)
        }
        HIDKBD => {
            use KeyboardHid::*;
            let t = [("ps2", Ps2), ("usb", Usb), ("none", None)];
            Op::Keyboard(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid type '{s}' specfied for keyboard")))?)
        }
        UARTMODE => {
            check_serial(idx, 2594)?;
            let mode = if ieq(&s, "disconnected") {
                UartMode::Disconnected
            } else if ["server", "client", "tcpserver", "tcpclient", "file"].iter().any(|k| ieq(&s, k)) {
                let (_, path) = g.fetch_value(Req::String, 0).map_err(|_| missing_or_invalid(ctx, &o))?;
                match s.to_ascii_lowercase().as_str() {
                    "server" => UartMode::Server(path),
                    "client" => UartMode::Client(path),
                    "tcpserver" => UartMode::TcpServer(path),
                    "tcpclient" => UartMode::TcpClient(path),
                    _ => UartMode::File(path),
                }
            } else {
                UartMode::Device(s)
            };
            Op::UartMode { port: idx, mode }
        }
        UARTTYPE => {
            check_serial(idx, 2651)?;
            use UartType::*;
            let t = [("16450", U16450), ("16550A", U16550A), ("16750", U16750)];
            let uart_type = lookup(&s, &t)
                .ok_or_else(|| ctx.syntax(format!("Invalid argument to '{}': {s}", o.def.long)))?;
            Op::UartType { port: idx, uart_type }
        }
        UART => {
            check_serial(idx, 2670)?;
            let config = port_config(g, &s).ok_or_else(|| argument(format!("Error parsing UART I/O base '{s}'")))?;
            Op::Uart { port: idx, config }
        }
        LPTMODE => {
            check_parallel(idx, 2702)?;
            Op::LptMode { port: idx, path: s }
        }
        LPT => {
            check_parallel(idx, 2713)?;
            let config = port_config(g, &s).ok_or_else(|| argument(format!("Error parsing LPT I/O base '{s}'")))?;
            Op::Lpt { port: idx, config }
        }
        GUESTMEMORYBALLOON => Op::GuestMemoryBalloon(u),
        AUDIOCONTROLLER => {
            use AudioController::*;
            let t = [("sb16", Sb16), ("ac97", Ac97), ("hda", Hda)];
            Op::AudioController(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --audiocontroller argument '{s}'")))?)
        }
        AUDIOCODEC => {
            use AudioCodec::*;
            let t = [("sb16", Sb16), ("stac9700", Stac9700), ("ad1980", Ad1980), ("stac9221", Stac9221)];
            Op::AudioCodec(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --audiocodec argument '{s}'")))?)
        }
        AUDIODRIVER | AUDIO => {
            let legacy = o.id == AUDIO;
            if legacy {
                ops.push(Op::Warning(
                    "Warning: --audio is deprecated and will be removed soon. Use --audio-driver instead!\n".into(),
                ));
            }
            use AudioDriver::*;
            let t = [("none", Null), ("null", Null), ("default", Default), ("oss", Oss), ("alsa", Alsa), ("pulse", Pulse)];
            let name = if legacy { "--audio" } else { "--audio-driver" };
            let driver = lookup(&s, &t).ok_or_else(|| failure(format!("Invalid {name} argument '{s}'")))?;
            ops.push(Op::AudioDriver(driver));
            if !legacy {
                return Ok(());
            }
            Op::AudioEnabled(!ieq(&s, "none"))
        }
        AUDIOENABLED => Op::AudioEnabled(f),
        AUDIOIN => Op::AudioIn(f),
        AUDIOOUT => Op::AudioOut(f),
        CLIPBOARD_MODE => {
            ops.push(Op::Warning(format!(
                "Warning: '{}' is deprecated and will be removed in a future version. Use 'clipboard <vm> set-mode' instead.\n",
                o.def.long
            )));
            use ClipboardMode::*;
            let t = [("disabled", Disabled), ("hosttoguest", HostToGuest), ("guesttohost", GuestToHost), ("bidirectional", Bidirectional)];
            Op::ClipboardMode(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --clipboard-mode argument '{s}'")))?)
        }
        CLIPBOARD_FILE_TRANSFERS => {
            ops.push(Op::Warning(format!(
                "Warning: '{}' is deprecated and will be removed in a future version. Use 'clipboard <vm> set-filetransfers' instead.\n",
                o.def.long
            )));
            let t = [("enabled", true), ("disabled", false)];
            Op::ClipboardFileTransfers(
                lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --clipboard-file-transfers argument '{s}'")))?,
            )
        }
        DRAGANDDROP => {
            use DndMode::*;
            let t = [("disabled", Disabled), ("hosttoguest", HostToGuest), ("guesttohost", GuestToHost), ("bidirectional", Bidirectional)];
            Op::DragAndDrop(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --draganddrop argument '{s}'")))?)
        }
        VRDE_EXTPACK => Op::VrdeExtPack(if ieq(&s, "default") { None } else { Some(s) }),
        VRDEPROPERTY => match s.split_once('=') {
            Some((name, value)) => Op::VrdeProperty { name: name.into(), value: value.into() },
            None => return Err(failure(format!("Invalid --vrdeproperty argument '{s}'"))),
        },
        VRDPPORT | VRDEPORT => {
            if o.id == VRDPPORT {
                vrdp_warning(ops, "port");
            }
            Op::VrdePort(if ieq(&s, "default") { "0".into() } else { s })
        }
        VRDPADDRESS | VRDEADDRESS => {
            if o.id == VRDPADDRESS {
                vrdp_warning(ops, "address");
            }
            Op::VrdeAddress(s)
        }
        VRDPAUTHTYPE | VRDEAUTHTYPE => {
            if o.id == VRDPAUTHTYPE {
                vrdp_warning(ops, "authtype");
            }
            use VrdeAuthType::*;
            let t = [("null", Null), ("external", External), ("guest", Guest)];
            Op::VrdeAuthType(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --vrdeauthtype argument '{s}'")))?)
        }
        VRDEAUTHLIBRARY => Op::VrdeAuthLibrary(if ieq(&s, "default") { None } else { Some(s) }),
        VRDPMULTICON | VRDEMULTICON => {
            if o.id == VRDPMULTICON {
                vrdp_warning(ops, "multicon");
            }
            Op::VrdeMultiCon(f)
        }
        VRDPREUSECON | VRDEREUSECON => {
            if o.id == VRDPREUSECON {
                vrdp_warning(ops, "reusecon");
            }
            Op::VrdeReuseCon(f)
        }
        VRDPVIDEOCHANNEL | VRDEVIDEOCHANNEL => {
            if o.id == VRDPVIDEOCHANNEL {
                vrdp_warning(ops, "videochannel");
            }
            Op::VrdeVideoChannel(f)
        }
        VRDPVIDEOCHANNELQUALITY | VRDEVIDEOCHANNELQUALITY => {
            if o.id == VRDPVIDEOCHANNELQUALITY {
                vrdp_warning(ops, "videochannelquality");
            }
            Op::VrdeVideoChannelQuality(s)
        }
        VRDP | VRDE => {
            if o.id == VRDP {
                vrdp_warning(ops, "");
            }
            Op::Vrde(f)
        }
        USBRENAME => {
            let (_, to) = g.fetch_value(Req::String, 0).map_err(|_| missing_or_invalid(ctx, &o))?;
            Op::UsbRename { from: s, to }
        }
        USBXHCI => Op::UsbXhci(f),
        USBEHCI => Op::UsbEhci(f),
        USBOHCI => Op::UsbOhci(f),
        SNAPSHOTFOLDER => Op::SnapshotFolder(if ieq(&s, "default") { None } else { Some(s) }),
        TELEPORTER_ENABLED => Op::TeleporterEnabled(f),
        TELEPORTER_PORT => Op::TeleporterPort(u),
        TELEPORTER_ADDRESS => Op::TeleporterAddress(s),
        TELEPORTER_PASSWORD => Op::TeleporterPassword(s),
        TELEPORTER_PASSWORD_FILE => Op::TeleporterPasswordFile(s),
        TRACING_ENABLED => Op::TracingEnabled(f),
        TRACING_CONFIG => Op::TracingConfig(s),
        TRACING_ALLOW_VM_ACCESS => Op::TracingAllowVmAccess(f),
        HARDWARE_UUID => Op::HardwareUuid(s),
        IOCACHE => Op::IoCache(f),
        IOCACHESIZE => Op::IoCacheSize(u),
        CHIPSET => {
            use Chipset::*;
            let t = [("piix3", Piix3), ("ich9", Ich9), ("armv8", ArmV8Virtual), ("armv8virtual", ArmV8Virtual)];
            Op::Chipset(lookup(&s, &t).ok_or_else(|| {
                failure(format!("Invalid --chipset argument '{s}' (valid: piix3,ich9,armv8virtual)"))
            })?)
        }
        IOMMU => {
            use IommuType::*;
            let t = [("none", None), ("disabled", None), ("amd", Amd), ("intel", Intel), ("automatic", Automatic)];
            Op::Iommu(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --iommu argument '{s}'")))?)
        }
        TPM_TYPE => {
            use TpmType::*;
            let t = [("none", None), ("disabled", None), ("1.2", V1_2), ("2.0", V2_0), ("host", Host), ("swtpm", Swtpm)];
            Op::TpmType(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --tpm-type argument '{s}'")))?)
        }
        TPM_LOCATION => Op::TpmLocation(s),
        RECORDING => Op::Recording(f),
        RECORDING_SCREENS => {
            Op::RecordingScreens(parse_screens(&s).ok_or_else(|| failure("Invalid list of screens specified\n"))?)
        }
        RECORDING_FILENAME => {
            if s.is_empty() {
                Op::RecordingFile(s)
            } else {
                let abs = path_abs(&s)
                    .ok_or_else(|| failure(format!("Cannot convert filename \"{s}\" to absolute path\n")))?;
                Op::RecordingFile(abs)
            }
        }
        RECORDING_VIDEO_RES => {
            let bad = || failure(format!("Error parsing video resolution '{s}' (expected <width>x<height>)"));
            let w = values::str_to_u32_ex(&s, 0);
            if w.status != NumStatus::TrailingChars || !s[w.consumed..].starts_with('x') {
                return Err(bad());
            }
            let h = values::str_to_u32_ex(&s[w.consumed + 1..], 0);
            if h.status != NumStatus::Ok {
                return Err(bad());
            }
            Op::RecordingVideoResolution { width: w.value, height: h.value }
        }
        RECORDING_VIDEO_RATE => Op::RecordingVideoRate(u),
        RECORDING_VIDEO_FPS => Op::RecordingVideoFps(u),
        RECORDING_VIDEO_SCALING_MODE => {
            use RecordingScalingMode::*;
            let t = [("none", None), ("nearestneighbor", NearestNeighbor), ("bilinear", Bilinear), ("bicubic", Bicubic)];
            Op::RecordingVideoScalingMode(lookup(&s, &t).ok_or_else(|| {
                failure(format!("Invalid argument '{s}' (valid: none, nearestneighbor, bilinear, bicubic)"))
            })?)
        }
        RECORDING_MAXTIME => Op::RecordingMaxTime(o.value.i32() as u32),
        RECORDING_MAXSIZE => Op::RecordingMaxSize(o.value.i32() as u32),
        RECORDING_OPTIONS => Op::RecordingOptions(s),
        AUTOSTART_ENABLED => Op::AutostartEnabled(f),
        AUTOSTART_DELAY => Op::AutostartDelay(u),
        AUTOSTOP_TYPE => {
            use AutostopType::*;
            let t = [("disabled", Disabled), ("savestate", SaveState), ("poweroff", PowerOff), ("acpishutdown", AcpiShutdown)];
            Op::AutostopType(lookup(&s, &t).ok_or_else(|| {
                failure(format!(
                    "Invalid --autostop-type argument '{s}' (valid: disabled, savestate, poweroff, acpishutdown)"
                ))
            })?)
        }
        ATTACH_PCI => {
            let host = parse_pci(&s);
            let guest = match s.find('@') {
                Some(at) => parse_pci(&s[at + 1..]),
                None => host,
            };
            if host == u32::MAX || guest == u32::MAX {
                return Err(failure(format!(
                    "Invalid --pciattach argument '{s}' (valid: 'HDom:HB:HD.HF@GDom:GB:GD.GF' or just 'HDom:HB:HD.HF')"
                )));
            }
            Op::PciAttach { host, guest }
        }
        DETACH_PCI => {
            let host = parse_pci(&s);
            if host == u32::MAX {
                return Err(failure(format!("Invalid --pcidetach argument '{s}' (valid: 'HDom:HB:HD.HF')")));
            }
            Op::PciDetach { host }
        }
        USBCARDREADER => Op::UsbCardReader(f),
        DEFAULTFRONTEND => Op::DefaultFrontend(if s == "default" { String::new() } else { s }),
        VMPROC_PRIORITY => {
            use VmProcPriority::*;
            let t = [("default", Default), ("flat", Flat), ("low", Low), ("normal", Normal), ("high", High)];
            Op::VmProcessPriority(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --vm-process-priority '{s}'")))?)
        }
        VMEXEC_ENGINE => {
            use VmExecEngine::*;
            let t = [
                ("default", Default),
                ("hwvirt", HwVirt),
                ("hm", HwVirt),
                ("nem", NativeApi),
                ("native-api", NativeApi),
                ("interpreter", Interpreter),
                ("recompiler", Recompiler),
            ];
            Op::VmExecutionEngine(lookup(&s, &t).ok_or_else(|| failure(format!("Invalid --vm-execution-engine '{s}'")))?)
        }
        TESTING_ENABLED => Op::TestingEnabled(f),
        TESTING_MMIO => Op::TestingMmio(f),
        TESTING_CFG_DWORD => {
            if idx > 9 {
                return Err(failure(format!("--testing-cfg-dword index {idx} is out of range: 0 thru 9")));
            }
            Op::TestingCfgDword { index: idx, value: u }
        }
        GUEST_DEBUG_PROVIDER => {
            use GuestDebugProvider::*;
            let t = [("none", None), ("native", Native), ("gdb", Gdb), ("kd", Kd)];
            Op::GuestDebugProvider(lookup(&s, &t).ok_or_else(|| {
                failure(format!("Invalid --guest-debug-provider '{s}' (valid: none, native, gdb, kd)"))
            })?)
        }
        GUEST_DEBUG_IO_PROVIDER => {
            use GuestDebugIoProvider::*;
            let t = [("none", None), ("tcp", Tcp), ("udp", Udp), ("ipc", Ipc)];
            Op::GuestDebugIoProvider(lookup(&s, &t).ok_or_else(|| {
                failure(format!("Invalid --guest-debug-io-provider '{s}' (valid: none, tcp, udp, ipc)"))
            })?)
        }
        GUEST_DEBUG_ADDRESS => Op::GuestDebugAddress(s),
        GUEST_DEBUG_PORT => Op::GuestDebugPort(u),
        NESTED_HW_VIRT => Op::NestedHwVirt(f),
        X86_APIC => Op::X86Apic(f),
        X86_DELCPUID => {
            let (leaf, subleaf) = o.value.pair();
            Op::X86CpuIdRemove { leaf: leaf as u32, subleaf: subleaf as u32, legacy: false }
        }
        X86_DELCPUID_OLD => Op::X86CpuIdRemove { leaf: u, subleaf: u32::MAX, legacy: true },
        X86_DELALLCPUID => Op::X86CpuIdRemoveAll,
        X86_HPET => Op::X86Hpet(f),
        X86_HWVIRTEX => Op::X86HwVirtEx(f),
        X86_IBPB_ON_VM_ENTRY => Op::X86IbpbOnVmEntry(f),
        X86_IBPB_ON_VM_EXIT => Op::X86IbpbOnVmExit(f),
        X86_L1D_FLUSH_ON_SCHED => Op::X86L1dFlushOnSched(f),
        X86_L1D_FLUSH_ON_VM_ENTRY => Op::X86L1dFlushOnVmEntry(f),
        X86_LARGEPAGES => Op::X86LargePages(f),
        X86_LONGMODE => Op::X86LongMode(f),
        X86_MDS_CLEAR_ON_SCHED => Op::X86MdsClearOnSched(f),
        X86_MDS_CLEAR_ON_VM_ENTRY => Op::X86MdsClearOnVmEntry(f),
        X86_NESTEDPAGING => Op::X86NestedPaging(f),
        X86_PAE => Op::X86Pae(f),
        X86_SETCPUID => {
            let (leaf, subleaf) = o.value.pair();
            let mut regs = [0u32; 4];
            for r in &mut regs {
                let (v, _) = g.fetch_value(Req::U32, F_HEX).map_err(|_| missing_or_invalid(ctx, &o))?;
                *r = v.u32();
            }
            Op::X86CpuIdSet { leaf: leaf as u32, subleaf: subleaf as u32, regs }
        }
        X86_SPEC_CTRL => Op::X86SpecCtrl(f),
        X86_TFRESET => Op::X86TripleFaultReset(f),
        X86_VIRT_VMSAVE_VMLOAD => Op::X86VirtVmsaveVmload(f),
        X86_VTXUX => Op::X86VtxUx(f),
        X86_VTXVPID => Op::X86VtxVpid(f),
        X86_X2APIC => Op::X86X2Apic(f),
        ARM_GIC_ITS => Op::ArmGicIts(f),
        _ => return Err(getopt_failure(ctx, Unhandled::Opt(o))),
    };
    ops.push(op);
    Ok(())
}

/// `--uart<N>`/`--lpt<N>`: `off`/`disable`, or `<iobase> <irq>`. The C code
/// ignores a failed IRQ fetch (the value stays 0); `None` is a bad I/O base.
fn port_config(g: &mut GetOpt, s: &str) -> Option<PortConfig> {
    if ieq(s, "off") || ieq(s, "disable") {
        return Some(PortConfig::Off);
    }
    let irq = g.fetch_value(Req::U32, 0).map(|(v, _)| v.u32()).unwrap_or(0);
    Some(PortConfig::On { io_base: io_base(s)?, irq })
}
