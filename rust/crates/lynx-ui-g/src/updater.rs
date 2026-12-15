//! The update bar, the controller's state machine and the installer helper's decisions. Port of the
//! logic of `src/ui/Updater.cpp`; the files and processes are a host.

use crate::update_check::{self, AppImageNote, InstallingNote, Method, Release, Settings, Version};

pub const BAR_HEIGHT: i32 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// the bar offers the update
    Available,
    /// (progress, Cancel)
    Downloading,
    /// appimageupdatetool runs
    Working,
    /// downloaded and checked: "Install and restart" / "Restart now"
    Ready,
    /// the zip / dmg was saved to Downloads
    Saved,
    Failed,
    /// the first start after an update by the installer
    Updated,
}

#[derive(Clone, Debug)]
pub struct ControllerState {
    pub phase: Phase,
    pub manual: bool,
    pub hidden: bool,
    pub release: Option<Release>,
    pub error: String,
    pub progress: f32,
    /// the release being installed is older (Help › Go back to...)
    pub rolling_back: bool,
    /// the downloaded file / the AppImage to start
    pub result: Option<String>,
    /// after an AppImage update, the old copy still on disk
    pub old_copy: Option<String>,
}

impl Default for ControllerState {
    fn default() -> Self {
        ControllerState {
            phase: Phase::Idle,
            manual: false,
            hidden: false,
            release: None,
            error: String::new(),
            progress: -1.0,
            rolling_back: false,
            result: None,
            old_copy: None,
        }
    }
}

impl ControllerState {
    pub fn version_text(&self) -> String {
        self.release.as_ref().map(|r| r.version.text()).unwrap_or_default()
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.hidden = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Warning,
    Question,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCommand {
    /// GET the release list (the check)
    FetchReleaseList,
    /// Write the fetched list to the cache file
    WriteCache,
    PersistSettings,
    /// Download the flavour's asset (and check it)
    Download,
    OpenReleasePage,
    RunAppImageTool,
    /// the installer was downloaded: ask to save the project, then run it
    SaveProjectThenRunInstaller,
    /// the zip / dmg / AppImage is ready: ask to save the project, then start it
    SaveProjectThenRestart,
    Reveal(String),
    WriteAppImageNote,
    ShowMessage { kind: MessageKind, title: String, text: String },
}

#[derive(Clone, Debug)]
pub enum UpdateEvent {
    /// The Check for updates action (the bar's or Help's).
    CheckNow { manual: bool, busy: bool },
    /// The release list came back: parsed releases, a failure, the running version and whether it was fetched.
    CheckDone { releases: Vec<Release>, failure: Option<String>, running: Version, fetched: bool, fixture: bool, now_ms: i64 },
    Progress(f32),
    /// A download started.
    DownloadStarted,
    /// The flavour's file was downloaded and checked (or not).
    DownloadDone { ok: bool, cancelled: bool, failure: String },
    /// The zip / dmg was saved to `folder`.
    Saved { folder: String },
    /// appimageupdatetool updated the AppImage in place.
    AppImageToolDone { ok: bool, cancelled: bool, old_copy: Option<String> },
    /// A step failed with `why`.
    Failed { why: String },
    /// The installer helper's result was read at the next start.
    UpdateResult { ok: bool, detail: String, version: Version, from: Version, went_back: bool, notes: String },
    /// The AppImage note of the previous run.
    AppImageResult { note: AppImageNote, cache: Vec<Release>, running: Version, old_copy_exists: bool, running_is_appimage: bool },
    Hide,
}

/// Applies an event; the commands are the host's work. `settings` is the updates.txt state.
pub fn apply(
    c: &mut ControllerState,
    event: UpdateEvent,
    method: Method,
    settings: &mut Settings,
) -> Vec<UpdateCommand> {
    let mut out = Vec::new();
    match event {
        UpdateEvent::CheckNow { manual, busy } => {
            if busy || (!manual && matches!(c.phase, Phase::Available | Phase::Ready)) {
                return out;
            }
            c.manual = manual;
            if manual {
                c.set_phase(Phase::Checking);
            }
            out.push(UpdateCommand::FetchReleaseList);
        }
        UpdateEvent::CheckDone { releases, failure, running, fetched, fixture, now_ms } => {
            if c.phase == Phase::Checking {
                c.phase = Phase::Idle;
            }
            if let Some(failure) = failure {
                if c.manual {
                    out.push(UpdateCommand::ShowMessage {
                        kind: MessageKind::Warning,
                        title: "Check for updates".into(),
                        text: format!("Could not check for updates ({failure}). Try again later."),
                    });
                }
                return out;
            }
            let best = update_check::newest_index(&releases, &running);
            if best < 0 {
                if c.manual {
                    out.push(UpdateCommand::ShowMessage {
                        kind: MessageKind::Info,
                        title: "Check for updates".into(),
                        text: format!("You're up to date: LYNX SHARE {} is the newest version.", running.text()),
                    });
                }
                return out;
            }
            let found = releases[best as usize].clone();
            if fetched && !fixture {
                settings.last_check_ms = now_ms;
                out.push(UpdateCommand::WriteCache);
                out.push(UpdateCommand::PersistSettings);
            }
            if !update_check::should_show(&found, settings, c.manual) {
                return out;
            }
            c.release = Some(found);
            c.rolling_back = false;
            c.error.clear();
            c.set_phase(Phase::Available);
        }
        UpdateEvent::Progress(p) => c.progress = p,
        UpdateEvent::DownloadStarted => {
            c.progress = 0.0;
            c.set_phase(Phase::Downloading);
        }
        UpdateEvent::DownloadDone { ok, cancelled, failure } => {
            if ok {
                match method {
                    Method::RunInstaller => {
                        c.set_phase(Phase::Ready);
                        out.push(UpdateCommand::SaveProjectThenRunInstaller);
                    }
                    Method::DownloadAndReveal => {
                        c.set_phase(Phase::Saved);
                        if let Some(folder) = c.result.as_deref().map(parent_folder) {
                            out.push(UpdateCommand::Reveal(folder));
                        }
                    }
                    Method::AppImageUpdate => {
                        c.set_phase(Phase::Ready);
                        out.push(UpdateCommand::WriteAppImageNote);
                    }
                    _ => c.set_phase(Phase::Ready),
                }
            } else if cancelled {
                c.set_phase(if c.rolling_back { Phase::Idle } else { Phase::Available });
            } else {
                c.error = failure;
                c.set_phase(Phase::Failed);
            }
        }
        UpdateEvent::Saved { folder } => {
            c.set_phase(Phase::Saved);
            out.push(UpdateCommand::Reveal(folder));
        }
        UpdateEvent::AppImageToolDone { ok, cancelled, old_copy } => {
            if ok {
                c.old_copy = old_copy;
                c.set_phase(Phase::Ready);
                out.push(UpdateCommand::WriteAppImageNote);
            } else if cancelled {
                c.set_phase(Phase::Available);
            } else {
                c.error = "appimageupdatetool could not update the AppImage".into();
                c.set_phase(Phase::Failed);
            }
        }
        UpdateEvent::Failed { why } => {
            c.error = why;
            c.set_phase(Phase::Failed);
        }
        UpdateEvent::UpdateResult { ok, detail, version, from, went_back, notes } => {
            if ok {
                c.rolling_back = went_back;
                c.release = Some(Release { version, body: notes, ..Release::default() });
                c.set_phase(Phase::Updated);
                if from.valid {
                    *settings = if went_back { update_check::after_rollback(settings.clone(), &from) } else { update_check::after_update(settings.clone(), &from) };
                    out.push(UpdateCommand::PersistSettings);
                }
            } else {
                out.push(UpdateCommand::ShowMessage {
                    kind: MessageKind::Warning,
                    title: "Update".into(),
                    text: format!("The update could not be installed ({detail}). This version of LYNX SHARE is still installed; details in the update log."),
                });
            }
        }
        UpdateEvent::AppImageResult { note, cache, running, old_copy_exists, running_is_appimage } => {
            match update_check::app_image_note_use(&note, &running) {
                update_check::AppImageNoteUse::Keep => {}
                update_check::AppImageNoteUse::Drop => {}
                update_check::AppImageNoteUse::Show => {
                    c.rolling_back = note.rollback;
                    let installed = update_check::parse_version(&note.version);
                    c.release = cache.into_iter().find(|r| update_check::compare(&r.version, &installed) == 0);
                    if c.release.is_none() {
                        c.release = Some(Release { version: installed, ..Release::default() });
                    }
                    c.old_copy = if old_copy_exists && running_is_appimage { Some(note.old_copy.clone()) } else { None };
                    c.set_phase(Phase::Updated);
                }
            }
        }
        UpdateEvent::Hide => c.hidden = true,
    }
    out
}

/// The Update button of the bar (or Help › Check for updates...): what happens next.
/// The version "Go back" offers: the recorded previous one when it is older than the running
/// version, else the newest release the rollback rule picks. Empty when there is none.
pub fn previous_version(offered: bool, running: &Version, settings: &Settings, releases: &[Release]) -> String {
    if !offered {
        return String::new();
    }
    let previous = update_check::parse_version(&settings.previous);
    if previous.valid && update_check::compare(&previous, running) < 0 {
        return previous.text();
    }
    let index = update_check::rollback_index(releases, running, &settings.previous);
    if index >= 0 {
        return releases[index as usize].version.text();
    }
    String::new()
}

pub fn start_update(c: &mut ControllerState, method: Method, offline: bool, appimage_tool: bool, running: &Version, settings: &mut Settings) -> Vec<UpdateCommand> {
    if offline {
        return vec![UpdateCommand::ShowMessage {
            kind: MessageKind::Info,
            title: "Update".into(),
            text: "LYNX SHARE is in offline mode (LYNX_OFFLINE or --offline), so it does not connect to the internet: no update check and no update download."
                .into(),
        }];
    }
    match method {
        Method::RunInstaller | Method::DownloadAndReveal => vec![UpdateCommand::Download],
        Method::AppImageUpdate => {
            if appimage_tool && !c.rolling_back {
                c.progress = -1.0;
                c.set_phase(Phase::Working);
                vec![UpdateCommand::RunAppImageTool]
            } else {
                vec![UpdateCommand::Download]
            }
        }
        Method::OpenPage => {
            *settings = if c.rolling_back {
                update_check::after_rollback(settings.clone(), running)
            } else {
                update_check::after_update(settings.clone(), running)
            };
            vec![UpdateCommand::OpenReleasePage, UpdateCommand::PersistSettings]
        }
        Method::None => Vec::new(),
    }
}

fn parent_folder(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(i) if i > 0 => path[..i].to_string(),
        _ => String::new(),
    }
}

// --- the bar's data -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseKind {
    Hide,
    SkipThisVersion,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateBarData {
    pub visible: bool,
    pub text: String,
    /// -1: no progress line
    pub progress_tenths: i32,
    pub notes: Option<String>,
    pub update: Option<String>,
    pub other: Option<String>,
    pub close: Option<CloseKind>,
}

pub fn bar_data(c: &ControllerState, method: Method) -> UpdateBarData {
    let v = c.version_text();
    let installer = method == Method::RunInstaller;
    let mut d = UpdateBarData { visible: !c.hidden, progress_tenths: -1, close: Some(CloseKind::Hide), ..Default::default() };
    match c.phase {
        Phase::Available => {
            d.text = format!("LYNX SHARE {v} is available");
            d.notes = Some("What's new".into());
            d.update = Some(if method == Method::OpenPage { "Download...".into() } else { "Update".into() });
            d.close = Some(CloseKind::SkipThisVersion);
        }
        Phase::Downloading => {
            d.progress_tenths = if c.progress >= 0.0 { (c.progress * 100.0).round() as i32 } else { -1 };
            let percent = if d.progress_tenths >= 0 { format!(" {percent}%", percent = d.progress_tenths) } else { String::new() };
            d.text = if c.rolling_back {
                format!("Going back to LYNX SHARE {v}: downloading...{percent}")
            } else {
                format!("Downloading LYNX SHARE {v}...{percent}")
            };
            d.other = Some("Cancel".into());
            d.close = None;
        }
        Phase::Working => {
            d.text = format!("Updating the AppImage to LYNX SHARE {v}...");
            d.other = Some("Cancel".into());
            d.close = None;
        }
        Phase::Ready => {
            d.text = if c.rolling_back {
                if installer { format!("The earlier LYNX SHARE {v} is downloaded and ready to install") } else { format!("The earlier LYNX SHARE {v} is ready") }
            } else if installer {
                format!("LYNX SHARE {v} is downloaded and ready to install")
            } else {
                format!("LYNX SHARE {v} is ready")
            };
            if !c.rolling_back {
                d.notes = Some("What's new".into());
            }
            d.update = Some(if installer { "Install and restart".into() } else { "Restart now".into() });
        }
        Phase::Saved => {
            let folder = c.result.as_deref().map(parent_folder).unwrap_or_default();
            d.text = format!("LYNX SHARE {v} was saved to {folder}");
            d.other = Some("Show in folder".into());
        }
        Phase::Failed => {
            d.text = format!("The update failed: {}", c.error);
            d.update = Some("Try again".into());
            d.other = Some("Open the release page".into());
        }
        Phase::Updated => {
            d.text = if c.rolling_back {
                format!("LYNX SHARE went back to {v}. Help > Check for updates... offers the newer version again.")
            } else {
                format!("LYNX SHARE was updated to {v}")
            };
            let body = c.release.as_ref().map(|r| !r.body.is_empty()).unwrap_or(false);
            if body && !c.rolling_back {
                d.notes = Some("What's new".into());
            }
            if c.old_copy.is_some() {
                d.other = Some("Delete the old copy...".into());
            }
        }
        Phase::Idle | Phase::Checking => d.visible = false,
    }
    d
}

// --- the installer helper -----------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyArgs {
    pub setup: String,
    pub folder: String,
    pub pid: u32,
    pub project: String,
}

