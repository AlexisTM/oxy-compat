// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The showProgress text: `0%...10%...20%...100%` on stderr, plus the
//! detailed and per-operation variants.

/// SHOW_PROGRESS_NONE.
pub const SHOW_NONE: u32 = 0;
/// SHOW_PROGRESS_DESC: print the progress description first.
pub const SHOW_DESC: u32 = 1;
/// SHOW_PROGRESS: the percentage ticker.
pub const SHOW: u32 = 2;
/// SHOW_PROGRESS_DETAILS: one line per change with operation details.
pub const SHOW_DETAILS: u32 = 4;
/// SHOW_PROGRESS_OPS: one line per change with the operation description.
pub const SHOW_OPS: u32 = 8;

/// The state of one operation as reported by the progress object.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Operation {
    /// Zero based operation number.
    pub index: u32,
    pub description: String,
    pub percent: u32,
    pub seconds_remaining: i32,
}

/// How the progress ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Canceled,
    /// Failed with the given `%Rhrc` text (for example `VBOX_E_IPRT_ERROR`).
    Failed(String),
    /// Querying the progress object failed (`%Rhrc` text).
    ObjectFailure(String),
}

/// Incremental renderer for one progress object. Every method returns the
/// stderr text to write at that point.
#[derive(Clone, Debug)]
pub struct Progress {
    flags: u32,
    operations: u32,
    last_percent: u32,
    last_op: Option<u32>,
    last_op_percent: Option<u32>,
    op_description: String,
}

impl Progress {
    /// `detailed_global` is the `--detailed-progress` global option, which
    /// overrides `flags` like VBoxManage's g_fDetailedProgress does.
    pub fn new(flags: u32, detailed_global: bool, operation_count: u32) -> Progress {
        let flags = if detailed_global { SHOW_DETAILS } else { flags };
        Progress {
            flags,
            operations: operation_count,
            last_percent: 0,
            last_op: None,
            last_op_percent: None,
            op_description: String::new(),
        }
    }

    fn detailed(&self) -> bool {
        self.flags & SHOW_DETAILS != 0
    }

    fn ops(&self) -> bool {
        self.flags & SHOW_OPS != 0
    }

    fn quiet(&self) -> bool {
        self.flags & (SHOW | SHOW_DETAILS | SHOW_OPS) == 0
    }

    /// Text printed before polling starts.
    pub fn begin(&mut self, description: &str) -> String {
        let mut s = String::new();
        if self.flags & SHOW_DESC != 0 {
            s.push_str(description);
            s.push_str(if self.detailed() { "\n" } else { ": " });
        }
        if !self.quiet() && !self.detailed() && !self.ops() {
            s.push_str("0%...");
        }
        s
    }

    /// Text for one poll with the overall percentage and current operation.
    pub fn update(&mut self, percent: u32, op: &Operation) -> String {
        let mut s = String::new();
        if self.detailed() || self.ops() {
            let mut forced = false;
            if self.last_op != Some(op.index) {
                self.op_description = op.description.clone();
                forced = true;
                self.last_op = Some(op.index);
            }
            if forced || self.last_percent != percent || self.last_op_percent != Some(op.percent) {
                if self.detailed() {
                    s.push_str(&format!(
                        "({}/{}) {} {:02}% => {:02}% ({} s remaining)\n",
                        op.index + 1,
                        self.operations,
                        self.op_description,
                        op.percent,
                        percent,
                        op.seconds_remaining
                    ));
                } else {
                    s.push_str(&format!("{:02}%: {}\n", percent, self.op_description));
                }
                self.last_percent = percent;
                self.last_op_percent = Some(op.percent);
            }
        } else if !self.quiet() && percent / 10 > self.last_percent / 10 {
            let mut v = (self.last_percent / 10) * 10 + 10;
            while v <= (percent / 10) * 10 {
                if v < 100 {
                    s.push_str(&format!("{v}%..."));
                }
                v += 10;
            }
            self.last_percent = (percent / 10) * 10;
        }
        s
    }

    /// Text that completes the output.
    pub fn finish(&mut self, outcome: &Outcome) -> String {
        match outcome {
            Outcome::Success => {
                if self.detailed() {
                    String::new()
                } else if self.flags == SHOW_DESC {
                    "ok\n".to_string()
                } else if !self.quiet() {
                    "100%\n".to_string()
                } else {
                    String::new()
                }
            }
            Outcome::Canceled => "CANCELED\n".to_string(),
            Outcome::Failed(hrc) => {
                if self.detailed() {
                    format!("Progress state: {hrc}\n")
                } else if self.flags != SHOW_NONE {
                    format!("{hrc}\n")
                } else {
                    String::new()
                }
            }
            Outcome::ObjectFailure(hrc) => {
                let mut s = String::new();
                if !self.detailed() {
                    s.push('\n');
                }
                s.push_str(&format!("Progress object failure: {hrc}\n"));
                s
            }
        }
    }
}

/// Renders a whole run from a list of overall percentages, for the plain
/// `SHOW_PROGRESS` mode.
pub fn simple(percents: &[u32], outcome: &Outcome) -> String {
    let mut p = Progress::new(SHOW, false, 1);
    let mut s = p.begin("");
    let op = Operation::default();
    for &pc in percents {
        s.push_str(&p.update(pc, &op));
    }
    s.push_str(&p.finish(outcome));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticker() {
        assert_eq!(
            simple(&[0, 5, 10, 35, 100], &Outcome::Success),
            "0%...10%...20%...30%...40%...50%...60%...70%...80%...90%...100%\n"
        );
        assert_eq!(simple(&[0, 15], &Outcome::Failed("E_FAIL".into())), "0%...10%...E_FAIL\n");
    }

    #[test]
    fn description_and_ok() {
        let mut p = Progress::new(SHOW_DESC, false, 1);
        assert_eq!(p.begin("Powering off"), "Powering off: ");
        assert_eq!(p.finish(&Outcome::Success), "ok\n");
    }

    #[test]
    fn detailed_lines() {
        let mut p = Progress::new(SHOW, true, 2);
        let op = Operation { index: 0, description: "Copying".into(), percent: 50, seconds_remaining: 3 };
        assert_eq!(p.begin("x"), "");
        assert_eq!(p.update(25, &op), "(1/2) Copying 50% => 25% (3 s remaining)\n");
        assert_eq!(p.update(25, &op), "");
    }
}
