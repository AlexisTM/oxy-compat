// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match vbox_manage::parse(&args) {
        Ok(inv) => vbox_cli::execute(&inv),
        Err(e) => {
            let mut ctx = vbox_manage::error::RenderCtx {
                stdout_width: vbox_manage::help::DEFAULT_WIDTH,
                stderr_width: vbox_manage::help::DEFAULT_WIDTH,
                logo_shown: false,
            };
            let r = e.render(&mut ctx);
            print!("{}", r.stdout);
            eprint!("{}", r.stderr);
            e.code.code()
        }
    };
    std::process::exit(code);
}
