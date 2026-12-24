# SPDX-License-Identifier: GPL-3.0-only
# SPDX-FileCopyrightText: 2026 Alexis Paques
# SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates
"""Drive vboxwebsrv with zeep from its own WSDL, as a SOAP SDK user would."""

import sys

import zeep
import zeep.exceptions

base = sys.argv[1]
client = zeep.Client(base + "vboxwebService.wsdl")
svc = client.service

vbox = svc.IWebsessionManager_logon("user", "secret")
assert len(vbox) == 33 and vbox[16] == "-", vbox
version = svc.IVirtualBox_getVersion(vbox)
api = svc.IVirtualBox_getAPIVersion(vbox)

ostype = svc.IVirtualBox_getGuestOSType(vbox, "Ubuntu_64")
assert ostype.is64Bit is True and ostype.familyId == "Linux", ostype

m = svc.IVirtualBox_createMachine(vbox, "", "zeepvm", "x86", ["/zeep"], "Ubuntu_64", "", "", "", "")
svc.IVirtualBox_registerMachine(vbox, m)
assert svc.IVirtualBox_getMachineGroups(vbox) == ["/zeep"]
session = svc.IWebsessionManager_getSessionObject(vbox)
svc.IMachine_lockMachine(m, session, "Write")
sm = svc.ISession_getMachine(session)
svc.IMachine_setMemorySize(sm, 2048)
nic = svc.IMachine_getNetworkAdapter(sm, 0)
svc.INetworkAdapter_setAttachmentType(nic, "NAT")
svc.IMachine_addStorageController(sm, "IDE", "IDE")
svc.IMachine_saveSettings(sm)
svc.ISession_unlockMachine(session)
assert svc.IMachine_getMemorySize(m) == 2048
assert svc.IMachine_getStorageControllers(m), "controller saved"

progress = svc.IMachine_launchVMProcess(m, session, "headless", [])
svc.IProgress_waitForCompletion(progress, -1)
assert svc.IProgress_getResultCode(progress) == 0
assert svc.IMachine_getState(m) == "Running"
console = svc.ISession_getConsole(session)
svc.IConsole_pause(console)
assert svc.IMachine_getState(m) == "Paused"
svc.IConsole_resume(console)
snap = svc.IMachine_takeSnapshot(svc.ISession_getMachine(session), "z1", "from zeep", False)
assert len(snap.id) == 36 and snap.returnval, snap
svc.IProgress_waitForCompletion(snap.returnval, -1)
progress = svc.IConsole_powerDown(console)
svc.IProgress_waitForCompletion(progress, -1)
assert svc.IMachine_getState(m) == "PoweredOff"

try:
    svc.IVirtualBox_findMachine(vbox, "does-not-exist")
    raise AssertionError("expected a fault")
except zeep.exceptions.Fault as f:
    detail = f.detail
    rf = detail.find("{http://www.virtualbox.org/}RuntimeFault")
    assert rf is not None, zeep.helpers.serialize_object(detail)
    assert int(rf.find("resultCode").text) == -2135228415
    info = rf.find("returnval").text
    assert svc.IVirtualBoxErrorInfo_getComponent(info) == "VirtualBox"

try:
    svc.IVirtualBox_getVersion("0000000000000000-0000000000000000")
    raise AssertionError("expected a fault")
except zeep.exceptions.Fault as f:
    assert f.detail.find("{http://www.virtualbox.org/}InvalidObjectFault") is not None

svc.IWebsessionManager_logoff(vbox)
print("ZEEP OK", version, api)
