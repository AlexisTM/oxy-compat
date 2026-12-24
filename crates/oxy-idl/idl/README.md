# VirtualBox.xidl

VirtualBox's interface description, copied unchanged from the VirtualBox source repository. `oxy-idl` reads it and `oxy-svc` generates the web service from it at build time.

- Copyright (C) 2006-2026 Oracle and/or its affiliates. GPL-3.0-only, as the notice at the top of the file says.
- Origin: `src/VBox/Main/idl/VirtualBox.xidl` of <https://github.com/VirtualBox/virtualbox>, commit `1d4010fd02231a3212d69881b82d759ccb0dd5ea` (2026-09-11), git blob `67ca2d9c64ccee2a6c1bfba8eb9beee514505e6e`.
- Version: development tree of VirtualBox 7.2.97.

To build from another version, set `VBOX_XIDL` to the file inside its source tree. To update this copy, replace the file and the lines above, and the version in `crates/oxy-svc/build.rs`.
