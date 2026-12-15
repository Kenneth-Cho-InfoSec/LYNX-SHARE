//! Port of the LYNX application entry point (`src/Main.cpp`) without the GUI.
//!
//! The command line, its mode dispatch and the headless project import live here; `main.rs` is the
//! thin binary. The GUI is not ported, so anything that would open a window ends with an explicit
//! unsupported-mode message instead.
//!
//! Ported from:
//! - `src/Main.cpp`: command-line flags, startup file argument, `--open-event-test`, offline/demo,
//!   `--paths`, `--packageinfo`, the hidden test/shot flag table, updater and live-session flags.
//! - `src/engine/ProjectFile.cpp`: the native `.lynx` project (core subset; see `project_file`).
//! - `src/core/ProjectSafety.cpp`: file arguments and desktop-entry field codes.
//! - `src/core/TestProfile.h`: `LYNX_PROFILE_DIR` / `LYNX_TEST_MODE` (parsing in `lynx-platform`).
//! - `src/engine/RemoteControl.cpp` / `src/ui/RemoteControlSettings.cpp`: remote-control switch
//!   and discovery path (`remote_control`, listener not ported).

use std::io::Write;
use std::path::{Path, PathBuf};

use lynx_formats::blx_import::{import_blx, BlxImportOptions};
use lynx_formats::flm_format;
use lynx_formats::flm_import::import_flm;
use lynx_formats::flp;
use lynx_formats::flp_import::{import_flp, FlpImportOptions};
use lynx_formats::lmms_import::{import_lmms, LmmsImportOptions};
use lynx_formats::model::MemoryProject;
use lynx_formats::{als_import, dawproject, module_import};
use lynx_platform::paths::{profile_dir_from, test_mode_from};

pub mod clip_grid_component;
pub mod colour_picker;
pub mod diagnostics;
pub mod effect_kinds;
pub mod project_file;
pub mod project_safety;
pub mod rack;
pub mod remote_control;
pub mod runtime;
pub mod test_flags;

pub const NAME: &str = "lynx";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What this run does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `--help`: the usage text.
    Help,
    /// `--version`: the version line.
    Version,
    /// The normal GUI start (no `--headless` / `--no-window`). Not ported: reported as unsupported.
    Gui,
    /// `--headless <project>`: import a project and print its summary.
    Import { path: PathBuf },
    /// `--paths <file>`: write the folders LYNX reads and writes.
    Paths { file: PathBuf },
    /// `--packageinfo <file>`: write the package identity and folder report.
    PackageInfo { file: PathBuf },
    /// `--devices <file>` (or the legacy `--dispositivos`): write the audio/MIDI device report.
    Devices { file: PathBuf },
    /// `--apply-update <setup> <folder> <pid> [project]`: not ported.
    ApplyUpdate { args: Vec<String> },
    /// `--live-*`: not ported.
    LiveSession { options: LiveOptions },
    /// A hidden `--...test` / `--...shot` mode: parsed, but its action is not ported.
    TestFlag { flag: String },
}

/// The Live-session flags `MainComponent::startLiveFromCommandLine` reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveOptions {
    pub name: Option<String>,
    pub relay: Option<String>,
    pub chat: Option<String>,
    pub follow: bool,
    pub resume: bool,
}

impl LiveOptions {
    pub fn is_set(&self) -> bool {
        self.name.is_some() || self.relay.is_some() || self.chat.is_some() || self.follow || self.resume
    }

    /// The state `MainComponent::startLiveFromCommandLine` builds from the flags.
    pub fn resolve(&self, project: Option<&Path>, default_name: &str) -> LiveSessionState {
        let mut state = LiveSessionState {
            name: self.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| default_name.to_owned()),
            relay: self.relay.clone().filter(|r| !r.is_empty()),
            chat: self.chat.clone().filter(|c| !c.is_empty()),
            follow: self.follow,
            resume: self.resume,
            project_file: project.map(Path::to_path_buf),
            auto_accept: false,
        };
        if state.resume {
            // "Resume": the host resumes its interrupted session without asking and takes the journal's project.
            state.project_file = None;
            state.auto_accept = true;
        }
        state
    }
}

/// The live-session state the flags describe (no GUI or network yet).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveSessionState {
    pub name: String,
    pub relay: Option<String>,
    pub chat: Option<String>,
    pub follow: bool,
    pub resume: bool,
    pub project_file: Option<PathBuf>,
    pub auto_accept: bool,
}