/// `LYNX.exe --apply-update <setup.exe> <install folder> <pid> [project]`.
pub fn apply_helper_args(args: &[String]) -> Option<ApplyArgs> {
    let at = args.iter().position(|a| a == "--apply-update")?;
    let get = |i: usize| args.get(at + i).cloned().unwrap_or_default();
    Some(ApplyArgs { setup: get(1), folder: get(2), pid: get(3).parse().unwrap_or(0), project: get(4) })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitResult {
    Exited,
    TimedOut,
    NoHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerExit {
    Ok,
    Code(i32),
    Timeout,
}

/// The files and processes the helper touches.
pub trait InstallerHost {
    fn read_text(&mut self, path: &str) -> Option<String>;
    fn exists_file(&mut self, path: &str) -> bool;
    fn exists(&mut self, path: &str) -> bool;
    fn is_dir(&mut self, path: &str) -> bool;
    fn write_text(&mut self, path: &str, text: &str) -> bool;
    /// Deletes a file, or a folder with everything in it.
    fn delete_entry(&mut self, path: &str) -> bool;
    fn delete_file(&mut self, path: &str) -> bool;
    fn list_files(&mut self, folder: &str, extensions: &[&str]) -> Vec<String>;
    fn start_process(&mut self, program: &str, args: &[String]) -> bool;
    fn wait_for_process(&mut self, pid: u32, timeout_ms: u64) -> WaitResult;
    /// The exe can be replaced (not locked by a child process).
    fn can_replace(&mut self, path: &str) -> bool;
    fn run_installer(&mut self, setup: &str, folder: &str) -> InstallerExit;
    fn sleep_ms(&mut self, ms: u64);
    fn reveal(&mut self, path: &str);
    fn open_url(&mut self, url: &str);
}

fn join(folder: &str, name: &str) -> String {
    if folder.ends_with(['/', '\\']) {
        format!("{folder}{name}")
    } else {
        format!("{folder}/{name}")
    }
}

/// Removes the install-folder entries that arrived after the version installed (the older installer does
/// not know them). Returns the names removed.
pub fn remove_newer_leftovers(host: &mut impl InstallerHost, folder: &str, installing_txt: &str) -> Vec<String> {
    let mut removed = Vec::new();
    if !host.exists_file(installing_txt) || !host.is_dir(folder) {
        return removed;
    }
    let Some(text) = host.read_text(installing_txt) else { return removed };
    let note = update_check::parse_installing(&text);
    for name in update_check::entries_newer_than(&update_check::parse_version(&note.version)) {
        let entry = join(folder, &name);
        if !host.exists(&entry) {
            continue;
        }
        if host.delete_entry(&entry) {
            removed.push(name);
        }
    }
    removed
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperOutcome {
    NotApplyHelper,
    Done { ok: bool, detail: String, removed: Vec<String>, restarted: bool },
}

/// Runs the `--apply-update` helper: waits for the old LYNX to end, runs the installer silently over
/// the folder, removes newer leftovers, writes result.txt and starts LYNX again.
pub fn run_apply_helper(host: &mut impl InstallerHost, args: &[String]) -> HelperOutcome {
    let Some(a) = apply_helper_args(args) else { return HelperOutcome::NotApplyHelper };
    let result_file = match a.setup.rfind(['/', '\\']) {
        Some(i) => join(&a.setup[..i], "result.txt"),
        None => "result.txt".to_string(),
    };
    let exe = join(&a.folder, "LYNX.exe");
    let project = a.project.clone();
    fn done(
        host: &mut impl InstallerHost,
        result_file: &str,
        exe: &str,
        project: &str,
        ok: bool,
        detail: &str,
        removed: Vec<String>,
    ) -> HelperOutcome {
        host.write_text(result_file, &format!("result={}\ndetail={detail}\n", if ok { "ok" } else { "failed" }));
        let restarted = if host.exists_file(exe) {
            let project_args: Vec<String> = if !project.is_empty() && is_absolute(project) { vec![project.to_string()] } else { Vec::new() };
            host.start_process(exe, &project_args)
        } else {
            false
        };
        HelperOutcome::Done { ok, detail: detail.to_string(), removed, restarted }
    }
    if !host.exists_file(&a.setup) || !host.is_dir(&a.folder) {
        let missing = if !host.exists_file(&a.setup) { a.setup.clone() } else { a.folder.clone() };
        return done(host, &result_file, &exe, &project, false, &format!("missing {missing}"), Vec::new());
    }
    if a.pid != 0 {
        match host.wait_for_process(a.pid, 120000) {
            WaitResult::TimedOut => return done(host, &result_file, &exe, &project, false, "LYNX SHARE did not close", Vec::new()),
            WaitResult::Exited | WaitResult::NoHandle => {}
        }
    }
    for _ in 0..150 {
        if !host.exists_file(&exe) || host.can_replace(&exe) {
            break;
        }
        host.sleep_ms(200);
    }
    match host.run_installer(&a.setup, &a.folder) {
        InstallerExit::Timeout => done(host, &result_file, &exe, &project, false, "the installer did not finish", Vec::new()),
        InstallerExit::Code(code) if code != 0 => {
            done(host, &result_file, &exe, &project, false, &format!("installer exit code {code}"), Vec::new())
        }
        _ => {
            let removed = remove_newer_leftovers(host, &a.folder, &join(&a.folder, "installing.txt"));
            done(host, &result_file, &exe, &project, true, "", removed)
        }
    }
}

/// Windows absolute paths (and the host's own): a drive or a share, or a leading slash.
pub fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\'))
}

/// What the next start reads from the update folder (afterStart), as state.
#[derive(Clone, Debug, PartialEq)]
pub struct AfterStart {
    pub phase: Phase,
    pub release: Option<Release>,
    pub rolling_back: bool,
    pub message: Option<(MessageKind, String, String)>,
    pub settings: Option<Settings>,
    pub cleaned: Vec<String>,
    /// the helper copy may be deleted 15 s later (no update of this session needs the folder)
    pub delete_helper_later: bool,
}

/// afterStart: the helper's result, the "was updated to" bar, the AppImage note and the folder's cleanup.
pub fn after_start(
    host: &mut impl InstallerHost,
    update_folder: &str,
    cache: &[Release],
    running: &Version,
    settings: &Settings,
) -> AfterStart {
    let mut out = AfterStart { phase: Phase::Idle, release: None, rolling_back: false, message: None, settings: None, cleaned: Vec::new(), delete_helper_later: false };
    let result_file = join(update_folder, "result.txt");
    if host.exists_file(&result_file) {
        let values = host.read_text(&result_file).unwrap_or_default();
        let (mut result, mut detail, mut version) = (String::new(), String::new(), String::new());
        for line in values.lines() {
            if let Some(v) = line.strip_prefix("result=") {
                result = v.trim().to_string();
            }
            if let Some(v) = line.strip_prefix("detail=") {
                detail = v.trim().to_string();
            }
            if let Some(v) = line.strip_prefix("version=") {
                version = v.trim().to_string();
            }
        }
        host.delete_file(&result_file);
        let installing = join(update_folder, "installing.txt");
        let note = update_check::parse_installing(&host.read_text(&installing).unwrap_or_default());
        if version.is_empty() {
            version = note.version.clone();
        }
        let from = update_check::parse_version(&note.from);
        if result == "ok" {
            if from.valid {
                out.settings = Some(if note.rollback { update_check::after_rollback(settings.clone(), &from) } else { update_check::after_update(settings.clone(), &from) });
            }
            out.rolling_back = note.rollback;
            let installed = if version.is_empty() { running.clone() } else { update_check::parse_version(&version) };
            out.release = cache.iter().find(|r| update_check::compare(&r.version, &installed) == 0).cloned();
            if out.release.is_none() {
                let notes = join(update_folder, "installing-notes.md");
                let body = host.read_text(&notes).unwrap_or_default();
                out.release = Some(Release { version: installed, body, ..Release::default() });
            }
            out.phase = Phase::Updated;
        } else {
            out.message = Some((
                MessageKind::Warning,
                "Update".into(),
                format!("The update could not be installed ({detail}). This version of LYNX SHARE is still installed; details in the update log."),
            ));
        }
    }
    for name in ["installing.txt", "installing-notes.md"] {
        let path = join(update_folder, name);
        if host.exists_file(&path) && host.delete_file(&path) {
            out.cleaned.push(name.to_string());
        }
    }
    for path in host.list_files(update_folder, &["exe", "part", "tmp"]) {
        if host.delete_file(&path) {
            out.cleaned.push(path);
        }
    }
    out.delete_helper_later = matches!(out.phase, Phase::Idle | Phase::Checking | Phase::Available | Phase::Updated | Phase::Failed | Phase::Saved);
    out
}

/// The marker of a download stopped by Cancel (never shown).
pub const CANCELLED_MARKER: &str = "\u{1}cancelled";

// --- downloading and checking the flavour's file ------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadRequest {
    pub url: String,
    pub dest: String,
    /// bytes, 0 = unknown
    pub expected: i64,
    /// a short overall timeout (the release list)
    pub quick: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadResult {
    Ok,
    Failed(String),
    Cancelled,
}

/// The network and files a download needs.
pub trait DownloadHost {
    fn fetch_text(&mut self, url: &str, quick: bool) -> Result<String, String>;
    fn download(&mut self, request: &DownloadRequest, progress: &mut dyn FnMut(f32)) -> DownloadResult;
    fn exists_file(&mut self, path: &str) -> bool;
    fn delete_file(&mut self, path: &str) -> bool;
    fn move_file(&mut self, from: &str, to: &str) -> bool;
    fn sha256_file(&mut self, path: &str) -> Option<String>;
}

/// The progress of a download: -1 when the size is unknown.
pub fn download_progress(got: i64, expected: i64) -> f32 {
    if expected > 0 { (got as f64 / expected as f64).clamp(0.0, 1.0) as f32 } else { -1.0 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadReceipt {
    pub path: String,
    pub sha256: String,
}

/// Downloads the flavour's asset to `dest` and checks it against SHA256SUMS.txt.
pub fn fetch_verified(
    host: &mut impl DownloadHost,
    asset_name: &str,
    asset_url: &str,
    asset_size: i64,
    sums_url: Option<&str>,
    dest: &str,
) -> Result<DownloadReceipt, String> {
    let Some(sums_url) = sums_url else {
        return Err("the release has no checksums (SHA256SUMS.txt)".into());
    };
    let sums = host.fetch_text(sums_url, true)?;
    let expected = update_check::checksum_for(&sums, asset_name);
    if expected.is_empty() {
        return Err(format!("SHA256SUMS.txt has no line for {asset_name}"));
    }
    let part = format!("{dest}.part");
    let request = DownloadRequest { url: asset_url.to_string(), dest: part.clone(), expected: asset_size, quick: false };
    match host.download(&request, &mut |_p| {}) {
        DownloadResult::Ok => {}
        DownloadResult::Failed(f) => return Err(f),
        DownloadResult::Cancelled => return Err(CANCELLED_MARKER.into()),
    }
    let Some(actual) = host.sha256_file(&part) else {
        return Err(format!("can't read {part}"));
    };
    if !update_check::checksum_matches(&expected, &actual) {
        host.delete_file(&part);
        return Err("the download is damaged (its checksum does not match)".into());
    }
    host.delete_file(dest);
    if !host.move_file(&part, dest) {
        return Err(format!("can't write {dest}"));
    }
    Ok(DownloadReceipt { path: dest.to_string(), sha256: actual })
}

// --- installing ---------------------------------------------------------------------------------

/// What installing knows when it starts.
#[derive(Clone, Debug)]
pub struct InstallInput {
    pub setup: String,
    pub folder: String,
    pub exe: String,
    pub update_folder: String,
    pub pid: u32,
    pub project: Option<String>,
    pub release_version: Version,
    pub running: Version,
    pub rolling_back: bool,
    pub settings: Settings,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallStep {
    /// The host's "save the project?" prompt; only after its yes do the steps run.
    Confirm,
    DeleteFile(String),
    CopyFile { from: String, to: String },
    WriteFile { path: String, text: String },
    PersistSettings(String),
    StartProcess { program: String, args: Vec<String> },
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstallPlan {
    pub steps: Vec<InstallStep>,
    pub error: Option<String>,
    /// the settings to write back when starting failed (nothing was installed)
    pub restore_settings: Option<Settings>,
}

/// The steps of the installer path after "save the project?" (from `installAndRestart`).
pub fn install_plan(input: &InstallInput, start_ok: bool) -> InstallPlan {
    let helper = join(&input.update_folder, "LYNX-updater.exe");
    let note = InstallingNote { version: input.release_version.text(), from: input.running.text(), rollback: input.rolling_back };
    let mut steps = vec![
        InstallStep::Confirm,
        InstallStep::DeleteFile(helper.clone()),
        InstallStep::CopyFile { from: input.exe.clone(), to: helper.clone() },
        InstallStep::DeleteFile(join(&input.update_folder, "result.txt")),
        InstallStep::WriteFile { path: join(&input.update_folder, "installing.txt"), text: update_check::format_installing(&note) },
        InstallStep::WriteFile { path: join(&input.update_folder, "installing-notes.md"), text: input.body.clone() },
    ];
    let skipped = if input.rolling_back {
        let settings = update_check::skip_left(input.settings.clone(), &input.running);
        steps.push(InstallStep::PersistSettings(update_check::format_settings(&settings)));
        Some(settings)
    } else {
        None
    };
    let mut args = vec![
        helper.clone(),
        "--apply-update".to_string(),
        input.setup.clone(),
        input.folder.clone(),
        input.pid.to_string(),
    ];
    if let Some(project) = &input.project {
        args.push(project.clone());
    }
    if start_ok {
        steps.push(InstallStep::StartProcess { program: helper, args });
        steps.push(InstallStep::Quit);
        InstallPlan { steps, error: None, restore_settings: None }
    } else {
        InstallPlan {
            steps,
            error: Some(format!("can't start {helper}")),
            restore_settings: skipped.map(|_| input.settings.clone()),
        }
    }
}

/// The steps after "save the project?" for a downloaded program (the zip, dmg or AppImage).
pub fn restart_plan(program: &str, project: Option<&str>, start_ok: bool) -> InstallPlan {
    let mut args = vec![program.to_string()];
    if let Some(project) = project {
        args.push(project.to_string());
    }
    if start_ok {
        InstallPlan {
            steps: vec![InstallStep::StartProcess { program: program.to_string(), args }, InstallStep::Quit],
            error: None,
            restore_settings: None,
        }
    } else {
        InstallPlan { steps: Vec::new(), error: Some(format!("can't start {program}")), restore_settings: None }
    }
}

// --- the AppImage path --------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppImagePath {
    /// appimageupdatetool updates in place
    Tool,
    /// the new AppImage is downloaded beside the old one
    BesideOld,
    /// no AppImage: the file goes to Downloads
    Downloads,
}

pub fn appimage_path(current: Option<&str>, tool: Option<&str>, override_url: bool, rolling_back: bool) -> AppImagePath {
    if current.is_some() && tool.is_some() && !override_url && !rolling_back {
        AppImagePath::Tool
    } else if current.is_some() {
        AppImagePath::BesideOld
    } else {
        AppImagePath::Downloads
    }
}

/// Where the downloaded AppImage goes: the old one's folder, or Downloads when it can't be written.
pub fn appimage_folder(current: Option<&str>, folder_writable: bool, downloads: &str) -> String {
    match current {
        Some(path) if folder_writable => parent_folder(path),
        _ => downloads.to_string(),
    }
}

/// The note the next start reads after an AppImage update.
pub fn appimage_note(
    release: &Version,
    running: &Version,
    rolling_back: bool,
    by_tool: bool,
    current: Option<&str>,
    downloaded: Option<&str>,
) -> AppImageNote {
    AppImageNote {
        version: release.text(),
        from: running.text(),
        rollback: rolling_back,
        old_copy: update_check::app_image_old_copy(by_tool, current.unwrap_or(""), downloaded.unwrap_or("")),
    }
}



/// The bar's buttons, left to right from the right edge: Update, the other one, What's new.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarButton {
    Notes,
    Update,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarLayout {
    pub close: Option<crate::dialogs::Rect>,
    /// placed from the right edge in this order
    pub buttons: Vec<(BarButton, crate::dialogs::Rect)>,
    pub message: crate::dialogs::Rect,
    /// the 2 px progress line along the bottom
    pub progress: Option<crate::dialogs::Rect>,
}

/// The bar's layout at `width` x `height` (30 px): the message on the left, the buttons from the right,
/// the close cross at the far right, the progress line along the bottom.
pub fn bar_layout(data: &UpdateBarData, width: i32, height: i32, measure: impl Fn(&str) -> i32) -> BarLayout {
    use crate::dialogs::Rect;
    let mut r = Rect { x: 12, y: 4, w: width - 12 - 4, h: height - 8 };
    let mut close = None;
    if data.close.is_some() {
        let w = r.h + 4;
        close = Some(Rect { x: r.x + r.w - w, y: r.y, w, h: r.h });
        r.w -= w;
    }
    let mut buttons = Vec::new();
    for (kind, text) in [(BarButton::Update, &data.update), (BarButton::Other, &data.other), (BarButton::Notes, &data.notes)] {
        let Some(text) = text else { continue };
        let w = (measure(text) + 8).max(70);
        let x = r.x + r.w - w;
        buttons.push((kind, Rect { x, y: r.y, w, h: r.h }));
        r.w -= w + 6;
    }
    let message = Rect { x: r.x, y: r.y, w: r.w.max(0), h: r.h };
    let progress = (data.progress_tenths >= 0).then(|| Rect {
        x: 0,
        y: height - 2,
        w: (width as f64 * data.progress_tenths as f64 / 100.0).round() as i32,
        h: 2,
    });
    BarLayout { close, buttons, message, progress }
}

// --- the bar widget's state -----------------------------------------------------------------------

/// What a bar click asks the host to do (the `onClick` handlers of `UpdateBar` in Updater.cpp).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarAction {
    ShowReleaseNotes,
    /// Available/failed: start the update · Ready: install/restart.
    UpdatePressed,
    ReadyPressed,
    /// Downloading/working: stop the download or the AppImage tool.
    CancelPressed,
    RevealResult,
    OpenReleasePage,
    AskDeleteOldCopy,
    /// ✕ outside Available: just hide.
    Hide,
    /// ✕ on Available: skip this version, then hide (the host persists the skip).
    SkipThisVersion,
}

/// The bar component's state between refreshes: its data, whether it is shown, and the progress
/// post throttle (a change message at most ~8 times a second while downloading).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateBarWidget {
    pub data: UpdateBarData,
    pub shown: bool,
    pub last_progress_post_ms: i64,
}

impl UpdateBarWidget {
    /// Rebuilds the data from the controller; true when the visibility changed (the window relayouts).
    pub fn refresh(&mut self, c: &ControllerState, method: Method, now_ms: i64) -> bool {
        let data = bar_data(c, method);
        if c.phase == Phase::Downloading && data.progress_tenths >= 0 && progress_post_due(now_ms, self.last_progress_post_ms) {
            self.last_progress_post_ms = now_ms;
        }
        let changed = data.visible != self.shown;
        self.shown = data.visible;
        self.data = data;
        changed
    }

    /// Whether a progress change may be posted to the listeners yet (120 ms throttle).
    pub fn progress_due(&self, now_ms: i64) -> bool {
        progress_post_due(now_ms, self.last_progress_post_ms)
    }

    /// A click on a part of the bar; what it does follows the phase, as the C++ handlers do.
    pub fn click(&self, button: BarButton, phase: Phase) -> Option<BarAction> {
        match button {
            BarButton::Notes => self.data.notes.is_some().then_some(BarAction::ShowReleaseNotes),
            BarButton::Update => match phase {
                Phase::Available | Phase::Failed => Some(BarAction::UpdatePressed),
                Phase::Ready => Some(BarAction::ReadyPressed),
                _ => None,
            },
            BarButton::Other => match phase {
                Phase::Downloading | Phase::Working => Some(BarAction::CancelPressed),
                Phase::Saved => Some(BarAction::RevealResult),
                Phase::Failed => Some(BarAction::OpenReleasePage),
                Phase::Updated => Some(BarAction::AskDeleteOldCopy),
                _ => None,
            },
        }
    }

    /// The ✕: skipping this version only while it is offered, hiding always.
    pub fn click_close(&self, phase: Phase) -> BarAction {
        if phase == Phase::Available {
            BarAction::SkipThisVersion
        } else {
            BarAction::Hide
        }
    }
}

/// Posts a progress change at most every 120 ms (Updater.cpp's `setProgress` throttle).
pub fn progress_post_due(now_ms: i64, last_post_ms: i64) -> bool {
    last_post_ms == 0 || now_ms - last_post_ms >= 120
}

/// The bar as `showForSnapshot(state)` leaves it: 0 available, 1 downloading (42%), 2 failed,
/// 3 ready, 4 going back, 5 went back, 6 AppImage updated with its old copy.
pub fn bar_snapshot(state: i32, downloads_folder: &str) -> ControllerState {
    let mut c = ControllerState {
        release: Some(Release { version: update_check::parse_version("0.1.22-alpha"), body: "## New\n- The Update button".into(), ..Release::default() }),
        result: Some(format!("{downloads_folder}/LYNX-0.1.22-alpha-windows-x64.zip")),
        error: "the download is damaged (its checksum does not match)".into(),
        progress: 0.42,
        rolling_back: state == 4 || state == 5,
        ..ControllerState::default()
    };
    if c.rolling_back {
        if let Some(r) = &mut c.release {
            r.version = update_check::parse_version("0.1.27");
        }
    }
    c.old_copy = (state == 6).then(|| format!("{downloads_folder}/LYNX-0.1.21-alpha-x86_64.AppImage"));
    c.phase = match state {
        1 | 4 => Phase::Downloading,
        2 => Phase::Failed,
        3 => Phase::Ready,
        5 | 6 => Phase::Updated,
        _ => Phase::Available,
    };
    c
}

/// What `UpdateBar::paint` draws: the bg3 fill, the 3 px accent strip, the 1 px bottom border and
/// the progress line, plus the close cross's two strokes (10 x 10, 1.6 px).
#[derive(Clone, Debug, PartialEq)]
pub struct BarPaint {
    pub accent_strip: crate::dialogs::Rect,
    pub bottom_border: crate::dialogs::Rect,
    pub progress: Option<crate::dialogs::Rect>,
    pub close_cross: [(i32, i32, i32, i32); 2],
}

pub fn bar_paint(data: &UpdateBarData, width: i32, height: i32, close: Option<crate::dialogs::Rect>) -> BarPaint {
    let progress = (data.progress_tenths >= 0).then(|| crate::dialogs::Rect {
        x: 0,
        y: height - 2,
        w: (width as f64 * data.progress_tenths as f64 / 100.0).round() as i32,
        h: 2,
    });
    let (cx, cy) = close.map(|r| (r.x + 8, r.y + (r.h - 10) / 2)).unwrap_or((0, 0));
    BarPaint {
        accent_strip: crate::dialogs::Rect { x: 0, y: 0, w: 3, h: height },
        bottom_border: crate::dialogs::Rect { x: 0, y: height - 1, w: width, h: 1 },
        progress,
        close_cross: [(cx, cy, cx + 10, cy + 10), (cx + 10, cy, cx, cy + 10)],
    }
}

/// The release notes window's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotesModel {
    pub title: String,
    pub lines: Vec<update_check::NoteLine>,
    pub page: String,
    pub update_visible: bool,
    pub update_text: String,
    pub title_is_release_name: bool,
    pub notes_empty_line: Option<String>,
}

/// The notes window of a release, with the Update button only while an update is offered.
pub fn release_notes_model(release: &Release, phase: Phase, method: Method) -> ReleaseNotesModel {
    let version = release.version.text();
    let can_update = phase == Phase::Available && method != Method::None;
    ReleaseNotesModel {
        title: if release.name.is_empty() { format!("LYNX SHARE {version}") } else { release.name.clone() },
        title_is_release_name: !release.name.is_empty(),
        lines: update_check::release_notes(&release.body),
        page: if release.page.is_empty() { update_check::RELEASES_PAGE.to_string() } else { release.page.clone() },
        update_visible: can_update,
        update_text: if method == Method::OpenPage { "Download...".into() } else { "Update".into() },
        notes_empty_line: update_check::release_notes(&release.body).is_empty().then(|| "This release has no notes.".to_string()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotesLayout {
    pub title: crate::dialogs::Rect,
    pub viewport: crate::dialogs::Rect,
    pub github: crate::dialogs::Rect,
    pub close: crate::dialogs::Rect,
    pub update: Option<crate::dialogs::Rect>,
    /// the width the notes text lays out at
    pub notes_width: i32,
}

/// The notes window's layout (680 x 540): the title row, the scrolling notes, the three buttons.
pub fn release_notes_layout(model: &ReleaseNotesModel, notes_content_height: i32, scroll_bar: i32) -> ReleaseNotesLayout {
    use crate::dialogs::Rect;
    const W: i32 = 680;
    const H: i32 = 540;
    let title = Rect { x: 0, y: crate::dialogs::DIALOG_ACCENT_STRIP, w: W, h: 44 };
    let body = Rect { x: 16, y: 45 + 16, w: W - 32, h: H - 45 - 32 };
    let mut buttons = Rect { x: body.x, y: body.y + body.h - 30, w: body.w, h: 30 };
    let viewport = Rect { x: body.x + 1, y: body.y + 1, w: body.w - 2, h: buttons.y - 12 - (body.y + 1) };
    let mut update = None;
    if model.update_visible {
        update = Some(Rect { x: buttons.x + buttons.w - 120, y: buttons.y, w: 120, h: 30 });
        buttons.w -= 120 + 8;
    }
    let close = Rect { x: buttons.x + buttons.w - 100, y: buttons.y, w: 100, h: 30 };
    buttons.w -= 100 + 8;
    let github = Rect { x: buttons.x, y: buttons.y, w: 150, h: 30 };
    let notes_width = viewport.w - if notes_content_height > viewport.h { scroll_bar } else { 0 };
    ReleaseNotesLayout { title, viewport, github, close, update, notes_width }
}

/// One run of the notes text as `NotesText` paints it: a heading (level 1/2 accent, deeper primary),
/// a bullet (six spaces per level, then the bullet), body text, or a blank line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRun {
    pub text: String,
    /// the run's style role: "title+3", "title+1", "body+1" for headings, else "body" / "small"
    pub style: &'static str,
    /// heading levels 1-2 take the accent, the rest the primary text colour
    pub accent: bool,
}

pub fn note_runs(model: &ReleaseNotesModel) -> Vec<NoteRun> {
    use update_check::NoteKind;
    if model.lines.is_empty() {
        return vec![NoteRun { text: "This release has no notes.".into(), style: "body", accent: false }];
    }
    model
        .lines
        .iter()
        .map(|l| match l.kind {
            NoteKind::Heading => NoteRun {
                text: format!("{}\n", l.text),
                style: if l.level <= 1 {
                    "title+3"
                } else if l.level == 2 {
                    "title+1"
                } else {
                    "body+1"
                },
                accent: l.level <= 2,
            },
            NoteKind::Bullet => NoteRun { text: format!("{}•  {}\n", "      ".repeat(l.level.max(0) as usize), l.text), style: "body", accent: false },
            NoteKind::Text => NoteRun { text: format!("{}\n", l.text), style: "body", accent: false },
            NoteKind::Blank => NoteRun { text: "\n".into(), style: "small", accent: false },
        })
        .collect()
}

/// The notes text's layout cache: relaid out only when the width changes (`fitWidth`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotesTextLayout {
    pub margin: i32,
    pub laid_out_width: i32,
    pub height: i32,
}

impl NotesTextLayout {
    pub const MARGIN: i32 = 12;

    pub fn new() -> Self {
        NotesTextLayout { margin: Self::MARGIN, laid_out_width: -1, height: 0 }
    }

    /// The width the text lays out at: at least 100, minus the margins.
    pub fn text_width(width: i32) -> i32 {
        (width - 2 * Self::MARGIN).max(100)
    }

    /// Recompute the height at `width` (the host measures each run); true when it relaid out.
    pub fn fit_width(&mut self, width: i32, model: &ReleaseNotesModel, measure_run: impl Fn(&NoteRun, i32) -> i32) -> bool {
        if width == self.laid_out_width {
            return false;
        }
        self.laid_out_width = width;
        let w = Self::text_width(width);
        self.height = note_runs(model).iter().map(|r| measure_run(r, w)).sum::<i32>() + 2 * Self::MARGIN;
        true
    }
}

/// What a click in the release-notes window asks the host to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReleaseNotesAction {
    OpenUrl(String),
    /// Close exits the modal with 0 (the window is deleted when dismissed).
    Close,
    /// Update starts the update and closes.
    StartUpdateAndClose,
}

/// The release-notes window's state and clicks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotesWidget {
    pub model: ReleaseNotesModel,
    pub scroll_y: i32,
}

impl ReleaseNotesWidget {
    pub fn new(model: ReleaseNotesModel) -> Self {
        ReleaseNotesWidget { model, scroll_y: 0 }
    }

    /// Clamps the scroll offset to `content_height` inside `viewport_height`.
    pub fn scroll_to(&mut self, y: i32, content_height: i32, viewport_height: i32) -> i32 {
        self.scroll_y = y.clamp(0, (content_height - viewport_height).max(0));
        self.scroll_y
    }

    pub fn click_github(&self) -> ReleaseNotesAction {
        ReleaseNotesAction::OpenUrl(self.model.page.clone())
    }

    pub fn click_close(&self) -> ReleaseNotesAction {
        ReleaseNotesAction::Close
    }

    /// The Update button exists only while an update is offered; clicking it starts and closes.
    pub fn click_update(&self) -> Option<ReleaseNotesAction> {
        self.model.update_visible.then_some(ReleaseNotesAction::StartUpdateAndClose)
    }
}

/// The notes window's construction (`showReleaseNotes`'s launch options).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotesWindowSpec {
    pub dialog_title: String,
    pub content_width: i32,
    pub content_height: i32,
    pub use_native_title_bar: bool,
    pub resizable: bool,
    pub escape_key_triggers_close: bool,
    pub min_width: i32,
    pub min_height: i32,
    pub max_width: i32,
    pub max_height: i32,
    pub keep_above_main_window: bool,
}

