# oxy-compat

GPL-3.0-only compatibility tools for the program `oxy`: `VBoxManage`, `vboxwebsrv`, `vmrun`, `ovftool`, `vmware-vdiskmanager`, `oxyc`. Read `README.md` and the documents in `docs/` before touching code.

## Boundaries

- This repository is public and stands alone: it builds and passes `make test` with nothing beside it and no `oxy` installed. Never add a path outside it, code or text of the engine, or a dependency on it. The tools reach the engine only by running `oxy`, with JSON asked for by `OXY_OUTPUT` (`crates/oxy-client`).
- Words a user gives go to `oxy` after `--` (`Oxy::run_text`): they may begin with a dash.
- A setting the engine cannot follow is said, by a warning, a note or an error. Never accept one in silence.
- VirtualBox's GPL sources may be read and followed; files that do keep the Oracle copyright line. VMware behaviour comes from public documentation and observed files.

## Rules

- Tests run against `crates/fake-oxy`. A test the fake cannot serve calls `fake_oxy::engine()` and is `#[ignore]`d with a reason that begins with `NOT RUN`. No test touches the real home directory or names a path of one computer.
- Tests: run-to-fail once, run-to-pass once.
- Every source file starts with its SPDX lines.
- Comments: default to none, one short line for a non-obvious why. No em-dashes.
- Docs: no implementation code, and no claim of a run that did not happen.
- Errors: `thiserror` in libraries, `anyhow` only in binaries.
- Finish the whole task; no `todo!()`, no stubs. No `git commit` unless asked.
