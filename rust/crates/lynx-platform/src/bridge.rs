//! Port of the portable helpers of `src/bridge/Bridge32Main.cpp`: the x87 control word of the 32-bit bridge and the
//! `--scan-one` command line. The JUCE application, the plugin formats and the Windows process calls stay OS/JUCE.

/// The bridge window's colour (the default dark theme's `bg1`).
pub const WINDOW_COLOUR: u32 = 0xff1b1d22;

/// FL's bridge runs plugins with x87 control word 0x033F: all exceptions masked, 64-bit precision, round to nearest.
/// `LYNX_BRIDGE32_X87` overrides it (hex); an empty or unreadable value is 0, as JUCE's `getHexValue32` gives.
pub fn x87_control_word(value: Option<&str>) -> u32 {
    let text = value.unwrap_or("033F").trim();
    u32::from_str_radix(text, 16).unwrap_or(0)
}

/// `--scan-one <format> <file> <result.xml>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanOne<'a> {
    pub format: &'a str,
    pub file: &'a str,
    pub result: &'a str,
}

/// The `--scan-one` arguments (the first `--scan-one` wins, as `indexOf` does); None when it is absent or incomplete.
pub fn scan_one_args<'a>(args: &[&'a str]) -> Option<ScanOne<'a>> {
    let at = args.iter().position(|a| *a == "--scan-one")?;
    Some(ScanOne { format: args.get(at + 1)?, file: args.get(at + 2)?, result: args.get(at + 3)? })
}

/// Splits a command line at whitespace outside double quotes (a quoted run is one token, quotes removed; a doubled
/// quote inside it is one quote). This is the token form the C++ gets from `StringArray::fromTokens` + `unquoted()`.
pub fn tokenize_command_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                current.push('"');
                any = true;
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if !quoted && c.is_whitespace() => {
                if any {
                    out.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => {
                current.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(current);
    }
    out
}

/// What the bridge does: run the sandbox worker, scan one plugin, or nothing (a bad command line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeMode {
    PluginHost { command_line: String },
    ScanOne { format: String, file: String, result: String },
    Usage,
}

/// The bridge's state machine (the C++ application's `initialise` / `shutdown`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BridgeState {
    #[default]
    Idle,
    Scanning,
    SandboxRunning,
    Finished(i32),
}

/// What the host glue does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeAction {
    None,
    /// describe the plugin into the result file
    Scan { format: String, file: String, result: String },
    /// run the sandbox worker for the command line
    RunSandbox(String),
    /// end the process with this code (the C++ TerminateProcess)
    Terminate(i32),
}

/// The bridge's command line and state.
#[derive(Clone, Debug)]
pub struct BridgeMachine {
    pub mode: BridgeMode,
    pub state: BridgeState,
}

impl BridgeMachine {
    /// Parses the command line (`juce::StringArray::fromTokens (commandLine, true)`): the first `--scan-one` with its
    /// three arguments wins; anything else is the plugin host's command line.
    pub fn from_command_line(line: &str) -> Self {
        let tokens = tokenize_command_line(line);
        let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
        Self::from_args(&refs, line)
    }

    pub fn from_args(args: &[&str], command_line: &str) -> Self {
        let mode = match args.iter().position(|a| *a == "--scan-one") {
            Some(at) => match (args.get(at + 1), args.get(at + 2), args.get(at + 3)) {
                (Some(format), Some(file), Some(result)) => {
                    BridgeMode::ScanOne { format: (*format).to_owned(), file: (*file).to_owned(), result: (*result).to_owned() }
                }
                _ => BridgeMode::Usage,
            },
            None => BridgeMode::PluginHost { command_line: command_line.to_owned() },
        };
        Self { mode, state: BridgeState::Idle }
    }

    /// Starts the mode's work.
    pub fn start(&mut self) -> BridgeAction {
        if self.state != BridgeState::Idle {
            return BridgeAction::None;
        }
        match &self.mode {
            BridgeMode::ScanOne { format, file, result } => {
                self.state = BridgeState::Scanning;
                BridgeAction::Scan { format: format.clone(), file: file.clone(), result: result.clone() }
            }
            BridgeMode::PluginHost { command_line } => {
                self.state = BridgeState::SandboxRunning;
                BridgeAction::RunSandbox(command_line.clone())
            }
            BridgeMode::Usage => BridgeAction::None,
        }
    }

    /// The scan wrote its file: the C++ ends at once, without unloading the plugin.
    pub fn scan_finished(&mut self) -> BridgeAction {
        if self.state != BridgeState::Scanning {
            return BridgeAction::None;
        }
        self.state = BridgeState::Finished(0);
        BridgeAction::Terminate(0)
    }

