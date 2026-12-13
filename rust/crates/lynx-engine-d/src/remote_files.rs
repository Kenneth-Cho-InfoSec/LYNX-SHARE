//! Remote-control discovery files. Port of `src/engine/RemoteFileSecurity.h`:
//! - POSIX: owner/mode checks, `mkstemp`-style private temporary file, atomic rename.
//! - Windows: the current user's SID, a protected current-user-only DACL, reparse-point refusal,
//!   and a private temporary file moved over the target with `MoveFileEx`.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::json::Json;
use crate::remote_json::within_nesting_limit;

const MAX_DISCOVERY_BYTES: usize = 16384;

fn fail(message: &str) -> String {
    message.to_owned()
}

#[cfg(unix)]
fn current_uid() -> u32 {
    // libc is already linked by std; no crate is needed for the effective user id.
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    pub type Handle = *mut core::ffi::c_void;
    type Psid = *mut core::ffi::c_void;
    type Pacl = *mut core::ffi::c_void;
    type Psd = *mut core::ffi::c_void;

    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER_CLASS: i32 = 1;
    const READ_CONTROL: u32 = 0x0002_0000;
    const FILE_READ_ATTRIBUTES: u32 = 0x0080;
    const FILE_SHARE_ALL: u32 = 0x7;
    const OPEN_EXISTING: u32 = 3;
    const CREATE_NEW: u32 = 1;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const MOVEFILE_REPLACE_EXISTING: u32 = 1;
    const MOVEFILE_WRITE_THROUGH: u32 = 8;
    const ERROR_ALREADY_EXISTS: u32 = 183;

    const SE_FILE_OBJECT: i32 = 1;
    const OWNER_SECURITY_INFORMATION: u32 = 0x1;
    const DACL_SECURITY_INFORMATION: u32 = 0x4;
    const SDDL_REVISION_1: u32 = 1;
    const SE_DACL_PROTECTED: u16 = 0x1000;
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

    #[repr(C)]
    pub struct SecurityAttributes {
        n_length: u32,
        security_descriptor: *mut core::ffi::c_void,
        inherit_handle: i32,
    }

    #[repr(C)]
    struct SidAndAttributes {
        sid: Psid,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenUser {
        user: SidAndAttributes,
    }

    #[repr(C)]
    struct Acl {
        revision: u8,
        sbz1: u8,
        size: u16,
        ace_count: u16,
        sbz2: u16,
    }

    #[repr(C)]
    struct AceHeader {
        ace_type: u8,
        ace_flags: u8,
        ace_size: u16,
    }

    #[repr(C)]
    struct AccessAllowedAce {
        header: AceHeader,
        mask: u32,
        sid_start: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn GetFileAttributesW(path: *const u16) -> u32;
        fn CreateFileW(
            path: *const u16, access: u32, share: u32, attributes: *mut SecurityAttributes,
            disposition: u32, flags: u32, template: Handle,
        ) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn CreateDirectoryW(path: *const u16, attributes: *mut SecurityAttributes) -> i32;
        fn GetLastError() -> u32;
        fn WriteFile(handle: Handle, buffer: *const u8, length: u32, written: *mut u32, overlapped: *mut core::ffi::c_void) -> i32;
        fn FlushFileBuffers(handle: Handle) -> i32;
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        fn DeleteFileW(path: *const u16) -> i32;
        fn lstrlenW(text: *const u16) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(token: Handle, class: i32, info: *mut core::ffi::c_void, length: u32, returned: *mut u32) -> i32;
        fn ConvertSidToStringSidW(sid: Psid, text: *mut *mut u16) -> i32;
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text: *const u16, revision: u32, descriptor: *mut Psd, size: *mut u32,
        ) -> i32;
        fn GetSecurityInfo(
            handle: Handle, object_type: i32, info: u32, owner: *mut Psid, group: *mut Psid,
            dacl: *mut Pacl, sacl: *mut Pacl, descriptor: *mut Psd,
        ) -> u32;
        fn EqualSid(a: Psid, b: Psid) -> i32;
        fn GetSecurityDescriptorControl(descriptor: Psd, control: *mut u16, revision: *mut u32) -> i32;
        fn GetAce(acl: Pacl, index: u32, ace: *mut *mut core::ffi::c_void) -> i32;
    }

    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(algorithm: *mut core::ffi::c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }

    unsafe extern "system" {
        fn LocalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }

    struct HandleGuard(Handle);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    struct LocalGuard(*mut core::ffi::c_void);
    impl Drop for LocalGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { LocalFree(self.0) };
            }
        }
    }

    struct Owner {
        _user: Vec<u64>, // the TOKEN_USER, kept alive: `sid` points into it
        sid: Psid,
        descriptor: Psd,
        pub attributes: SecurityAttributes,
    }

    impl Drop for Owner {
        fn drop(&mut self) {
            if !self.descriptor.is_null() {
                unsafe { LocalFree(self.descriptor) };
            }
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    fn wide_text(text: *const u16) -> String {
        let len = unsafe { lstrlenW(text) }.max(0) as usize;
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) })
    }

    impl Owner {
        fn new() -> Result<Owner, String> {
            let mut raw: Handle = std::ptr::null_mut();
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
                return Err(fail("Cannot inspect current user"));
            }
            let token = HandleGuard(raw);
            let mut size = 0u32;
            unsafe { GetTokenInformation(token.0, TOKEN_USER_CLASS, std::ptr::null_mut(), 0, &mut size) };
            if size == 0 {
                return Err(fail("Cannot inspect current user"));
            }
            let mut user = vec![0u64; (size as usize).div_ceil(8)];
            if unsafe {
                GetTokenInformation(token.0, TOKEN_USER_CLASS, user.as_mut_ptr() as *mut core::ffi::c_void, size, &mut size)
            } == 0
            {
                return Err(fail("Cannot inspect current user"));
            }
            let sid = unsafe { (*(user.as_ptr() as *const TokenUser)).user.sid };
            let mut raw_text: *mut u16 = std::ptr::null_mut();
            if unsafe { ConvertSidToStringSidW(sid, &mut raw_text) } == 0 {
                return Err(fail("Cannot encode current user"));
            }
            let text = wide_text(raw_text);
            unsafe { LocalFree(raw_text as *mut core::ffi::c_void) };
            let sddl = format!("O:{text}D:P(A;;FA;;;{text})");
            let sddl: Vec<u16> = OsStr::new(&sddl).encode_wide().chain(std::iter::once(0)).collect();
            let mut descriptor: Psd = std::ptr::null_mut();
            if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) } == 0 {
                return Err(fail("Cannot create private remote-control security descriptor"));
            }
            let attributes = SecurityAttributes {
                n_length: std::mem::size_of::<SecurityAttributes>() as u32,
                security_descriptor: descriptor,
                inherit_handle: 0,
            };
            Ok(Owner { _user: user, sid, descriptor, attributes })
        }

        fn check(&self, file: Handle) -> Result<(), String> {
            let mut owner: Psid = std::ptr::null_mut();
            let mut dacl: Pacl = std::ptr::null_mut();
            let mut raw: Psd = std::ptr::null_mut();
            if unsafe {
                GetSecurityInfo(
                    file, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                    &mut owner, std::ptr::null_mut(), &mut dacl, std::ptr::null_mut(), &mut raw,
                )
            } != 0
            {
                return Err(fail("Cannot inspect remote-control file permissions"));
            }
            let _security = LocalGuard(raw);
            if owner.is_null() || dacl.is_null() || unsafe { EqualSid(owner, self.sid) } == 0 {
                return Err(fail("Remote-control discovery must be owned by this user and private"));
            }
            let mut control = 0u16;
            let mut revision = 0u32;
            if unsafe { GetSecurityDescriptorControl(raw, &mut control, &mut revision) } == 0 || control & SE_DACL_PROTECTED == 0 {
                return Err(fail("Remote-control discovery must have a protected current-user-only DACL"));
            }
            let ace_count = unsafe { (*(dacl as *const Acl)).ace_count };
            let mut owner_access = false;
            for i in 0..ace_count {
                let mut raw_ace: *mut core::ffi::c_void = std::ptr::null_mut();
                if unsafe { GetAce(dacl, i as u32, &mut raw_ace) } == 0 {
                    return Err(fail("Cannot inspect remote-control access entries"));
                }
                if unsafe { (*(raw_ace as *const AceHeader)).ace_type } != ACCESS_ALLOWED_ACE_TYPE {
                    return Err(fail("Unsupported remote-control access entry"));
                }
                let ace = raw_ace as *const AccessAllowedAce;
                let ace_sid = unsafe { std::ptr::addr_of!((*ace).sid_start) } as Psid;
                if unsafe { EqualSid(ace_sid, self.sid) } == 0 {
                    return Err(fail("Remote-control discovery grants access to another account"));
                }
                owner_access = owner_access || unsafe { (*ace).mask } != 0;
            }
            if !owner_access {
                return Err(fail("Remote-control discovery has no current-user access"));
            }
            Ok(())
        }
    }

    pub fn random_bytes(out: &mut [u8]) -> Result<(), String> {
        let status = unsafe {
            BCryptGenRandom(std::ptr::null_mut(), out.as_mut_ptr(), out.len() as u32, 2 /* BCRYPT_USE_SYSTEM_PREFERRED_RNG */)
        };
        if status < 0 { Err(fail("Cannot read the operating system random source")) } else { Ok(()) }
    }

    pub fn check_private_file(path: &Path) -> Result<(), String> {
        let name = wide(path);
        let attributes = unsafe { GetFileAttributesW(name.as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES || attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
            return Err(fail("Remote-control discovery must be a regular file without a reparse point"));
        }
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(), READ_CONTROL | FILE_READ_ATTRIBUTES, FILE_SHARE_ALL, std::ptr::null_mut(),
                OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(fail("Cannot inspect remote-control discovery"));
        }
        let _guard = HandleGuard(handle);
        Owner::new()?.check(handle)
    }

    pub fn ensure_private_directory(directory: &Path) -> Result<(), String> {
        let owner = Owner::new()?;
        let name = wide(directory);
        if unsafe { CreateDirectoryW(name.as_ptr(), &owner.attributes as *const _ as *mut _) } == 0
            && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
        {
            return Err(fail("Cannot create private remote-control directory"));
        }
        let attributes = unsafe { GetFileAttributesW(name.as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES || attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(fail("Remote-control directory must not be a reparse point"));
        }
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(), READ_CONTROL | FILE_READ_ATTRIBUTES, FILE_SHARE_ALL, std::ptr::null_mut(),
                OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(fail("Cannot inspect remote-control directory"));
        }
        let _guard = HandleGuard(handle);
        owner.check(handle)
    }

    pub fn write_discovery(file: &Path, json: &str) -> Result<(), String> {
        let directory = file.parent().ok_or_else(|| fail("Cannot create private remote-control directory"))?;
        ensure_private_directory(directory)?;
        if unsafe { GetFileAttributesW(wide(file).as_ptr()) } != INVALID_FILE_ATTRIBUTES {
            check_private_file(file)?;
        }
        let owner = Owner::new()?;
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("discovery");
        let temporary = directory.join(format!("{name}.{}.tmp", super::random_token()?));
        let temporary_wide = wide(&temporary);
        let handle = unsafe {
            CreateFileW(
                temporary_wide.as_ptr(), GENERIC_WRITE | READ_CONTROL, 0, &owner.attributes as *const _ as *mut _,
                CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(fail("Cannot create private discovery file"));
        }
        let mut written = 0u32;
        let ok = {
            let _guard = HandleGuard(handle);
            let bytes = json.as_bytes();
            (unsafe { WriteFile(handle, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut()) }) != 0
                && written == bytes.len() as u32
                && (unsafe { FlushFileBuffers(handle) }) != 0
        };
        let moved = ok
            && (unsafe { MoveFileExW(temporary_wide.as_ptr(), wide(file).as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }) != 0;
        if !moved {
            unsafe { DeleteFileW(temporary_wide.as_ptr()) };
            return Err(fail("Cannot publish private remote-control discovery"));
        }
        Ok(())
    }
}

fn random_bytes(out: &mut [u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        let mut source = File::open("/dev/urandom").map_err(|_| fail("Cannot open the operating system random source"))?;
        source.read_exact(out).map_err(|_| fail("Cannot read the operating system random source"))
    }
    #[cfg(windows)]
    {
        win::random_bytes(out)
    }
    #[cfg(not(any(unix, windows)))]
    {
        // No OS random source is bound outside POSIX/Windows here; std's RandomState is seeded from the OS.
        use std::hash::{BuildHasher, Hasher};
        for (i, slot) in out.iter_mut().enumerate() {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_usize(i);
            *slot = hasher.finish() as u8;
        }
        Ok(())
    }
}

/// 32 random bytes as 64 lower-case hex characters.
pub fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    random_bytes(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(windows)]
fn check_private_file(file: &Path) -> Result<(), String> {
    win::check_private_file(file)
}

#[cfg(unix)]
fn check_private_file(file: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let status = std::fs::symlink_metadata(file).map_err(|_| fail("Remote-control discovery must be a regular, current-user-only file"))?;
    if !status.is_file() || status.uid() != current_uid() || status.mode() & 0o077 != 0 {
        return Err(fail("Remote-control discovery must be a regular, current-user-only file"));
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn check_private_file(file: &Path) -> Result<(), String> {
    let status = std::fs::symlink_metadata(file).map_err(|_| fail("Remote-control discovery must be a regular, current-user-only file"))?;
    if !status.is_file() || status.file_type().is_symlink() {
        return Err(fail("Remote-control discovery must be a regular, current-user-only file"));
    }
    Ok(())
}

#[cfg(windows)]
fn ensure_private_directory(directory: &Path) -> Result<(), String> {
    win::ensure_private_directory(directory)
}

#[cfg(unix)]
fn ensure_private_directory(directory: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    if let Err(error) = std::fs::DirBuilder::new().recursive(false).mode(0o700).create(directory) {
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(fail("Cannot create private remote-control directory"));
        }
    }
    let status = std::fs::symlink_metadata(directory).map_err(|_| fail("Remote-control directory must already be owned by this user and private"))?;
    if !status.is_dir() || status.uid() != current_uid() || status.mode() & 0o077 != 0 {
        return Err(fail("Remote-control directory must already be owned by this user and private"));
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn ensure_private_directory(directory: &Path) -> Result<(), String> {
    std::fs::create_dir_all(directory).map_err(|_| fail("Cannot create private remote-control directory"))
}

#[cfg(not(windows))]
fn open_private(path: &Path) -> std::io::Result<File> {
    use std::fs::OpenOptions;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes a discovery record through a private temporary file and an atomic rename.
#[cfg(windows)]
pub fn write_discovery(file: &Path, json: &str) -> Result<(), String> {
    win::write_discovery(file, json)
}

/// Writes a discovery record through a private temporary file and an atomic rename.
#[cfg(not(windows))]
pub fn write_discovery(file: &Path, json: &str) -> Result<(), String> {
    use std::io::Write;
    let directory = file.parent().ok_or_else(|| fail("Cannot create private remote-control directory"))?;
    ensure_private_directory(directory)?;
    if std::fs::symlink_metadata(file).is_ok() {
        check_private_file(file)?;
    }
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("discovery");
    let temporary = directory.join(format!("{name}.{}.tmp", random_token()?));
    let result = (|| -> std::io::Result<()> {
        let mut out = open_private(&temporary)?;
        out.write_all(json.as_bytes())?;
        out.sync_all()?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(if error.kind() == std::io::ErrorKind::AlreadyExists || error.kind() == std::io::ErrorKind::PermissionDenied {
            fail("Cannot create private discovery file")
        } else {
            fail("Cannot publish private remote-control discovery")
        });
    }
    if std::fs::rename(&temporary, file).is_err() {
        let _ = std::fs::remove_file(&temporary);
        return Err(fail("Cannot publish private remote-control discovery"));
    }
    Ok(())
}

/// Deletes the record when it is private, well-formed and its `token` is `token`. Malformed,
/// oversized or foreign records are left alone.
pub fn remove_discovery_if_owned(file: &Path, token: &str) -> Result<(), String> {
    check_private_file(file)?;
    let input = match File::open(file) {
        Ok(f) => f,
        Err(_) => return Ok(()),
    };
    let mut bytes = Vec::new();
    input.take(MAX_DISCOVERY_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| fail("Cannot inspect remote-control discovery"))?;
    if bytes.is_empty() || bytes.len() > MAX_DISCOVERY_BYTES || !within_nesting_limit(&bytes, 8) {
        return Ok(());
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        Err(_) => return Ok(()),
    };
    let record = match Json::from_text(text) {
        Ok(r) => r,
        Err(_) => return Ok(()),
    };
    if record.get("token").and_then(Json::as_str) == Some(token) {
        std::fs::remove_file(file).map_err(|_| fail("Cannot remove remote-control discovery"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        // Not created here: write_discovery makes the folder private, as the C++ test relies on.
        std::env::temp_dir().join(format!("lynx-control-test-{name}-{}", random_token().unwrap()))
    }

    // tests/RemoteProjectControlTests.cpp: discoveryCleanup
    #[test]
    fn discovery_cleanup() {
        let directory = scratch("cleanup");
        let file = directory.join("connection.json");
        let record = r#"{"token":"owned"}"#;
        write_discovery(&file, record).unwrap();
        remove_discovery_if_owned(&file, "another process").unwrap();
        assert!(file.exists(), "Cleanup removed another process's discovery record");
        remove_discovery_if_owned(&file, "owned").unwrap();
        assert!(!file.exists(), "Cleanup kept its own discovery record");

        for size in [16384usize, 100000] {
            write_discovery(&file, &"[".repeat(size)).unwrap();
            remove_discovery_if_owned(&file, "owned").unwrap();
            assert!(file.exists(), "Cleanup removed a malformed discovery record");
        }

        // Noncanonical UTF-8 must be rejected before parsing, even with a matching token.
        let mut invalid_utf8 = br#"{"token":"owned","deep":"#.to_vec();
        for _ in 0..32 {
            invalid_utf8.extend_from_slice(&[0xc1, 0x9b]);
        }
        invalid_utf8.push(b'0');
        for _ in 0..32 {
            invalid_utf8.extend_from_slice(&[0xc1, 0x9d]);
        }
        invalid_utf8.push(b'}');
        assert!(!within_nesting_limit(&invalid_utf8, 8));
        std::fs::write(&file, &invalid_utf8).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        remove_discovery_if_owned(&file, "owned").unwrap();
        assert!(file.exists(), "Cleanup parsed a noncanonical UTF-8 discovery record");

        let unicode_record = "{\"token\":\"owned\",\"name\":\"音節🎵\"}";
        write_discovery(&file, unicode_record).unwrap();
        remove_discovery_if_owned(&file, "owned").unwrap();
        assert!(!file.exists(), "Cleanup rejected a canonical Unicode discovery record");

        write_discovery(&file, &format!("{record}{}", " ".repeat(16385 - record.len()))).unwrap();
        remove_discovery_if_owned(&file, "owned").unwrap();
        assert!(file.exists(), "Cleanup accepted an oversized discovery record");
        write_discovery(&file, &format!("{record}{}", " ".repeat(16384 - record.len()))).unwrap();
        remove_discovery_if_owned(&file, "owned").unwrap();
        assert!(!file.exists(), "Cleanup rejected a discovery record at the byte limit");

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn tokens_are_lower_hex() {
        let token = random_token().unwrap();
        assert!(crate::remote_auth::is_lower_hex(&token, 64), "{token}");
        assert_ne!(token, random_token().unwrap());
    }
}