/// The parsed command line plus the switches the C++ entry point keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub command: Command,
    /// `--offline` (or `LYNX_OFFLINE=1`): no network of LYNX's own.
    pub offline: bool,
    /// `--demo`: the tutorial-video automation mode (also enables remote control in C++).
    pub demo: bool,
    /// `LYNX_TEST_MODE` / `--test-mode`: no prompts.
    pub test_mode: bool,
    /// `LYNX_PROFILE_DIR` or `--profile`: the folder that replaces every user-data location.
    pub profile: Option<PathBuf>,
    /// `--lang`: the interface language for this run.
    pub lang: Option<String>,
    /// `--no-plugins`: open without third-party plugins.
    pub no_plugins: bool,
    /// `LYNX_CONTROL_ENABLED=1` or `--demo`: the remote-control API was requested.
    pub remote_control: bool,
    /// `LYNX_CONTROL_DISCOVERY`: an absolute discovery-record path.
    pub remote_discovery: Option<PathBuf>,
    /// `--live-*`: a live session was requested.
    pub live: LiveOptions,
    /// The first hidden `--...test` / `--...shot` flag seen.
    pub test_flag: Option<String>,
    /// Flags this port does not know. The C++ entry ignores unknown flags too.
    pub ignored: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            command: Command::Gui,
            offline: false,
            demo: false,
            test_mode: false,
            profile: None,
            lang: None,
            no_plugins: false,
            remote_control: false,
            remote_discovery: None,
            live: LiveOptions::default(),
            test_flag: None,
            ignored: Vec::new(),
        }
    }
}

/// The usage text (`--help`).
pub fn help_text() -> String {
    format!(
        "\
{NAME} {VERSION} - LYNX SHARE project importer (headless port)

Usage:
  {NAME} [options] [project]

Modes:
  --headless, --no-window   import [project] and print its summary, then exit
  --paths <file>            write the folders LYNX reads and writes, then exit
  --packageinfo <file>      write the package identity report, then exit
  --devices <file>          write the audio/MIDI device report, then exit
  (no flag)                 start the GUI - not ported in this build

Options:
  --help, -h                show this help and exit
  --version, -V             show the version and exit
  --offline                 no network of LYNX's own (also LYNX_OFFLINE=1)
  --demo                    tutorial-video automation mode
  --test-mode               no prompts (also LYNX_TEST_MODE=1)
  --profile <folder>        replace every user-data location (absolute path)
  --lang <code>             interface language for this run
  --no-plugins              open without third-party plugins
  --open-event-test <ms> <file>  (test mode) the file a second instance delivers

Environment:
  LYNX_PROFILE_DIR          test profile folder (absolute path)
  LYNX_TEST_MODE            no prompts when not 0/false/no/off
  LYNX_CONTROL_ENABLED=1    request the remote-control API
  LYNX_CONTROL_DISCOVERY    absolute remote-control discovery record

Project formats: lynx, flm, flp, als, dawproject, blx, lmms/mmp/mmpz, mod/xm/s3m/it
"
    )
}

/// Parse the command line, reading the switches the C++ entry takes from the environment.
pub fn parse(args: &[String]) -> Result<Options, String> {
    parse_with(args, |name| std::env::var(name).ok())
}