    /// The sandbox worker returned: `ok` false is `setApplicationReturnValue (2); quit()`.
    pub fn sandbox_finished(&mut self, ok: bool) -> BridgeAction {
        if self.state != BridgeState::SandboxRunning {
            return BridgeAction::None;
        }
        let code = if ok { 0 } else { 2 };
        self.state = BridgeState::Finished(code);
        BridgeAction::Terminate(code)
    }

    /// The application shuts down: the C++ ends with `TerminateProcess (GetCurrentProcess(), 0)` (plugins stay loaded).
    pub fn shutdown(&mut self) -> BridgeAction {
        if let BridgeState::Finished(_) = self.state {
            BridgeAction::None
        } else {
            self.state = BridgeState::Finished(0);
            BridgeAction::Terminate(0)
        }
    }

    pub fn exit_code(&self) -> Option<i32> {
        match self.state {
            BridgeState::Finished(code) => Some(code),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x87_default_and_override() {
        assert_eq!(x87_control_word(None), 0x033F);
        assert_eq!(x87_control_word(Some("027F")), 0x027F);
        assert_eq!(x87_control_word(Some(" 0x033f ")), 0); // JUCE's hex parser takes digits only
        assert_eq!(x87_control_word(Some("")), 0);
        assert_eq!(x87_control_word(Some("zz")), 0);
    }

    #[test]
    fn scan_one_command_line() {
        let args = ["LYNX-bridge32.exe", "--plugin-host", "--scan-one", "VST3", "C:\\x.dll", "out.xml"];
        assert_eq!(scan_one_args(&args), Some(ScanOne { format: "VST3", file: "C:\\x.dll", result: "out.xml" }));
        assert_eq!(scan_one_args(&["a", "--scan-one", "VST"]), None);
        assert_eq!(scan_one_args(&["a", "b"]), None);
        // the first wins
        let two = ["--scan-one", "VST", "a", "b", "--scan-one", "VST3", "c", "d"];
        assert_eq!(scan_one_args(&two).unwrap().format, "VST");
        assert_eq!(WINDOW_COLOUR, 0xff1b1d22);
    }

    #[test]
    fn command_line_tokenizing() {
        assert_eq!(tokenize_command_line("a  b\tc"), vec!["a", "b", "c"]);
        assert_eq!(
            tokenize_command_line(r#"LYNX-bridge32.exe --plugin-host "C:\Program Files\x.dll" 'y'"#),
            vec!["LYNX-bridge32.exe", "--plugin-host", "C:\\Program Files\\x.dll", "'y'"]
        );
        assert_eq!(tokenize_command_line(r#"a "" b"#), vec!["a", "", "b"]);
        assert_eq!(tokenize_command_line("a \"b c\" d"), vec!["a", "b c", "d"]);
        assert_eq!(tokenize_command_line(r#"say "a""b""#), vec!["say", "a\"b"]);
        assert!(tokenize_command_line("   ").is_empty());
    }

    #[test]
    fn bridge_state_machine() {
        // scan-one
        let mut m = BridgeMachine::from_command_line("LYNX-bridge32.exe --scan-one VST3 \"C:\\x.dll\" out.xml");
        assert_eq!(m.mode, BridgeMode::ScanOne { format: "VST3".into(), file: "C:\\x.dll".into(), result: "out.xml".into() });
        assert_eq!(m.start(), BridgeAction::Scan { format: "VST3".into(), file: "C:\\x.dll".into(), result: "out.xml".into() });
        assert_eq!(m.state, BridgeState::Scanning);
        assert_eq!(m.start(), BridgeAction::None); // only once
        assert_eq!(m.scan_finished(), BridgeAction::Terminate(0));
        assert_eq!(m.exit_code(), Some(0));
        assert_eq!(m.scan_finished(), BridgeAction::None);
        assert_eq!(m.shutdown(), BridgeAction::None); // already finished
        // an incomplete scan-one is usage
        let mut m = BridgeMachine::from_args(&["--scan-one", "VST"], "--scan-one VST");
        assert_eq!(m.mode, BridgeMode::Usage);
        assert_eq!(m.start(), BridgeAction::None);
        assert_eq!(m.exit_code(), None);
        // the plugin host
        let mut m = BridgeMachine::from_command_line("LYNX-bridge32.exe --plugin-host abc");
        assert!(matches!(m.mode, BridgeMode::PluginHost { .. }));
        assert_eq!(m.start(), BridgeAction::RunSandbox("LYNX-bridge32.exe --plugin-host abc".into()));
        assert_eq!(m.sandbox_finished(false), BridgeAction::Terminate(2));
        assert_eq!(m.exit_code(), Some(2));
        assert_eq!(m.sandbox_finished(true), BridgeAction::None);
        // shutdown ends a running bridge quietly
        let mut m = BridgeMachine::from_command_line("LYNX-bridge32.exe --plugin-host");
        m.start();
        assert_eq!(m.shutdown(), BridgeAction::Terminate(0));
        assert_eq!(m.exit_code(), Some(0));
    }
}
