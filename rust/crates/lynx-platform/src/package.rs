//! Port of the portable parts of `src/platform/Package.cpp` (round 165n, the Microsoft Store build): the package
//! identity a test can simulate from the environment and the `--packageinfo` report text.
//!
//! The real identity (GetCurrentPackageFamilyName), the package folder migration and the relaunch through
//! `shell:AppsFolder` are Windows/OS code; the folder rules are in [`crate::store_package`].

/// Whether this process runs from an MSIX package.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PackageState {
    #[default]
    NotPackaged,
    Packaged,
    /// LYNX_SIMULATE_PACKAGE_FAMILY set on a PC without the package (tests)
    Simulated,
}

impl PackageState {
    pub fn is_packaged(self) -> bool {
        self != PackageState::NotPackaged
    }

    pub fn label(self) -> &'static str {
        match self {
            PackageState::NotPackaged => "no",
            PackageState::Packaged => "yes",
            PackageState::Simulated => "simulated",
        }
    }
}

/// The family name LYNX_SIMULATE_PACKAGE_FAMILY gives: trimmed, and only when it names no invalid path character
/// (empty otherwise). The real package family comes from the OS.
pub fn simulated_family(value: Option<&str>) -> String {
    let value = value.unwrap_or("").trim();
    if !value.is_empty() && !value.chars().any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        value.to_owned()
    } else {
        String::new()
    }
}

/// The package family name: the OS's package identity on Windows, else LYNX_SIMULATE_PACKAGE_FAMILY.
pub fn package_family_name() -> Option<String> {
    #[cfg(windows)]
    if let Some(family) = windows_identity::query(b"GetCurrentPackageFamilyName\0") {
        return Some(family);
    }
    let simulated = simulated_family(std::env::var("LYNX_SIMULATE_PACKAGE_FAMILY").ok().as_deref());
    (!simulated.is_empty()).then_some(simulated)
}