/// `parse` with the environment supplied by the caller (tests).
pub fn parse_with(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Options, String> {
    let mut o = Options {
        offline: env("LYNX_OFFLINE").as_deref() == Some("1"),
        test_mode: test_mode_from(env("LYNX_TEST_MODE").as_deref()),
        profile: profile_dir_from(env("LYNX_PROFILE_DIR").as_deref()).map(PathBuf::from),
        remote_discovery: env("LYNX_CONTROL_DISCOVERY")
            .filter(|p| Path::new(p).is_absolute())
            .map(PathBuf::from),
        ..Options::default()
    };

    let mut headless = false;
    let mut project: Option<PathBuf> = None;
    let mut diagnostic: Option<Command> = None;
    let mut apply_update: Option<Vec<String>> = None;
    let mut test_flag: Option<String> = None;
    let mut live = LiveOptions::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--help" | "-h" => {
                o.command = Command::Help;
                return Ok(o);
            }
            "--version" | "-V" => {
                o.command = Command::Version;
                return Ok(o);
            }
            "--headless" | "--no-window" => headless = true,
            "--offline" => o.offline = true,
            "--demo" => o.demo = true,
            "--test-mode" => o.test_mode = true,
            "--no-plugins" => o.no_plugins = true,
            "--profile" => {
                let value = value_of(args, &mut i, arg)?;
                let dir = profile_dir_from(Some(&value))
                    .ok_or_else(|| format!("--profile needs an absolute folder, got '{value}'"))?;
                o.profile = Some(PathBuf::from(dir));
            }
            "--lang" => o.lang = Some(value_of(args, &mut i, arg)?),
            "--paths" => {
                let file = value_of(args, &mut i, arg)?;
                diagnostic = Some(Command::Paths { file: PathBuf::from(file) });
            }
            "--packageinfo" => {
                let file = value_of(args, &mut i, arg)?;
                diagnostic = Some(Command::PackageInfo { file: PathBuf::from(file) });
            }
            "--devices" | "--dispositivos" => {
                let file = value_of(args, &mut i, arg)?;
                diagnostic = Some(Command::Devices { file: PathBuf::from(file) });
            }
            // The updater helper takes its remaining arguments; installing an update is not ported.
            "--apply-update" => {
                apply_update = Some(args[i + 1..].to_vec());
                break;
            }
            "--live-name" => live.name = Some(value_of(args, &mut i, arg)?),
            "--live-relay" => live.relay = Some(value_of(args, &mut i, arg)?),
            "--live-chat" => live.chat = Some(value_of(args, &mut i, arg)?),
            "--live-follow" => live.follow = true,
            "--live-resume" => live.resume = true,
            // C++: only in test mode, <ms> then <file>, delivering the file to the running instance.
            "--open-event-test" => {
                let _ms = value_of(args, &mut i, arg)?;
                let file = value_of(args, &mut i, arg)?;
                if o.test_mode {
                    project = Some(PathBuf::from(file));
                }
            }
            _ if arg.starts_with('-') => {
                if test_flags::is_test_flag(arg) && test_flag.is_none() {
                    test_flag = Some(arg.to_owned());
                }
                o.ignored.push(args[i].clone());
            }
            _ if is_desktop_field_code(arg) => {}
            _ => {
                if project.is_none() {
                    project = Some(file_argument_path(arg));
                }
            }
        }
        i += 1;
    }

    o.remote_control = o.demo || env("LYNX_CONTROL_ENABLED").map(|v| v.trim() == "1").unwrap_or(false);
    o.live = live;
    o.test_flag = test_flag.clone();

    if let Some(rest) = apply_update {
        o.command = Command::ApplyUpdate { args: rest };
    } else if let Some(command) = diagnostic {
        o.command = command;
    } else if headless {
        match project {
            Some(path) => o.command = Command::Import { path },
            None => return Err("headless mode needs a project file: lynx --headless <project>".into()),
        }
    } else if let Some(flag) = test_flag {
        o.command = Command::TestFlag { flag };
    } else if o.live.is_set() {
        o.command = Command::LiveSession { options: o.live.clone() };
    }
    Ok(o)
}

/// The next token, or an error naming the flag.
fn value_of(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    if *i + 1 >= args.len() {
        return Err(format!("{flag} needs a value"));
    }
    *i += 1;
    Ok(args[*i].clone())
}

/// The desktop-entry field codes a file manager may leave in the command line.
pub fn is_desktop_field_code(arg: &str) -> bool {
    project_safety::is_desktop_field_code(arg)
}

/// A file argument: not empty and not a flag.
pub fn is_file_argument(arg: &str) -> bool {
    project_safety::is_file_argument(arg)
}

/// C++ `fileArgumentPath`: a desktop entry's escaped `%%` is a `%` when only that names a file.
fn file_argument_path(arg: &str) -> PathBuf {
    PathBuf::from(project_safety::file_argument_path(arg, &|p| Path::new(p).exists()))
}

