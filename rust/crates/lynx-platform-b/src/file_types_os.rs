//! Port of the OS side of `src/platform/FileTypes.cpp`: the Windows project-file association, FL's "Get properties"
//! window, and the AppImage follow-up on Linux (in [`crate::appimage`]).
//!
//! The registry values LYNX writes are a pure table ([`project_association`]) so they are tested everywhere; writing
//! and reading them is `cfg(windows)` `unsafe` through advapi32, and the shell notifications through shell32.
//! `show_file_properties` is Windows only, as the C++ header says (`fileProperties` is false elsewhere).

use std::path::Path;

/// One registry value, in JUCE's `WindowsRegistry` terms: a subkey of `HKEY_CURRENT_USER`, a value name ("" = the
/// default value) and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryValue {
    pub key: String,
    pub name: String,
    pub value: String,
}

/// The association of `.lynx` / `.lynxpack` projects with this executable, in the order the C++ writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectAssociation {
    pub prog_id: String,
    pub command: String,
    pub icon: String,
    /// the values `registerFileTypes` writes
    pub values: Vec<RegistryValue>,
}

const CLASSES: &str = "Software\\Classes\\";

pub fn project_association(exe: &str) -> ProjectAssociation {
    let prog_id = "LYNX.Project".to_owned();
    let command = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",-2"); // resource id 2 in resources/LYNX.rc: the project-file icon
    let values = vec![
        RegistryValue { key: format!("{CLASSES}.lynx"), name: String::new(), value: prog_id.clone() },
        RegistryValue { key: format!("{CLASSES}.lynx"), name: "Content Type".to_owned(), value: "application/x-lynx-project".to_owned() },
        // Online Sessions' packages (round 168a): a project a friend sent, or a part sent back
        RegistryValue { key: format!("{CLASSES}.lynxpack"), name: String::new(), value: prog_id.clone() },
        RegistryValue { key: format!("{CLASSES}.lynxpack"), name: "Content Type".to_owned(), value: "application/x-lynx-package".to_owned() },
        RegistryValue { key: format!("{CLASSES}{prog_id}"), name: String::new(), value: "LYNX SHARE Project".to_owned() },
        RegistryValue { key: format!("{CLASSES}{prog_id}\\DefaultIcon"), name: String::new(), value: icon.clone() },
        RegistryValue { key: format!("{CLASSES}{prog_id}\\shell\\open\\command"), name: String::new(), value: command.clone() },
    ];
    ProjectAssociation { prog_id, command, icon, values }
}

impl ProjectAssociation {
    /// The four values `registerFileTypes` checks before doing anything: when they are all current, a moved or
    /// updated exe has already taken the association over.
    pub fn is_current(&self, read: impl Fn(&str, &str) -> Option<String>) -> bool {
        read(&format!("{CLASSES}.lynx"), "") == Some(self.prog_id.clone())
            && read(&format!("{CLASSES}.lynxpack"), "") == Some(self.prog_id.clone())
            && read(&format!("{CLASSES}{}\\shell\\open\\command", self.prog_id), "") == Some(self.command.clone())
            && read(&format!("{CLASSES}{}\\DefaultIcon", self.prog_id), "") == Some(self.icon.clone())
    }
}

/// Decodes a NUL-terminated UTF-16LE registry value (as `RegQueryValueExW` returns it) into text. Portable, so the
/// Windows path's decoding is tested on every OS.
pub fn utf16_bytes_to_string(data: &[u8]) -> Option<String> {
    if data.len() < 2 {
        return None;
    }
    let text: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&text))
}

/// The system's file properties window (Windows; false elsewhere, where the menu leaves the item out).
pub fn show_file_properties(file: &Path) -> bool {
    #[cfg(windows)]
    {
        if !file.exists() {
            return false;
        }
        windows::show_properties(file)
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        false
    }
}