/// The full package name (with version and architecture): the OS's, and none when simulated.
pub fn package_full_name() -> Option<String> {
    #[cfg(windows)]
    {
        return windows_identity::query(b"GetCurrentPackageFullName\0");
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// This process runs from an MSIX package (real or simulated).
pub fn running_packaged() -> bool {
    package_family_name().is_some()
}

/// Starts LYNX again (after a language change): through the package when packaged, else this executable. False when it
/// could not be started.
pub fn relaunch_app() -> bool {
    #[cfg(windows)]
    {
        if running_packaged() && windows_identity::query(b"GetCurrentPackageFamilyName\0").is_some() {
            return windows_identity::shell_execute(&crate::store_package::apps_folder_target(
                &windows_identity::query(b"GetCurrentPackageFamilyName\0").unwrap_or_default(),
            ));
        }
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    std::process::Command::new(exe).spawn().is_ok()
}

/// The values `packageReport()` prints.
#[derive(Clone, Debug, Default)]
pub struct PackageReport<'a> {
    pub state: PackageState,
    pub family: &'a str,
    pub full_name: &'a str,
    pub exe: &'a str,
    pub settings: &'a str,
    pub cache: &'a str,
    pub temp: &'a str,
    pub plugin_folders: &'a str,
    /// the settings folder the package redirects to (`packagedSettingsFolder`)
    pub expected_settings: Option<&'a str>,
    /// LYNX_PROFILE_DIR is set (a test profile wins over the package folder on purpose)
    pub profile_override: bool,
    /// the migration marker's text ("" when not migrated)
    pub migration: &'a str,
    pub probe_path: &'a str,
    pub probe_written: bool,
}

/// "A text report for `LYNX.exe --packageinfo`": identity, folders, the settings-folder check and the write probe;
/// "result=OK" on the last line when everything checks out.
pub fn package_report(r: &PackageReport) -> String {
    let mut lines = vec![
        format!("packaged={}", r.state.label()),
        format!("family={}", r.family),
        format!("fullName={}", r.full_name),
        format!("exe={}", r.exe),
        format!("settings={}", r.settings),
        format!("cache={}", r.cache),
        format!("temp={}", r.temp),
        format!("pluginFolders={}", r.plugin_folders),
    ];
    let mut ok = true;
    if r.state.is_packaged() {
        let in_package_data = r.expected_settings == Some(r.settings);
        lines.push(format!(
            "settingsIsPackageFolder={}",
            if in_package_data {
                "yes"
            } else if r.profile_override {
                "no (LYNX_PROFILE_DIR)"
            } else {
                "NO"
            }
        ));
        ok = ok && (in_package_data || r.profile_override);
        lines.push(format!("migration={}", r.migration.replace('\n', " | ").trim()));
    }
    lines.push(format!("probe={} {}", r.probe_path, if r.probe_written { "written" } else { "FAILED" }));
    ok = ok && r.probe_written;
    lines.push(format!("result={}", if ok { "OK" } else { "FAILED" }));
    lines.join("\n") + "\n"
}

#[cfg(windows)]
mod windows_identity {
    use std::ffi::c_void;

    type GetName = unsafe extern "system" fn(*mut u32, *mut u16) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A package name from kernel32's GetCurrentPackage*Name (None when the process has no package identity).
    pub fn query(function: &[u8]) -> Option<String> {
        // SAFETY: kernel32 is loaded; the function pointer is the documented GetName shape and only writes the
        // caller-provided buffer.
        unsafe {
            let kernel = GetModuleHandleW(wide("kernel32.dll").as_ptr());
            if kernel.is_null() {
                return None;
            }
            let get = GetProcAddress(kernel, function.as_ptr());
            if get.is_null() {
                return None;
            }
            let get: GetName = std::mem::transmute(get);
            let mut length = 0u32;
            if get(&mut length, std::ptr::null_mut()) != 122 || length == 0 || length > 1024 {
                return None; // ERROR_INSUFFICIENT_BUFFER, else APPMODEL_ERROR_NO_PACKAGE
            }
            let mut name = vec![0u16; length as usize];
            if get(&mut length, name.as_mut_ptr()) != 0 {
                return None;
            }
            while name.last() == Some(&0) {
                name.pop();
            }
            Some(String::from_utf16_lossy(&name))
        }
    }

    pub fn shell_execute(target: &str) -> bool {
        let op = wide("open");
        let file = wide(target);
        // SAFETY: ShellExecuteW reads NUL-terminated strings; the vectors live through the call.
        unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) > 32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Store165Tests.inc and the package report checks
    #[test]
    fn simulated_family_rules() {
        assert_eq!(simulated_family(Some(" LYNX.LYNX_abc123 ")), "LYNX.LYNX_abc123");
        assert_eq!(simulated_family(Some("a/b")), "");
        assert_eq!(simulated_family(Some("")), "");
        assert_eq!(simulated_family(None), "");
        assert_eq!(PackageState::NotPackaged.label(), "no");
        assert_eq!(PackageState::Packaged.label(), "yes");
        assert_eq!(PackageState::Simulated.label(), "simulated");
        assert!(!PackageState::NotPackaged.is_packaged() && PackageState::Simulated.is_packaged());
    }

    #[test]
    fn report_checks_the_package_folder_and_the_probe() {
        let base = PackageReport {
            state: PackageState::Packaged,
            family: "LYNX.LYNX_abc",
            full_name: "LYNX.LYNX_abc_1.0_x64",
            exe: "C:\\Program Files\\WindowsApps\\LYNX.exe",
            settings: "C:\\Users\\a\\AppData\\Local\\Packages\\LYNX.LYNX_abc\\LocalCache\\Roaming\\LYNX",
            cache: "C:\\cache\\wavecache",
            temp: "C:\\Temp",
            plugin_folders: "C:\\Plugins",
            expected_settings: Some("C:\\Users\\a\\AppData\\Local\\Packages\\LYNX.LYNX_abc\\LocalCache\\Roaming\\LYNX"),
            migration: "Copied from C:\\Users\\a\\AppData\\Roaming\\LYNX on first start:\nplugins.xml\n",
            probe_path: "C:\\probe.txt",
            probe_written: true,
            ..PackageReport::default()
        };
        let text = package_report(&base);
        assert!(text.contains("packaged=yes\nfamily=LYNX.LYNX_abc\n"));
        assert!(text.contains("settingsIsPackageFolder=yes\n"));
        assert!(text.contains("migration=Copied from C:\\Users\\a\\AppData\\Roaming\\LYNX on first start: | plugins.xml |"));
        assert!(text.ends_with("probe=C:\\probe.txt written\nresult=OK\n"));
        // a different settings folder fails, unless a test profile explains it
        let elsewhere = PackageReport { settings: "D:\\elsewhere", ..base.clone() };
        assert!(package_report(&elsewhere).contains("settingsIsPackageFolder=NO\n"));
        assert!(package_report(&elsewhere).ends_with("result=FAILED\n"));
        let profile = PackageReport { profile_override: true, ..elsewhere.clone() };
        assert!(package_report(&profile).contains("settingsIsPackageFolder=no (LYNX_PROFILE_DIR)\n"));
        assert!(package_report(&profile).ends_with("result=OK\n"));
        // the probe must be readable back
        let bad_probe = PackageReport { probe_written: false, ..base.clone() };
        assert!(package_report(&bad_probe).contains("probe=C:\\probe.txt FAILED\n"));
        assert!(package_report(&bad_probe).ends_with("result=FAILED\n"));
        // not packaged: no package folder lines, just the probe
        let plain = PackageReport { state: PackageState::NotPackaged, probe_path: "/tmp/p", probe_written: true, ..PackageReport::default() };
        let text = package_report(&plain);
        assert!(text.starts_with("packaged=no\n"));
        assert!(!text.contains("settingsIsPackageFolder") && !text.contains("migration="));
        assert!(text.ends_with("result=OK\n"));
    }
}