/// Import a project with the ported format importers. Returns the project and its format name.
pub fn import_project(path: &Path) -> Result<(MemoryProject, &'static str), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let folder = path.parent().unwrap_or(Path::new(".")).to_string_lossy().into_owned();
    match ext.as_str() {
        "lynx" => {
            let text = std::str::from_utf8(&bytes)
                .map_err(|e| format!("{} is not UTF-8: {e}", path.display()))?;
            let song = project_file::from_json(text).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((project_file::to_memory_project(&song), "LYNX"))
        }
        "flm" => {
            let project = flm_format::parse(&bytes, false)?;
            Ok((import_flm(&project).0, "FLM"))
        }
        "flp" => {
            let project = flp::parse_project(&bytes, false).map_err(|e| e.to_string())?;
            Ok((import_flp(&project, &FlpImportOptions::default()).0, "FLP"))
        }
        "als" => Ok((als_import::import_als(&bytes)?.0, "ALS")),
        "dawproject" => Ok((dawproject::import_daw_project(&bytes)?.0, "DAWproject")),
        "blx" => {
            let options = BlxImportOptions { folder, ..BlxImportOptions::default() };
            Ok((import_blx(&bytes, &options)?.0, "BLX"))
        }
        "lmms" | "mmp" | "mmpz" => {
            let options = LmmsImportOptions { folder, ..LmmsImportOptions::default() };
            Ok((import_lmms(&bytes, &options)?.0, "LMMS"))
        }
        "mod" | "xm" | "s3m" | "it" => Ok((module_import::import_module(&bytes)?.project, "module")),
        _ => Err(format!(
            "unsupported project format '.{ext}'; supported: lynx, flm, flp, als, dawproject, blx, lmms/mmp/mmpz, mod/xm/s3m/it"
        )),
    }
}

/// The headless summary: the four counts the entry point reports, plus title and format.
pub fn summary_text(path: &Path, format: &str, project: &MemoryProject) -> String {
    format!(
        "project: {}\nformat: {format}\ntitle: {}\ntempo: {} BPM\ntracks: {}\npatterns: {}\nchannels: {}\n",
        path.display(),
        project.info.title,
        project.info.bpm,
        project.tracks.len(),
        project.patterns.len(),
        project.channels.len(),
    )
}

/// Run one parsed command. `Err` is a message for stderr.
pub fn execute(options: &Options, out: &mut impl Write, err: &mut impl Write) -> Result<(), String> {
    match &options.command {
        Command::Help => {
            let _ = out.write_all(help_text().as_bytes());
            Ok(())
        }
        Command::Version => {
            let _ = writeln!(out, "{NAME} {VERSION}");
            Ok(())
        }
        Command::Gui => Err(format!(
            "the graphical interface is not ported in this build; run '{NAME} --headless <project>' to import a project"
        )),
        Command::Paths { file } => diagnostics::write_report(file, &diagnostics::paths_report()),
        Command::PackageInfo { file } => {
            let settings = lynx_platform::paths::settings_folder();
            diagnostics::write_report(file, &diagnostics::package_info(&settings))
        }
        Command::Devices { file } => {
            use runtime::{AudioDevice, HeadlessAudio, HeadlessPlugins, PluginHost};
            let audio = HeadlessAudio::default();
            let mut report = audio.describe();
            match HeadlessPlugins.scan() {
                Ok(list) => report.push_str(&format!("plugins={}\n", list.join(";"))),
                Err(why) => report.push_str(&format!("plugins={why}\n")),
            }
            report.push_str("midi=no MIDI backend in the headless port\n");
            report.push_str("result=unavailable (the GUI and audio engine are not ported)\n");
            diagnostics::write_report(file, &report)
        }
        Command::ApplyUpdate { args } => {
            use runtime::{HeadlessUpdater, UpdateInstaller};
            let updater = HeadlessUpdater;
            let plan = updater.plan(args);
            updater.install(&plan)
        }
        Command::LiveSession { options } => {
            use runtime::{HeadlessLive, LiveSession};
            let live = HeadlessLive;
            let state = live.state(options, None, "LYNX");
            live.start(&state)
        }
        Command::TestFlag { flag } => Err(format!(
            "the hidden test mode '{flag}' is not ported (it drives the GUI or the audio engine)"
        )),
        Command::Import { path } => {
            let settings = lynx_platform::paths::settings_folder();
            let saved = remote_control::config(|name| std::env::var(name).ok(), &settings, options.demo);
            let config = remote_control::Config {
                enabled: saved.enabled || options.remote_control,
                discovery: options.remote_discovery.clone().unwrap_or(saved.discovery),
                error: saved.error,
            };
            if let Some(error) = &config.error {
                let _ = writeln!(err, "{NAME}: {error}");
            }
            let state = remote_control::start(&config);
            if state != remote_control::State::Off {
                let _ = writeln!(err, "{NAME}: {}", remote_control::status_text(&state));
            }
            let (project, format) = import_project(path)?;
            let _ = out.write_all(summary_text(path, format, &project).as_bytes());
            Ok(())
        }
    }
}