/// The registry behind [`register_with`] (the Windows implementation below; a fake in tests).
pub trait RegistryStore {
    fn read(&self, key: &str, name: &str) -> Option<String>;
    fn write(&self, key: &str, name: &str, value: &str);
    fn notify_changed(&self);
}

/// The Windows registration decision: nothing in a packaged or test build, nothing when the association is already
/// current, else every value and the shell notification (Explorer caches icons per type).
pub fn register_with(store: &dyn RegistryStore, exe: &str, packaged: bool, test_mode: bool) {
    if packaged || test_mode {
        return;
    }
    let association = project_association(exe);
    if association.is_current(|key, name| store.read(key, name)) {
        return;
    }
    for value in &association.values {
        store.write(&value.key, &value.name, &value.value);
    }
    store.notify_changed();
}

#[cfg(windows)]
struct WindowsRegistryStore;

#[cfg(windows)]
impl RegistryStore for WindowsRegistryStore {
    fn read(&self, key: &str, name: &str) -> Option<String> {
        windows::read_value(key, name)
    }
    fn write(&self, key: &str, name: &str, value: &str) {
        windows::set_value(key, name, value);
    }
    fn notify_changed(&self) {
        windows::notify_association_changed();
    }
}

/// Registers `.lynx` / `.lynxpack` with Windows for the current user, or follows a moved AppImage on Linux. Does
/// nothing in a packaged or test build (Windows), as the C++ does.
pub fn register_file_types() {
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
    {
        crate::appimage::register_file_types();
    }
    #[cfg(windows)]
    {
        let Some(exe) = std::env::current_exe().ok().and_then(|p| p.to_str().map(str::to_owned)) else { return };
        register_with(
            &WindowsRegistryStore,
            &exe,
            lynx_platform::package::running_packaged(),
            lynx_platform::paths::test_mode(),
        );
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::path::Path;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(key: *mut c_void, sub_key: *const u16, options: u32, desired: u32, result: *mut *mut c_void) -> i32;
        fn RegCreateKeyExW(
            key: *mut c_void,
            sub_key: *const u16,
            reserved: u32,
            class: *mut u16,
            options: u32,
            desired: u32,
            security: *mut c_void,
            result: *mut *mut c_void,
            disposition: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(key: *mut c_void, name: *const u16, reserved: *mut u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> i32;
        fn RegSetValueExW(key: *mut c_void, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
        fn RegCloseKey(key: *mut c_void) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const HKEY_CURRENT_USER: *mut c_void = 0x8000_0001u32 as usize as *mut c_void;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: i32 = 0;
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    const SHCNF_IDLIST: u32 = 0;
    const SEE_MASK_INVOKEIDLIST: u32 = 0x0000_000C;
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const SW_SHOW: i32 = 5;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        h_process: *mut c_void,
        h_reg_key: *mut c_void,
        lp_class: *const u16,
        h_class_inst: *mut c_void,
        h_icon: *mut c_void,
        dw_hot_key: u32,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open(key: &str, access: u32) -> Option<*mut c_void> {
        let key = wide(key);
        let mut handle = std::ptr::null_mut();
        // SAFETY: the subkey is NUL-terminated and the handle is a valid out parameter.
        let result = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, access, &mut handle) };
        (result == ERROR_SUCCESS).then_some(handle)
    }

    pub fn read_value(key: &str, name: &str) -> Option<String> {
        let handle = open(key, KEY_QUERY_VALUE)?;
        let name = wide(name);
        let mut kind = 0u32;
        let mut size = 0u32;
        // SAFETY: a first call with no buffer asks for the size.
        let result = unsafe { RegQueryValueExW(handle, name.as_ptr(), std::ptr::null_mut(), &mut kind, std::ptr::null_mut(), &mut size) };
        if result != ERROR_SUCCESS || size < 2 {
            // SAFETY: the handle came from RegOpenKeyExW.
            unsafe { RegCloseKey(handle) };
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: the buffer has the size the first call asked for.
        let result = unsafe { RegQueryValueExW(handle, name.as_ptr(), std::ptr::null_mut(), &mut kind, data.as_mut_ptr(), &mut size) };
        // SAFETY: the handle came from RegOpenKeyExW.
        unsafe { RegCloseKey(handle) };
        if result != ERROR_SUCCESS {
            return None;
        }
        super::utf16_bytes_to_string(&data)
    }

    pub fn set_value(key: &str, name: &str, value: &str) {
        let key = wide(key);
        let mut handle = std::ptr::null_mut();
        let mut disposition = 0u32;
        // SAFETY: NUL-terminated strings, a valid out handle and disposition.
        let result = unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, std::ptr::null_mut(), 0, KEY_SET_VALUE, std::ptr::null_mut(), &mut handle, &mut disposition)
        };
        if result != ERROR_SUCCESS {
            return;
        }
        let name = wide(name);
        let data = wide(value);
        // SAFETY: the buffer is a UTF-16 string with its terminator; its byte length is passed.
        unsafe {
            RegSetValueExW(handle, name.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32);
            RegCloseKey(handle);
        }
    }

    pub fn notify_association_changed() {
        // SAFETY: the C++ passes no items for SHCNE_ASSOCCHANGED.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    }

    pub fn show_properties(file: &Path) -> bool {
        let path = wide(&file.to_string_lossy());
        let verb = wide("properties");
        // SAFETY: the struct is zeroed, its size set, and every string pointer lives through the call.
        unsafe {
            let mut info: ShellExecuteInfoW = std::mem::zeroed();
            info.cb_size = std::mem::size_of::<ShellExecuteInfoW>() as u32;
            info.f_mask = SEE_MASK_INVOKEIDLIST | SEE_MASK_NOCLOSEPROCESS; // (FL's mask 0xc)
            info.lp_verb = verb.as_ptr();
            info.lp_file = path.as_ptr();
            info.n_show = SW_SHOW;
            let ok = ShellExecuteExW(&mut info) != 0;
            if !info.h_process.is_null() {
                CloseHandle(info.h_process);
            }
            ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(map: &std::collections::HashMap<(String, String), String>) -> impl Fn(&str, &str) -> Option<String> + '_ {
        move |key, name| map.get(&(key.to_owned(), name.to_owned())).cloned()
    }

    #[test]
    fn the_association_table_names_the_exe() {
        let a = project_association("C:\\LYNX\\LYNX.exe");
        assert_eq!(a.prog_id, "LYNX.Project");
        assert_eq!(a.command, "\"C:\\LYNX\\LYNX.exe\" \"%1\"");
        assert_eq!(a.icon, "\"C:\\LYNX\\LYNX.exe\",-2");
        assert_eq!(a.values.len(), 7);
        assert_eq!(a.values[0], RegistryValue { key: "Software\\Classes\\.lynx".into(), name: String::new(), value: "LYNX.Project".into() });
        assert_eq!(a.values[1].name, "Content Type");
        assert_eq!(a.values[1].value, "application/x-lynx-project");
        assert_eq!(a.values[2].value, "LYNX.Project");
        assert_eq!(a.values[3].value, "application/x-lynx-package");
        assert_eq!(a.values[4].value, "LYNX SHARE Project");
        assert!(a.values.iter().any(|v| v.key.ends_with("\\DefaultIcon") && v.value == a.icon));
        assert!(a.values.iter().any(|v| v.key.ends_with("\\shell\\open\\command") && v.value == a.command));
    }

    #[test]
    fn a_current_association_is_not_rewritten() {
        let a = project_association("C:\\LYNX\\LYNX.exe");
        let mut map = std::collections::HashMap::new();
        map.insert(("Software\\Classes\\.lynx".to_owned(), String::new()), a.prog_id.clone());
        map.insert(("Software\\Classes\\.lynxpack".to_owned(), String::new()), a.prog_id.clone());
        map.insert(("Software\\Classes\\LYNX.Project\\shell\\open\\command".to_owned(), String::new()), a.command.clone());
        map.insert(("Software\\Classes\\LYNX.Project\\DefaultIcon".to_owned(), String::new()), a.icon.clone());
        assert!(a.is_current(reads(&map)));
        // a moved exe: the command differs
        map.insert(("Software\\Classes\\LYNX.Project\\shell\\open\\command".to_owned(), String::new()), "\"D:\\x.exe\" \"%1\"".to_owned());
        assert!(!a.is_current(reads(&map)));
        assert!(!a.is_current(|_, _| None));
    }

    struct FakeStore {
        read_map: std::collections::HashMap<(String, String), String>,
        writes: std::cell::RefCell<Vec<(String, String, String)>>,
        notified: std::cell::Cell<u32>,
    }

    impl FakeStore {
        fn new(map: std::collections::HashMap<(String, String), String>) -> Self {
            Self { read_map: map, writes: Default::default(), notified: Default::default() }
        }
    }

    impl RegistryStore for FakeStore {
        fn read(&self, key: &str, name: &str) -> Option<String> {
            self.read_map.get(&(key.to_owned(), name.to_owned())).cloned()
        }
        fn write(&self, key: &str, name: &str, value: &str) {
            self.writes.borrow_mut().push((key.to_owned(), name.to_owned(), value.to_owned()));
        }
        fn notify_changed(&self) {
            self.notified.set(self.notified.get() + 1);
        }
    }

    #[test]
    fn registration_skips_packaged_test_and_current_associations() {
        let exe = "C:\\LYNX\\LYNX.exe";
        // packaged (the manifest declares the types) and test builds write nothing
        for (packaged, test_mode) in [(true, false), (false, true)] {
            let store = FakeStore::new(Default::default());
            register_with(&store, exe, packaged, test_mode);
            assert!(store.writes.borrow().is_empty());
            assert_eq!(store.notified.get(), 0);
        }
        // a current association is left alone
        let a = project_association(exe);
        let mut map = std::collections::HashMap::new();
        for v in &a.values {
            map.insert((v.key.clone(), v.name.clone()), v.value.clone());
        }
        let store = FakeStore::new(map);
        register_with(&store, exe, false, false);
        assert!(store.writes.borrow().is_empty());
        assert_eq!(store.notified.get(), 0);
        // a moved exe: every value is rewritten and Explorer is told
        let store = FakeStore::new(Default::default());
        register_with(&store, exe, false, false);
        let writes = store.writes.borrow();
        assert_eq!(writes.len(), a.values.len());
        assert!(writes.iter().any(|(k, _, v)| k == "Software\\Classes\\.lynx" && v == "LYNX.Project"));
        assert!(writes.iter().any(|(k, _, v)| k.ends_with("\\shell\\open\\command") && v == &a.command));
        assert_eq!(store.notified.get(), 1);
    }

    #[test]
    fn file_properties_are_windows_only() {
        if !cfg!(windows) {
            assert!(!show_file_properties(Path::new("/tmp")));
            assert!(!show_file_properties(Path::new("/does/not/exist")));
        }
    }

    #[test]
    fn registry_strings_decode_from_utf16() {
        let mut bytes = Vec::new();
        for unit in "LYNX SHARE".encode_utf16().chain([0]) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(utf16_bytes_to_string(&bytes).as_deref(), Some("LYNX SHARE"));
        // a surrogate pair (an emoji) survives
        let emoji: Vec<u16> = "🎵".encode_utf16().collect();
        let mut bytes = Vec::new();
        for unit in emoji.into_iter().chain([0]) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(utf16_bytes_to_string(&bytes).as_deref(), Some("🎵"));
        // no terminator: all of it; too short: nothing
        assert_eq!(utf16_bytes_to_string(&[b'A', 0]).as_deref(), Some("A"));
        assert_eq!(utf16_bytes_to_string(&[b'A']), None);
        assert_eq!(utf16_bytes_to_string(&[]), None);
    }
}