pub fn release_notes_window(version: &str) -> ReleaseNotesWindowSpec {
    ReleaseNotesWindowSpec {
        dialog_title: format!("What's new in LYNX SHARE {version}"),
        content_width: 680,
        content_height: 540,
        use_native_title_bar: true,
        resizable: true,
        escape_key_triggers_close: true,
        min_width: 420,
        min_height: 320,
        max_width: 1600,
        max_height: 1400,
        keep_above_main_window: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn release(v: &str) -> Release {
        Release { version: update_check::parse_version(v), body: "notes".into(), ..Release::default() }
    }

    fn state(phase: Phase, release: Option<Release>) -> ControllerState {
        ControllerState { phase, release, ..ControllerState::default() }
    }

    #[test]
    fn the_check_sets_available_only_when_not_skipped() {
        let mut releases = vec![release("v0.1.23-alpha"), release("v0.1.22-alpha")];
        releases[0].draft = true; // the draft is never offered
        let running = update_check::parse_version("0.1.20");
        let mut settings = Settings::new();
        let mut c = state(Phase::Idle, None);
        // automatic: the phase stays idle while it fetches, the bar hidden
        assert_eq!(apply(&mut c, UpdateEvent::CheckNow { manual: false, busy: false }, Method::RunInstaller, &mut settings), [UpdateCommand::FetchReleaseList]);
        assert_eq!(c.phase, Phase::Idle);
        // its answer: 0.1.22 is newer than 0.1.20
        apply(&mut c, UpdateEvent::CheckDone { releases: releases.clone(), failure: None, running: running.clone(), fetched: false, fixture: false, now_ms: 5 }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Available);
        assert_eq!(c.release.as_ref().unwrap().version.text(), "0.1.22-alpha");
        // a manual check shows the checking phase
        let mut c = state(Phase::Idle, None);
        apply(&mut c, UpdateEvent::CheckNow { manual: true, busy: false }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Checking);
        // while one runs, nothing starts
        assert!(apply(&mut c, UpdateEvent::CheckNow { manual: true, busy: true }, Method::RunInstaller, &mut settings).is_empty());
        // skipped: nothing shows automatically, a manual check does
        settings.skipped = "0.1.22-alpha".into();
        let mut c = state(Phase::Idle, None);
        apply(&mut c, UpdateEvent::CheckDone { releases: releases.clone(), failure: None, running: running.clone(), fetched: false, fixture: false, now_ms: 5 }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Idle);
        c.manual = true;
        apply(&mut c, UpdateEvent::CheckDone { releases: releases.clone(), failure: None, running: running.clone(), fetched: false, fixture: false, now_ms: 5 }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Available);
        // up to date: a manual check says so, an automatic one says nothing
        let mut c = state(Phase::Idle, None);
        c.manual = true;
        let out = apply(&mut c, UpdateEvent::CheckDone { releases: releases.clone(), failure: None, running: update_check::parse_version("0.1.22"), fetched: false, fixture: false, now_ms: 5 }, Method::RunInstaller, &mut settings);
        assert!(matches!(&out[0], UpdateCommand::ShowMessage { text, .. } if text.contains("up to date")));
        // a failure: a warning only for a manual check
        let mut c = state(Phase::Idle, None);
        assert!(apply(&mut c, UpdateEvent::CheckDone { releases: vec![], failure: Some("no connection".into()), running: running.clone(), fetched: false, fixture: false, now_ms: 5 }, Method::RunInstaller, &mut settings).is_empty());
        c.manual = true;
        let out = apply(&mut c, UpdateEvent::CheckDone { releases: vec![], failure: Some("no connection".into()), running, fetched: false, fixture: false, now_ms: 5 }, Method::RunInstaller, &mut settings);
        assert!(matches!(&out[0], UpdateCommand::ShowMessage { kind: MessageKind::Warning, text, .. } if text.contains("no connection")));
        // a fetched list updates the cache and the check time
        let mut c = state(Phase::Idle, None);
        let mut s = Settings::new();
        let out = apply(&mut c, UpdateEvent::CheckDone { releases: releases.clone(), failure: None, running: update_check::parse_version("0.1.20"), fetched: true, fixture: false, now_ms: 99 }, Method::RunInstaller, &mut s);
        assert!(out.contains(&UpdateCommand::WriteCache) && out.contains(&UpdateCommand::PersistSettings));
        assert_eq!(s.last_check_ms, 99);
    }

    #[test]
    fn the_download_leads_to_ready_saved_or_back() {
        let mut settings = Settings::new();
        // installer: ready, then run it
        let mut c = state(Phase::Available, Some(release("v0.1.23-alpha")));
        assert_eq!(apply(&mut c, UpdateEvent::DownloadStarted, Method::RunInstaller, &mut settings), []);
        assert_eq!(c.phase, Phase::Downloading);
        let out = apply(&mut c, UpdateEvent::DownloadDone { ok: true, cancelled: false, failure: String::new() }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Ready);
        assert_eq!(out, [UpdateCommand::SaveProjectThenRunInstaller]);
        // zip / dmg: saved and revealed
        let mut c = state(Phase::Downloading, Some(release("v0.1.23-alpha")));
        c.result = Some("/home/u/Downloads/LYNX.zip".into());
        let out = apply(&mut c, UpdateEvent::DownloadDone { ok: true, cancelled: false, failure: String::new() }, Method::DownloadAndReveal, &mut settings);
        assert_eq!(c.phase, Phase::Saved);
        assert_eq!(out, [UpdateCommand::Reveal("/home/u/Downloads".into())]);
        // failed: the reason on the bar
        let mut c = state(Phase::Downloading, Some(release("v0.1.23-alpha")));
        apply(&mut c, UpdateEvent::DownloadDone { ok: false, cancelled: false, failure: "checksum".into() }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Failed);
        assert_eq!(c.error, "checksum");
        // cancelled: back to the offer, or idle after going back
        let mut c = state(Phase::Downloading, Some(release("v0.1.23-alpha")));
        apply(&mut c, UpdateEvent::DownloadDone { ok: false, cancelled: true, failure: "x".into() }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Available);
        let mut c = state(Phase::Downloading, Some(release("v0.1.23-alpha")));
        c.rolling_back = true;
        apply(&mut c, UpdateEvent::DownloadDone { ok: false, cancelled: true, failure: "x".into() }, Method::RunInstaller, &mut settings);
        assert_eq!(c.phase, Phase::Idle);
    }

    #[test]
    fn starting_an_update_follows_the_method() {
        let running = update_check::parse_version("0.1.20");
        let mut settings = Settings::new();
        let mut c = state(Phase::Available, Some(release("v0.1.23-alpha")));
        assert_eq!(start_update(&mut c, Method::RunInstaller, false, false, &running, &mut settings), [UpdateCommand::Download]);
        assert_eq!(start_update(&mut c, Method::DownloadAndReveal, false, false, &running, &mut settings), [UpdateCommand::Download]);
        // the AppImage uses the tool when it is there, the download when going back
        let mut c = state(Phase::Available, Some(release("v0.1.23-alpha")));
        assert_eq!(start_update(&mut c, Method::AppImageUpdate, false, true, &running, &mut settings), [UpdateCommand::RunAppImageTool]);
        assert_eq!(c.phase, Phase::Working);
        c.rolling_back = true;
        assert_eq!(start_update(&mut c, Method::AppImageUpdate, false, true, &running, &mut settings), [UpdateCommand::Download]);
        // the tarball opens the page and records the switch
        let mut c = state(Phase::Available, Some(release("v0.1.23-alpha")));
        let out = start_update(&mut c, Method::OpenPage, false, false, &running, &mut settings);
        assert_eq!(out, [UpdateCommand::OpenReleasePage, UpdateCommand::PersistSettings]);
        assert_eq!(settings.previous, "0.1.20");
        // offline: a message, nothing starts
        let out = start_update(&mut c, Method::RunInstaller, true, false, &running, &mut settings);
        assert!(matches!(&out[0], UpdateCommand::ShowMessage { kind: MessageKind::Info, .. }));
        assert!(start_update(&mut c, Method::None, false, false, &running, &mut settings).is_empty());
    }

    #[test]
    fn going_back_offers_the_previous_version() {
        let running = update_check::parse_version("0.1.29");
        let mut settings = Settings::new();
        assert_eq!(previous_version(true, &running, &settings, &[]), "");
        assert_eq!(previous_version(false, &running, &settings, &[]), "");
        // the recorded previous one, when it is older than the running version
        settings.previous = "0.1.28".into();
        assert_eq!(previous_version(true, &running, &settings, &[]), "0.1.28");
        // equal or newer: the release list's rollback rule decides
        let releases = vec![
            release("v0.1.27-alpha"),
            release("v0.1.28-alpha"),
            release("v0.1.28.1-alpha"),
            release("v0.1.29-alpha"),
        ];
        settings.previous = "0.1.29".into();
        assert_eq!(previous_version(true, &running, &settings, &releases), "0.1.28.1-alpha");
        settings.previous = String::new();
        assert_eq!(previous_version(true, &running, &settings, &releases), "0.1.28.1-alpha");
        // nothing older than the running version
        assert_eq!(previous_version(true, &update_check::parse_version("0.1.27"), &Settings::new(), &releases), "");
    }

    #[test]
    fn the_bar_says_what_each_phase_does() {
        let mut c = state(Phase::Available, Some(release("v0.1.22-alpha")));
        let d = bar_data(&c, Method::RunInstaller);
        assert!(d.visible);
        assert_eq!(d.text, "LYNX SHARE 0.1.22-alpha is available");
        assert_eq!(d.notes.as_deref(), Some("What's new"));
        assert_eq!(d.update.as_deref(), Some("Update"));
        assert_eq!(d.close, Some(CloseKind::SkipThisVersion));
        assert_eq!(d.progress_tenths, -1);
        // the tarball's button downloads
        assert_eq!(bar_data(&c, Method::OpenPage).update.as_deref(), Some("Download..."));

        c.phase = Phase::Downloading;
        c.progress = 0.42;
        let d = bar_data(&c, Method::RunInstaller);
        assert_eq!(d.text, "Downloading LYNX SHARE 0.1.22-alpha... 42%");
        assert_eq!(d.progress_tenths, 42);
        assert_eq!(d.other.as_deref(), Some("Cancel"));
        assert_eq!(d.close, None);
        c.rolling_back = true;
        assert_eq!(bar_data(&c, Method::RunInstaller).text, "Going back to LYNX SHARE 0.1.22-alpha: downloading... 42%");
        c.progress = -1.0;
        assert_eq!(bar_data(&c, Method::RunInstaller).text, "Going back to LYNX SHARE 0.1.22-alpha: downloading...");
        c.rolling_back = false;

        c.phase = Phase::Working;
        assert_eq!(bar_data(&c, Method::AppImageUpdate).text, "Updating the AppImage to LYNX SHARE 0.1.22-alpha...");

        c.phase = Phase::Ready;
        let d = bar_data(&c, Method::RunInstaller);
        assert_eq!(d.text, "LYNX SHARE 0.1.22-alpha is downloaded and ready to install");
        assert_eq!(d.update.as_deref(), Some("Install and restart"));
        assert_eq!(d.notes.as_deref(), Some("What's new"));
        assert_eq!(bar_data(&c, Method::DownloadAndReveal).update.as_deref(), Some("Restart now"));

        c.phase = Phase::Saved;
        c.result = Some("/d/LYNX-0.1.22-alpha-windows-x64.zip".into());
        let d = bar_data(&c, Method::DownloadAndReveal);
        assert_eq!(d.text, "LYNX SHARE 0.1.22-alpha was saved to /d");
        assert_eq!(d.other.as_deref(), Some("Show in folder"));

        c.phase = Phase::Failed;
        c.error = "no connection".into();
        let d = bar_data(&c, Method::RunInstaller);
        assert_eq!(d.text, "The update failed: no connection");
        assert_eq!(d.update.as_deref(), Some("Try again"));
        assert_eq!(d.other.as_deref(), Some("Open the release page"));

        c.phase = Phase::Updated;
        let d = bar_data(&c, Method::RunInstaller);
        assert_eq!(d.text, "LYNX SHARE was updated to 0.1.22-alpha");
        assert_eq!(d.notes.as_deref(), Some("What's new"));
        assert_eq!(d.other, None);
        c.old_copy = Some("/a/old.AppImage".into());
        assert_eq!(bar_data(&c, Method::RunInstaller).other.as_deref(), Some("Delete the old copy..."));
        c.rolling_back = true;
        let d = bar_data(&c, Method::RunInstaller);
        assert!(d.text.starts_with("LYNX SHARE went back to"));
        assert_eq!(d.notes, None);

        c.phase = Phase::Checking;
        assert!(!bar_data(&c, Method::RunInstaller).visible);
        c.phase = Phase::Available;
        c.hidden = true;
        assert!(!bar_data(&c, Method::RunInstaller).visible);
    }

    #[test]
    fn the_update_result_updates_the_settings_and_the_bar() {
        let mut settings = Settings::new();
        let mut c = state(Phase::Idle, None);
        let out = apply(
            &mut c,
            UpdateEvent::UpdateResult {
                ok: true,
                detail: String::new(),
                version: update_check::parse_version("0.1.23-alpha"),
                from: update_check::parse_version("0.1.22"),
                went_back: false,
                notes: "what changed".into(),
            },
            Method::RunInstaller,
            &mut settings,
        );
        assert_eq!(c.phase, Phase::Updated);
        assert_eq!(settings.previous, "0.1.22");
        assert_eq!(out, [UpdateCommand::PersistSettings]);
        assert_eq!(c.release.as_ref().unwrap().body, "what changed");
        // going back skips the version left
        let out = apply(
            &mut c,
            UpdateEvent::UpdateResult {
                ok: true,
                detail: String::new(),
                version: update_check::parse_version("0.1.21-alpha"),
                from: update_check::parse_version("0.1.23"),
                went_back: true,
                notes: String::new(),
            },
            Method::RunInstaller,
            &mut settings,
        );
        assert_eq!(settings.skipped, "0.1.23");
        assert!(settings.previous.is_empty());
        assert!(c.rolling_back);
        assert_eq!(out, [UpdateCommand::PersistSettings]);
        // a failure is a warning
        let out = apply(
            &mut c,
            UpdateEvent::UpdateResult { ok: false, detail: "installer exit code 5".into(), version: Version::default(), from: Version::default(), went_back: false, notes: String::new() },
            Method::RunInstaller,
            &mut settings,
        );
        assert!(matches!(&out[0], UpdateCommand::ShowMessage { kind: MessageKind::Warning, text, .. } if text.contains("installer exit code 5")));
    }

    #[test]
    fn the_appimage_note_shows_keeps_or_drops() {
        let note = AppImageNote { version: "0.1.34-beta".into(), from: "0.1.33".into(), old_copy: "/a/old.AppImage".into(), rollback: false };
        let cache = vec![release("v0.1.34-beta")];
        let mut settings = Settings::new();
        let mut c = state(Phase::Idle, None);
        apply(
            &mut c,
            UpdateEvent::AppImageResult { note: note.clone(), cache: cache.clone(), running: update_check::parse_version("0.1.34"), old_copy_exists: true, running_is_appimage: true },
            Method::AppImageUpdate,
            &mut settings,
        );
        assert_eq!(c.phase, Phase::Updated);
        assert_eq!(c.old_copy.as_deref(), Some("/a/old.AppImage"));
        assert_eq!(c.release.as_ref().unwrap().version.text(), "0.1.34-beta");
        // the old copy runs: the note is kept (nothing shows)
        let mut c = state(Phase::Idle, None);
        apply(
            &mut c,
            UpdateEvent::AppImageResult { note: note.clone(), cache: cache.clone(), running: update_check::parse_version("0.1.33"), old_copy_exists: true, running_is_appimage: true },
            Method::AppImageUpdate,
            &mut settings,
        );
        assert_eq!(c.phase, Phase::Idle);
        // the old copy is gone: no delete button
        let mut c = state(Phase::Idle, None);
        apply(
            &mut c,
            UpdateEvent::AppImageResult { note, cache, running: update_check::parse_version("0.1.34"), old_copy_exists: false, running_is_appimage: true },
            Method::AppImageUpdate,
            &mut settings,
        );
        assert_eq!(c.old_copy, None);
    }

    #[test]
    fn apply_helper_arguments_are_read_after_the_flag() {
        let args: Vec<String> = ["LYNX-updater.exe", "--apply-update", "/u/setup.exe", "/u", "123", "/p/song.flp"].iter().map(|s| s.to_string()).collect();
        assert_eq!(
            apply_helper_args(&args),
            Some(ApplyArgs { setup: "/u/setup.exe".into(), folder: "/u".into(), pid: 123, project: "/p/song.flp".into() })
        );
        let short: Vec<String> = ["--apply-update", "s", "f"].iter().map(|s| s.to_string()).collect();
        assert_eq!(apply_helper_args(&short), Some(ApplyArgs { setup: "s".into(), folder: "f".into(), pid: 0, project: String::new() }));
        assert_eq!(apply_helper_args(&["other".to_string()]), None);
        assert!(is_absolute("/a"));
        assert!(is_absolute("C:\\a"));
        assert!(is_absolute("c:/a"));
        assert!(!is_absolute("a/b"));
        assert!(!is_absolute(""));
    }

    #[derive(Default)]
    struct Fake {
        files: BTreeMap<String, String>,
        dirs: BTreeMap<String, Vec<String>>,
        written: Vec<(String, String)>,
        started: Vec<(String, Vec<String>)>,
        installer_exit: Option<InstallerExit>,
        wait: Option<WaitResult>,
        can_replace: bool,
        locked_checks: i32,
    }

    impl InstallerHost for Fake {
        fn read_text(&mut self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn exists_file(&mut self, path: &str) -> bool {
            self.files.contains_key(path)
        }
        fn exists(&mut self, path: &str) -> bool {
            self.files.contains_key(path) || self.dirs.contains_key(path)
        }
        fn is_dir(&mut self, path: &str) -> bool {
            self.dirs.contains_key(path)
        }
        fn write_text(&mut self, path: &str, text: &str) -> bool {
            self.written.push((path.to_string(), text.to_string()));
            self.files.insert(path.to_string(), text.to_string());
            true
        }
        fn delete_entry(&mut self, path: &str) -> bool {
            if self.files.remove(path).is_some() {
                return true;
            }
            self.dirs.remove(path).is_some()
        }
        fn delete_file(&mut self, path: &str) -> bool {
            self.files.remove(path).is_some()
        }
        fn list_files(&mut self, folder: &str, extensions: &[&str]) -> Vec<String> {
            self.files
                .keys()
                .filter(|p| p.starts_with(folder) && extensions.iter().any(|e| p.ends_with(&format!(".{e}"))))
                .cloned()
                .collect()
        }
        fn start_process(&mut self, program: &str, args: &[String]) -> bool {
            self.started.push((program.to_string(), args.to_vec()));
            true
        }
        fn wait_for_process(&mut self, _pid: u32, _timeout_ms: u64) -> WaitResult {
            self.wait.unwrap_or(WaitResult::Exited)
        }
        fn can_replace(&mut self, _path: &str) -> bool {
            self.locked_checks += 1;
            self.can_replace
        }
        fn run_installer(&mut self, _setup: &str, _folder: &str) -> InstallerExit {
            self.installer_exit.unwrap_or(InstallerExit::Ok)
        }
        fn sleep_ms(&mut self, _ms: u64) {}
        fn reveal(&mut self, _path: &str) {}
        fn open_url(&mut self, _url: &str) {}
    }

    fn helper_args() -> Vec<String> {
        ["--apply-update", "/u/setup.exe", "/u", "0"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_helper_installs_cleans_and_restarts() {
        let mut host = Fake { can_replace: true, ..Default::default() };
        host.files.insert("/u/setup.exe".into(), String::new());
        host.dirs.insert("/u".into(), Vec::new());
        host.files.insert("/u/LYNX.exe".into(), String::new());
        // the note says 0.1.29 installed: licenses and installed-files.txt are newer
        host.files.insert("/u/installing.txt".into(), "version=0.1.29-alpha\n".into());
        host.dirs.insert("/u/licenses".into(), Vec::new());
        host.files.insert("/u/installed-files.txt".into(), String::new());
        let out = run_apply_helper(&mut host, &helper_args());
        let HelperOutcome::Done { ok, detail, removed, restarted } = out else { panic!("not the helper") };
        assert!(ok && detail.is_empty() && restarted);
        assert_eq!(removed, ["licenses", "installed-files.txt"]);
        assert_eq!(host.started[0].0, "/u/LYNX.exe");
        let (result_path, result) = host.written.first().unwrap();
        assert_eq!(result_path, "/u/result.txt");
        assert_eq!(result, "result=ok\ndetail=\n");
    }

    #[test]
    fn a_missing_installer_or_folder_is_reported() {
        let mut host = Fake { can_replace: true, ..Default::default() };
        host.dirs.insert("/u".into(), Vec::new());
        host.files.insert("/u/LYNX.exe".into(), String::new());
        let out = run_apply_helper(&mut host, &helper_args());
        let HelperOutcome::Done { ok, detail, restarted, .. } = out else { panic!() };
        assert!(!ok && detail == "missing /u/setup.exe" && restarted);
        assert_eq!(host.written[0].1, "result=failed\ndetail=missing /u/setup.exe\n");
    }

    #[test]
    fn a_wait_timeout_and_an_installer_failure_are_reported() {
        let mut host = Fake { can_replace: true, wait: Some(WaitResult::TimedOut), ..Default::default() };
        host.files.insert("/u/setup.exe".into(), String::new());
        host.dirs.insert("/u".into(), Vec::new());
        let args: Vec<String> = ["--apply-update", "/u/setup.exe", "/u", "7"].iter().map(|s| s.to_string()).collect();
        let out = run_apply_helper(&mut host, &args);
        assert!(matches!(out, HelperOutcome::Done { ok: false, ref detail, .. } if detail == "LYNX SHARE did not close"));
        // a locked exe is retried, then the installer's error code is kept
        let mut host = Fake { can_replace: false, installer_exit: Some(InstallerExit::Code(3)), ..Default::default() };
        host.files.insert("/u/setup.exe".into(), String::new());
        host.dirs.insert("/u".into(), Vec::new());
        host.files.insert("/u/LYNX.exe".into(), String::new());
        let out = run_apply_helper(&mut host, &helper_args());
        assert!(matches!(out, HelperOutcome::Done { ok: false, ref detail, .. } if detail == "installer exit code 3"));
        assert_eq!(host.locked_checks, 150);
        // a timeout of the installer
        let mut host = Fake { can_replace: true, installer_exit: Some(InstallerExit::Timeout), ..Default::default() };
        host.files.insert("/u/setup.exe".into(), String::new());
        host.dirs.insert("/u".into(), Vec::new());
        let out = run_apply_helper(&mut host, &helper_args());
        assert!(matches!(out, HelperOutcome::Done { ok: false, ref detail, .. } if detail == "the installer did not finish"));
        // no --apply-update: not the helper
        assert_eq!(run_apply_helper(&mut host, &["x".to_string()]), HelperOutcome::NotApplyHelper);
    }

    #[test]
    fn leftovers_are_only_removed_with_a_note_and_a_folder() {
        let mut host = Fake::default();
        assert!(remove_newer_leftovers(&mut host, "/u", "/u/installing.txt").is_empty());
        host.dirs.insert("/u".into(), Vec::new());
        assert!(remove_newer_leftovers(&mut host, "/u", "/u/installing.txt").is_empty()); // no note
        host.files.insert("/u/installing.txt".into(), "version=0.1.29\n".into());
        host.dirs.insert("/u/licenses".into(), Vec::new());
        assert_eq!(remove_newer_leftovers(&mut host, "/u", "/u/installing.txt"), ["licenses"]);
        // an entry that isn't there is not named
        assert!(remove_newer_leftovers(&mut host, "/u", "/u/installing.txt").is_empty());
    }

    #[test]
    fn after_start_reads_the_result_and_cleans_the_folder() {
        let mut host = Fake::default();
        host.files.insert("/tmp/LYNX-update/result.txt".into(), "result=ok\ndetail=\nversion=0.1.23-alpha\n".into());
        host.files.insert("/tmp/LYNX-update/installing.txt".into(), "from=0.1.22\nrollback=0\nversion=0.1.23-alpha\n".into());
        host.files.insert("/tmp/LYNX-update/installing-notes.md".into(), "the notes".into());
        host.files.insert("/tmp/LYNX-update/LYNX-updater.exe".into(), String::new());
        let settings = Settings::new();
        let out = after_start(&mut host, "/tmp/LYNX-update", &[release("v0.1.23-alpha")], &update_check::parse_version("0.1.22"), &settings);
        assert_eq!(out.phase, Phase::Updated);
        assert_eq!(out.release.as_ref().unwrap().version.text(), "0.1.23-alpha");
        assert_eq!(out.settings.unwrap().previous, "0.1.22");
        assert!(!host.files.contains_key("/tmp/LYNX-update/result.txt"));
        assert!(!host.files.contains_key("/tmp/LYNX-update/installing.txt"));
        assert!(!host.files.contains_key("/tmp/LYNX-update/installing-notes.md"));
        assert!(!host.files.contains_key("/tmp/LYNX-update/LYNX-updater.exe"));
        assert!(out.delete_helper_later);
        // a failure: a warning, the folder still cleaned
        let mut host = Fake::default();
        host.files.insert("/tmp/LYNX-update/result.txt".into(), "result=failed\ndetail=installer exit code 4\n".into());
        let out = after_start(&mut host, "/tmp/LYNX-update", &[], &update_check::parse_version("0.1.22"), &settings);
        assert_eq!(out.phase, Phase::Idle);
        let (kind, _, text) = out.message.unwrap();
        assert_eq!(kind, MessageKind::Warning);
        assert!(text.contains("installer exit code 4"));
        // no result: nothing to say
        let mut host = Fake::default();
        let out = after_start(&mut host, "/tmp/LYNX-update", &[], &update_check::parse_version("0.1.22"), &settings);
        assert_eq!(out.phase, Phase::Idle);
        assert!(out.message.is_none() && out.settings.is_none());
    }

    // --- downloading and checking ---------------------------------------------------------------

    #[derive(Default)]
    struct FakeNet {
        sums: String,
        files: BTreeMap<String, String>,
        download_result: Option<DownloadResult>,
        downloaded: Vec<DownloadRequest>,
        hashes: BTreeMap<String, String>,
        moved: Vec<(String, String)>,
        deleted: Vec<String>,
        progress: Vec<f32>,
    }

    impl DownloadHost for FakeNet {
        fn fetch_text(&mut self, _url: &str, _quick: bool) -> Result<String, String> {
            if self.sums.is_empty() { Err("no connection".into()) } else { Ok(self.sums.clone()) }
        }
        fn download(&mut self, request: &DownloadRequest, progress: &mut dyn FnMut(f32)) -> DownloadResult {
            self.downloaded.push(request.clone());
            for p in &self.progress {
                progress(*p);
            }
            match &self.download_result {
                Some(r) => r.clone(),
                None => DownloadResult::Ok,
            }
        }
        fn exists_file(&mut self, path: &str) -> bool {
            self.files.contains_key(path)
        }
        fn delete_file(&mut self, path: &str) -> bool {
            self.deleted.push(path.to_string());
            self.files.remove(path).is_some()
        }
        fn move_file(&mut self, from: &str, to: &str) -> bool {
            self.moved.push((from.to_string(), to.to_string()));
            if let Some(v) = self.files.remove(from) {
                self.files.insert(to.to_string(), v);
                true
            } else {
                false
            }
        }
        fn sha256_file(&mut self, path: &str) -> Option<String> {
            self.hashes.get(path).cloned()
        }
    }

    #[test]
    fn the_download_is_checked_before_it_replaces_the_file() {
        let good = "a".repeat(64);
        let mut host = FakeNet { sums: format!("{good}  LYNX-setup.exe\n"), ..Default::default() };
        host.files.insert("/u/setup.exe.part".into(), "bytes".into());
        host.hashes.insert("/u/setup.exe.part".into(), good.to_uppercase());
        host.files.insert("/u/setup.exe".into(), "old".into());
        let receipt = fetch_verified(&mut host, "LYNX-setup.exe", "https://d/setup.exe", 100, Some("https://d/SHA256SUMS.txt"), "/u/setup.exe").unwrap();
        assert_eq!(receipt.path, "/u/setup.exe");
        assert_eq!(receipt.sha256, good.to_uppercase());
        // the part was downloaded with its expected size, the old file deleted, the part moved over it
        assert_eq!(host.downloaded[0].dest, "/u/setup.exe.part");
        assert_eq!(host.downloaded[0].expected, 100);
        assert!(!host.downloaded[0].quick);
        assert_eq!(host.deleted, ["/u/setup.exe"]);
        assert_eq!(host.moved, [("/u/setup.exe.part".to_string(), "/u/setup.exe".to_string())]);
    }

    #[test]
    fn a_bad_download_is_deleted_and_says_why() {
        let good = "a".repeat(64);
        // no SHA256SUMS.txt at all
        let mut host = FakeNet::default();
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, None, "/d").unwrap_err(), "the release has no checksums (SHA256SUMS.txt)");
        // the sums can't be fetched
        host.sums = String::new();
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), "no connection");
        // the file is not listed
        let mut host = FakeNet { sums: "b".repeat(64) + "  other\n", ..Default::default() };
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), "SHA256SUMS.txt has no line for x");
        // the download fails
        let mut host = FakeNet { sums: format!("{good}  x\n"), download_result: Some(DownloadResult::Failed("HTTP 404".into())), ..Default::default() };
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), "HTTP 404");
        // cancelled
        let mut host = FakeNet { sums: format!("{good}  x\n"), download_result: Some(DownloadResult::Cancelled), ..Default::default() };
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), CANCELLED_MARKER);
        // the checksum does not match: the part goes
        let mut host = FakeNet { sums: format!("{good}  x\n"), ..Default::default() };
        host.hashes.insert("/d.part".into(), "b".repeat(64));
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), "the download is damaged (its checksum does not match)");
        assert_eq!(host.deleted, ["/d.part"]);
        // the hash can't be read
        let mut host = FakeNet { sums: format!("{good}  x\n"), ..Default::default() };
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), "can't read /d.part");
        // the move fails
        let mut host = FakeNet { sums: format!("{good}  x\n"), ..Default::default() };
        host.hashes.insert("/d.part".into(), good);
        assert_eq!(fetch_verified(&mut host, "x", "u", 1, Some("s"), "/d").unwrap_err(), "can't write /d");
    }

    #[test]
    fn progress_is_a_fraction_or_unknown() {
        assert_eq!(download_progress(50, 100), 0.5);
        assert_eq!(download_progress(150, 100), 1.0);
        assert_eq!(download_progress(-5, 100), 0.0);
        assert_eq!(download_progress(5, 0), -1.0);
    }

    // --- installing ------------------------------------------------------------------------------

    fn install_input() -> InstallInput {
        InstallInput {
            setup: "/tmp/LYNX-update/setup.exe".into(),
            folder: "/opt/LYNX".into(),
            exe: "/opt/LYNX/LYNX.exe".into(),
            update_folder: "/tmp/LYNX-update".into(),
            pid: 42,
            project: Some("/p/song.flp".into()),
            release_version: update_check::parse_version("0.1.23-alpha"),
            running: update_check::parse_version("0.1.22"),
            rolling_back: false,
            settings: Settings::new(),
            body: "the notes".into(),
        }
    }

    #[test]
    fn the_installer_plan_writes_the_note_and_restarts() {
        let input = install_input();
        let plan = install_plan(&input, true);
        assert!(plan.error.is_none() && plan.restore_settings.is_none());
        assert_eq!(plan.steps[0], InstallStep::Confirm);
        assert_eq!(plan.steps[1], InstallStep::DeleteFile("/tmp/LYNX-update/LYNX-updater.exe".into()));
        assert_eq!(plan.steps[2], InstallStep::CopyFile { from: "/opt/LYNX/LYNX.exe".into(), to: "/tmp/LYNX-update/LYNX-updater.exe".into() });
        assert!(plan.steps.contains(&InstallStep::WriteFile { path: "/tmp/LYNX-update/installing-notes.md".into(), text: "the notes".into() }));
        // version last, as 0.1.27 reads it
        let note = plan
            .steps
            .iter()
            .find_map(|s| match s {
                InstallStep::WriteFile { path, text } if path.ends_with("installing.txt") => Some(text.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(note, "from=0.1.22\nrollback=0\nversion=0.1.23-alpha\n");
        let args = match plan.steps.iter().find(|s| matches!(s, InstallStep::StartProcess { .. })).unwrap() {
            InstallStep::StartProcess { args, .. } => args.clone(),
            _ => unreachable!(),
        };
        assert_eq!(args, ["/tmp/LYNX-update/LYNX-updater.exe", "--apply-update", "/tmp/LYNX-update/setup.exe", "/opt/LYNX", "42", "/p/song.flp"]);
        assert_eq!(plan.steps.last(), Some(&InstallStep::Quit));
        // no project: no argument
        let mut no_project = install_input();
        no_project.project = None;
        let plan = install_plan(&no_project, true);
        let args = match plan.steps.iter().find(|s| matches!(s, InstallStep::StartProcess { .. })).unwrap() {
            InstallStep::StartProcess { args, .. } => args,
            _ => unreachable!(),
        };
        assert_eq!(args.len(), 5);
    }

    #[test]
    fn a_failed_start_restores_the_skip_when_going_back() {
        let mut input = install_input();
        input.rolling_back = true;
        let plan = install_plan(&input, true);
        // the skip is saved before the installer runs
        let skip_index = plan.steps.iter().position(|s| matches!(s, InstallStep::PersistSettings(_))).unwrap();
        let start_index = plan.steps.iter().position(|s| matches!(s, InstallStep::StartProcess { .. })).unwrap();
        assert!(skip_index < start_index);
        assert!(plan.steps.contains(&InstallStep::PersistSettings("automatic=1\nskipped=0.1.22\n".into())));
        // when it can't start, the old settings come back
        let failed = install_plan(&input, false);
        assert_eq!(failed.error.as_deref(), Some("can't start /tmp/LYNX-update/LYNX-updater.exe"));
        assert_eq!(failed.restore_settings, Some(input.settings.clone()));
        assert!(!failed.steps.contains(&InstallStep::Quit));
        // an update (not going back) has nothing to restore
        let failed = install_plan(&install_input(), false);
        assert_eq!(failed.restore_settings, None);
    }

    #[test]
    fn the_restart_plan_runs_the_program_with_the_project() {
        let plan = restart_plan("/d/LYNX.AppImage", Some("/p/song.flp"), true);
        assert_eq!(
            plan.steps,
            [
                InstallStep::StartProcess { program: "/d/LYNX.AppImage".into(), args: vec!["/d/LYNX.AppImage".into(), "/p/song.flp".into()] },
                InstallStep::Quit
            ]
        );
        assert_eq!(restart_plan("/d/LYNX", None, false).error.as_deref(), Some("can't start /d/LYNX"));
    }

    // --- the AppImage path -----------------------------------------------------------------------

    #[test]
    fn the_bar_widget_refreshes_clicks_and_throttles_progress() {
        let mut w = UpdateBarWidget::default();
        let mut c = state(Phase::Downloading, Some(release("v0.1.22-alpha")));
        c.progress = 0.42;
        assert!(w.refresh(&c, Method::RunInstaller, 1000)); // appears
        assert_eq!(w.data.progress_tenths, 42);
        assert_eq!(w.click(BarButton::Other, Phase::Downloading), Some(BarAction::CancelPressed));
        assert_eq!(w.click(BarButton::Update, Phase::Downloading), None);
        assert_eq!(w.click_close(Phase::Downloading), BarAction::Hide);
        assert!(!w.progress_due(1100)); // 120 ms throttle
        assert!(w.progress_due(1120));
        // available: ✕ skips, Update starts, notes shows
        let c = state(Phase::Available, Some(release("v0.1.22-alpha")));
        assert!(!w.refresh(&c, Method::RunInstaller, 2000));
        assert_eq!(w.click(BarButton::Notes, Phase::Available), Some(BarAction::ShowReleaseNotes));
        assert_eq!(w.click(BarButton::Update, Phase::Available), Some(BarAction::UpdatePressed));
        assert_eq!(w.click_close(Phase::Available), BarAction::SkipThisVersion);
        // ready: Update becomes the ready action; failed: other opens the page
        assert_eq!(w.click(BarButton::Update, Phase::Ready), Some(BarAction::ReadyPressed));
        assert_eq!(w.click(BarButton::Other, Phase::Failed), Some(BarAction::OpenReleasePage));
        assert_eq!(w.click(BarButton::Other, Phase::Saved), Some(BarAction::RevealResult));
        assert_eq!(w.click(BarButton::Other, Phase::Updated), Some(BarAction::AskDeleteOldCopy));
        // idle hides again (visibility change reported once)
        let c = state(Phase::Idle, None);
        assert!(w.refresh(&c, Method::RunInstaller, 3000));
        assert!(!w.refresh(&c, Method::RunInstaller, 3100));
        assert!(progress_post_due(120, 0));
    }

    #[test]
    fn the_snapshot_states_and_the_bar_painting() {
        assert_eq!(bar_snapshot(0, "/dl").phase, Phase::Available);
        let d = bar_snapshot(1, "/dl");
        assert_eq!(d.phase, Phase::Downloading);
        assert_eq!(d.progress, 0.42);
        assert_eq!(bar_snapshot(2, "/dl").phase, Phase::Failed);
        assert_eq!(bar_snapshot(3, "/dl").phase, Phase::Ready);
        let back = bar_snapshot(4, "/dl");
        assert!(back.rolling_back);
        assert_eq!(back.release.unwrap().version.text(), "0.1.27");
        assert_eq!(bar_snapshot(5, "/dl").phase, Phase::Updated);
        let six = bar_snapshot(6, "/dl");
        assert_eq!(six.old_copy.as_deref(), Some("/dl/LYNX-0.1.21-alpha-x86_64.AppImage"));
        let data = bar_data(&bar_snapshot(1, "/dl"), Method::RunInstaller);
        let paint = bar_paint(&data, 800, 30, Some(crate::dialogs::Rect { x: 760, y: 4, w: 26, h: 22 }));
        assert_eq!(paint.accent_strip, crate::dialogs::Rect { x: 0, y: 0, w: 3, h: 30 });
        assert_eq!(paint.bottom_border, crate::dialogs::Rect { x: 0, y: 29, w: 800, h: 1 });
        assert_eq!(paint.progress.unwrap().w, 336); // 800 * 0.42
        assert_eq!(paint.close_cross, [(768, 10, 778, 20), (778, 10, 768, 20)]);
    }

    #[test]
    fn the_release_notes_widget_runs_scroll_and_window() {
        let mut rel = release("v0.1.22-alpha");
        rel.body = "## New\n- one\n  - nested\ntext\n\n### Deep".into();
        let model = release_notes_model(&rel, Phase::Available, Method::RunInstaller);
        let runs = note_runs(&model);
        assert_eq!(runs[0].style, "title+1");
        assert!(runs[0].accent);
        assert_eq!(runs[1].text, "•  one\n");
        assert_eq!(runs[2].text, "      •  nested\n");
        assert_eq!(runs[3].style, "body");
        assert_eq!(runs[4].style, "small");
        assert_eq!(runs[5].style, "body+1");
        assert!(!runs[5].accent);
        // empty body: the one placeholder run
        let empty = release_notes_model(&Release::default(), Phase::Idle, Method::None);
        assert_eq!(note_runs(&empty).len(), 1);
        assert_eq!(note_runs(&empty)[0].text, "This release has no notes.");
        assert!(!empty.update_visible);
        // layout cache: relayout only on width change, text width floored at 100
        let mut layout = NotesTextLayout::new();
        assert!(layout.fit_width(400, &model, |_, _| 10));
        assert_eq!(layout.height, 6 * 10 + 24);
        assert!(!layout.fit_width(400, &model, |_, _| 99));
        assert!(layout.fit_width(401, &model, |_, _| 10));
        assert_eq!(NotesTextLayout::text_width(50), 100);
        // clicks and scrolling
        let mut w = ReleaseNotesWidget::new(model);
        assert_eq!(w.click_update(), Some(ReleaseNotesAction::StartUpdateAndClose));
        assert_eq!(w.click_close(), ReleaseNotesAction::Close);
        assert_eq!(w.scroll_to(9999, 1000, 400), 600);
        assert_eq!(w.scroll_to(-5, 1000, 400), 0);
        // the window construction
        let spec = release_notes_window("0.1.22-alpha");
        assert_eq!(spec.dialog_title, "What's new in LYNX SHARE 0.1.22-alpha");
        assert_eq!((spec.content_width, spec.content_height), (680, 540));
        assert_eq!((spec.min_width, spec.min_height, spec.max_width, spec.max_height), (420, 320, 1600, 1400));
        assert!(spec.use_native_title_bar && spec.resizable && spec.escape_key_triggers_close && spec.keep_above_main_window);
    }

    #[test]
    fn the_appimage_updates_in_place_with_its_tool_else_beside_the_old_one() {
        let current = Some("/a/LYNX.AppImage");
        assert_eq!(appimage_path(current, Some("/bin/appimageupdatetool"), false, false), AppImagePath::Tool);
        // going back always downloads (the tool only knows the newest)
        assert_eq!(appimage_path(current, Some("/bin/tool"), false, true), AppImagePath::BesideOld);
        // a test fixture's URL: no tool
        assert_eq!(appimage_path(current, Some("/bin/tool"), true, false), AppImagePath::BesideOld);
        // no tool, or no AppImage
        assert_eq!(appimage_path(current, None, false, false), AppImagePath::BesideOld);
        assert_eq!(appimage_path(None, None, false, false), AppImagePath::Downloads);
        // the folder: the old one's, or Downloads when it can't be written
        assert_eq!(appimage_folder(Some("/a/LYNX.AppImage"), true, "/dl"), "/a");
        assert_eq!(appimage_folder(Some("/a/LYNX.AppImage"), false, "/dl"), "/dl");
        assert_eq!(appimage_folder(None, true, "/dl"), "/dl");
        // the note: the version now on disk, the one it replaces, the old copy
        let note = appimage_note(
            &update_check::parse_version("0.1.34-alpha"),
            &update_check::parse_version("0.1.33"),
            false,
            true,
            Some("/a/LYNX-0.1.33.AppImage"),
            None,
        );
        assert_eq!(note.version, "0.1.34-alpha");
        assert_eq!(note.from, "0.1.33");
        assert!(!note.rollback);
        assert_eq!(note.old_copy, "/a/LYNX-0.1.33.AppImage.zs-old");
        let note = appimage_note(
            &update_check::parse_version("0.1.32-alpha"),
            &update_check::parse_version("0.1.33"),
            true,
            false,
            Some("/a/LYNX-0.1.33.AppImage"),
            Some("/a/LYNX-0.1.32.AppImage"),
        );
        assert!(note.rollback);
        assert_eq!(note.old_copy, "/a/LYNX-0.1.33.AppImage");
    }
}