/// Run the application, returning its exit code (0 ok, 1 runtime error, 2 bad command line).
pub fn run(args: impl IntoIterator<Item = String>) -> i32 {
    let args: Vec<String> = args.into_iter().collect();
    run_with(&args, &mut std::io::stdout(), &mut std::io::stderr())
}

/// `run` with the streams supplied by the caller (tests).
pub fn run_with(args: &[String], out: &mut impl Write, err: &mut impl Write) -> i32 {
    let options = match parse(args) {
        Ok(o) => o,
        Err(e) => {
            let _ = writeln!(err, "{NAME}: {e}");
            let _ = writeln!(err, "Try '{NAME} --help'.");
            return 2;
        }
    };
    match execute(&options, out, err) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "{NAME}: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_formats::flm_export::export_flm;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn run(list: &[&str]) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(&args(list), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn help_and_version_text() {
        let (code, out, err) = run(&["--help"]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(out.starts_with(&format!("{NAME} {VERSION}")));
        assert!(out.contains("Usage:"));
        assert!(out.contains("--headless"));
        assert!(out.contains("--version"));

        let (code, out, _) = run(&["--version"]);
        assert_eq!(code, 0);
        assert_eq!(out, format!("{NAME} {VERSION}\n"));

        // The short forms and help winning over a later project.
        assert_eq!(parse(&args(&["-h"])).unwrap().command, Command::Help);
        assert_eq!(parse(&args(&["-V"])).unwrap().command, Command::Version);
        assert_eq!(
            parse(&args(&["--headless", "x.flm", "--help"])).unwrap().command,
            Command::Help
        );
    }

    #[test]
    fn mode_dispatch() {
        assert_eq!(parse(&args(&[])).unwrap().command, Command::Gui);
        assert_eq!(parse(&args(&["song.flm"])).unwrap().command, Command::Gui);
        assert_eq!(
            parse(&args(&["--headless", "song.flm"])).unwrap().command,
            Command::Import { path: PathBuf::from("song.flm") }
        );
        assert_eq!(
            parse(&args(&["--no-window", "song.flm"])).unwrap().command,
            Command::Import { path: PathBuf::from("song.flm") }
        );
        assert!(parse(&args(&["--headless"])).is_err());
    }

    #[test]
    fn gui_is_reported_unsupported() {
        let (code, out, err) = run(&["song.flm"]);
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert!(err.contains("graphical interface is not ported"), "{err}");
        assert!(err.contains("--headless"), "{err}");
    }

    #[test]
    fn flags_values_and_file_arguments() {
        let o = parse(&args(&["--lang", "de", "--headless", "song.flm"])).unwrap();
        assert_eq!(o.lang.as_deref(), Some("de"));
        assert_eq!(o.command, Command::Import { path: PathBuf::from("song.flm") });

        // A desktop-entry field code is not a file.
        assert_eq!(
            parse(&args(&["%F", "--headless", "song.flm"])).unwrap().command,
            Command::Import { path: PathBuf::from("song.flm") }
        );

        // Unknown flags are ignored like the C++ entry point.
        let o = parse(&args(&["--headless", "--mystery", "song.flm"])).unwrap();
        assert_eq!(o.ignored, vec!["--mystery".to_string()]);
        assert_eq!(o.command, Command::Import { path: PathBuf::from("song.flm") });

        // The first file argument wins (D#92: a project replaces the one before it).
        assert_eq!(
            parse(&args(&["--headless", "one.flm", "two.flm"])).unwrap().command,
            Command::Import { path: PathBuf::from("one.flm") }
        );

        assert!(parse(&args(&["--lang"])).is_err());
        assert!(parse(&args(&["--offline", "--demo", "--no-plugins", "--headless", "x.flm"])).unwrap().offline);
    }

    #[test]
    fn test_profile_and_test_mode() {
        let env = |name: &str| match name {
            "LYNX_PROFILE_DIR" => Some("  \"/tmp/lynx-profile\"  ".to_string()),
            "LYNX_TEST_MODE" => Some("1".to_string()),
            _ => None,
        };
        let o = parse_with(&args(&["--headless", "x.flm"]), env).unwrap();
        assert_eq!(o.profile, Some(PathBuf::from("/tmp/lynx-profile")));
        assert!(o.test_mode);

        // --profile overrides the environment; a relative one is refused.
        let o = parse_with(&args(&["--profile", "/tmp/other", "x.flm"]), |_| None).unwrap();
        assert_eq!(o.profile, Some(PathBuf::from("/tmp/other")));
        assert!(parse_with(&args(&["--profile", "relative", "x.flm"]), |_| None).is_err());

        // The environment path is ignored when it is not absolute (C++ profileDirFrom).
        let o = parse_with(&args(&["x.flm"]), |n| {
            (n == "LYNX_PROFILE_DIR").then(|| "relative".to_string())
        })
        .unwrap();
        assert_eq!(o.profile, None);
    }

    #[test]
    fn remote_control_and_event_test() {
        let o = parse_with(&args(&["--demo", "--headless", "x.flm"]), |_| None).unwrap();
        assert!(o.remote_control);

        let o = parse_with(&args(&["--headless", "x.flm"]), |n| {
            match n {
                "LYNX_CONTROL_ENABLED" => Some("1".to_string()),
                "LYNX_CONTROL_DISCOVERY" => Some("/tmp/connection.json".to_string()),
                _ => None,
            }
        })
        .unwrap();
        assert!(o.remote_control);
        assert_eq!(o.remote_discovery, Some(PathBuf::from("/tmp/connection.json")));

        // --open-event-test delivers its file only in test mode.
        assert!(parse_with(&args(&["--open-event-test", "0", "event.flm", "--headless"]), |_| None).is_err());
        let o = parse_with(&args(&["--open-event-test", "0", "event.flm", "--headless"]), |n| {
            (n == "LYNX_TEST_MODE").then(|| "1".to_string())
        })
        .unwrap();
        assert_eq!(o.command, Command::Import { path: PathBuf::from("event.flm") });
        assert_eq!(o.ignored, Vec::<String>::new());
    }

    #[test]
    fn headless_import_of_a_project_written_by_the_formats_writer() {
        use lynx_formats::model::*;

        let mut source = MemoryProject::default();
        source.set_info(SongInfo { title: "Porting Test".into(), bpm: 128.0, ..SongInfo::default() });
        let sample = source.add_sample(SampleInfo { name: "kick".into(), ..SampleInfo::default() });
        let instrument = source.add_instrument(InstrumentInfo {
            name: "Synth".into(),
            kind: "minisynth".into(),
            zones: vec![ZoneInfo { sample, root_key: 60, ..ZoneInfo::default() }],
            ..InstrumentInfo::default()
        });
        let channel = source.add_channel(ChannelInfo {
            name: "Synth".into(),
            instrument: Some(instrument),
            kind: "generator".into(),
            ..ChannelInfo::default()
        });
        let pattern = source.add_pattern(PatternInfo {
            name: "P".into(),
            notes: vec![NoteInfo { start: 0, length: 960, key: 60, velocity: 1.0, channel, ..NoteInfo::default() }],
            ..PatternInfo::default()
        });
        let track = source.add_track(TrackInfo { name: "T".into(), ..TrackInfo::default() });
        source.add_clip(ClipInfo {
            kind: ClipKind::Pattern,
            track,
            pattern: Some(pattern),
            length: 960,
            ..ClipInfo::default()
        });

        let dir = std::env::temp_dir().join(format!("lynx-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("roundtrip.flm");
        std::fs::write(&file, export_flm(&source)).unwrap();

        let (code, out, err) = run(&["--headless", file.to_str().unwrap()]);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains(&format!("project: {}", file.display())), "{out}");
        assert!(out.contains("format: FLM"), "{out}");
        assert!(out.contains("tempo: 128"), "{out}");
        assert!(out.contains("tracks: 1"), "{out}");
        assert!(out.contains("patterns: 1"), "{out}");
        assert!(out.contains("channels: 1"), "{out}");
    }

    #[test]
    fn headless_import_errors() {
        let (code, _, err) = run(&["--headless", "/definitely/not/here.flm"]);
        assert_eq!(code, 1);
        assert!(err.contains("cannot read"), "{err}");

        let dir = std::env::temp_dir().join(format!("lynx-app-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.unknown");
        std::fs::write(&file, b"nothing").unwrap();
        let (code, _, err) = run(&["--headless", file.to_str().unwrap()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(code, 1);
        assert!(err.contains("unsupported project format"), "{err}");
    }

    #[test]
    fn headless_import_of_a_native_lynx_project() {
        use lynx_core::song::channel::{ChannelDef, InstrumentKind};
        use lynx_core::song::song::Song;

        let mut song = Song::default();
        song.bpm = 140.0;
        song.info.title = "Native".into();
        song.channels.push(ChannelDef { name: "Lead".into(), instrument: InstrumentKind::Sytrus, ..ChannelDef::default() });
        song.patterns.push(Default::default());

        let dir = std::env::temp_dir().join(format!("lynx-app-lynx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("native.lynx");
        project_file::save(&song, &file).unwrap();

        let (code, out, err) = run(&["--headless", file.to_str().unwrap()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("format: LYNX"), "{out}");
        assert!(out.contains("title: Native"), "{out}");
        assert!(out.contains("tempo: 140"), "{out}");
        assert!(out.contains("channels: 1"), "{out}");
        assert!(out.contains("patterns: 1"), "{out}");
    }

    #[test]
    fn diagnostic_modes_write_their_report() {
        let dir = std::env::temp_dir().join(format!("lynx-app-diag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let paths_file = dir.join("paths.txt");
        let (code, _, err) = run(&["--paths", paths_file.to_str().unwrap()]);
        assert_eq!(code, 0, "stderr: {err}");
        let text = std::fs::read_to_string(&paths_file).unwrap();
        assert!(text.contains("settings="), "{text}");

        let package_file = dir.join("package.txt");
        let (code, _, err) = run(&["--packageinfo", package_file.to_str().unwrap()]);
        assert_eq!(code, 0, "stderr: {err}");
        let text = std::fs::read_to_string(&package_file).unwrap();
        assert!(text.contains("packaged="), "{text}");
        assert!(text.contains("result="), "{text}");

        let devices_file = dir.join("devices.txt");
        let (code, _, err) = run(&["--devices", devices_file.to_str().unwrap()]);
        assert_eq!(code, 0, "stderr: {err}");
        let text = std::fs::read_to_string(&devices_file).unwrap();
        assert!(text.contains("audio="), "{text}");
        assert!(text.contains("plugins="), "{text}");
        assert!(text.contains("result=unavailable"), "{text}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_test_flag_updater_and_live_flags_dispatch() {
        let (code, out, err) = run(&["--selftest"]);
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert!(err.contains("hidden test mode '--selftest'"), "{err}");
        assert!(err.contains("not ported"), "{err}");

        let dir = std::env::temp_dir().join(format!("lynx-app-update-{}", std::process::id()));
        let setup = dir.join("setup.exe");
        let folder = dir.join("app");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&setup, b"setup").unwrap();
        let (code, _, err) = run(&["--apply-update", setup.to_str().unwrap(), folder.to_str().unwrap(), "42", "proj.lynx"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(code, 1);
        assert!(err.contains("setup.exe"), "{err}");
        assert!(err.contains("pid 42"), "{err}");
        assert!(err.contains("Windows-only"), "{err}");

        let (code, _, err) = run(&["--live-name", "Host", "--live-follow"]);
        assert_eq!(code, 1);
        assert!(err.contains("live session"), "{err}");

        let o = parse(&args(&["--live-name", "Host", "--live-follow", "--live-resume"])).unwrap();
        assert_eq!(o.live.name.as_deref(), Some("Host"));
        assert!(o.live.follow && o.live.resume);
        assert_eq!(o.command, Command::LiveSession { options: o.live.clone() });
    }

    #[test]
    fn live_session_state() {
        let options = LiveOptions {
            name: Some(String::new()),
            relay: Some("relay.example".into()),
            chat: Some("hello".into()),
            follow: true,
            resume: true,
        };
        let state = options.resolve(Some(Path::new("/tmp/song.lynx")), "Me");
        assert_eq!(state.name, "Me");
        assert_eq!(state.relay.as_deref(), Some("relay.example"));
        assert_eq!(state.chat.as_deref(), Some("hello"));
        assert!(state.follow && state.resume && state.auto_accept);
        // Resume takes the journal's project instead of the given one.
        assert_eq!(state.project_file, None);

        let fresh = LiveOptions::default().resolve(Some(Path::new("/tmp/song.lynx")), "Me");
        assert_eq!(fresh.project_file, Some(PathBuf::from("/tmp/song.lynx")));
        assert!(!fresh.auto_accept);
    }
}
