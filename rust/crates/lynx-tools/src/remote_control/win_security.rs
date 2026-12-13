//! Windows private-file checks for the control discovery file.
//!
//! Port of `windows_private_bytes` from `examples/remote_control.py`. The leaf
//! is opened without following a reparse point and the ACL of that same handle
//! is inspected: the file must be owned by the current user and grant access
//! only to that user (or LocalSystem). All Win32 calls here are `unsafe`.
#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

type Handle = *mut c_void;
type Psid = *mut c_void;
type Pacl = *mut c_void;

const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const GENERIC_READ: u32 = 0x8000_0000;
const READ_CONTROL: u32 = 0x0002_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const SE_FILE_OBJECT: i32 = 1;
const OWNER_SECURITY_INFORMATION: u32 = 0x1;
const DACL_SECURITY_INFORMATION: u32 = 0x4;
const TOKEN_QUERY: u32 = 0x8;
const TOKEN_USER_CLASS: i32 = 1;
const ACL_SIZE_INFORMATION_CLASS: i32 = 2;
const FILE_ATTRIBUTE_TAG_INFO_CLASS: i32 = 9;
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_DENIED_ACE_TYPE: u8 = 1;
const INHERIT_ONLY_ACE: u8 = 0x08;

#[allow(dead_code)]
#[repr(C)]
struct AclSizeInformation {
    ace_count: u32,
    acl_bytes_in_use: u32,
    acl_bytes_free: u32,
}

#[allow(dead_code)]
#[repr(C)]
struct FileAttributeTagInfo {
    file_attributes: u32,
    reparse_tag: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: Handle,
    ) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn GetFileInformationByHandleEx(
        handle: Handle,
        class: i32,
        info: *mut c_void,
        size: u32,
    ) -> i32;
    fn ReadFile(
        handle: Handle,
        buffer: *mut c_void,
        length: u32,
        read: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetSecurityInfo(
        handle: Handle,
        object_type: i32,
        security_info: u32,
        owner: *mut Psid,
        group: *mut Psid,
        dacl: *mut Pacl,
        sacl: *mut Pacl,
        descriptor: *mut *mut c_void,
    ) -> u32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: i32,
        info: *mut c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
    fn EqualSid(left: Psid, right: Psid) -> i32;
    fn GetAclInformation(acl: Pacl, info: *mut c_void, length: u32, class: i32) -> i32;
    fn GetAce(acl: Pacl, index: u32, ace: *mut *mut c_void) -> i32;
    fn ConvertSidToStringSidW(sid: Psid, string: *mut *mut u16) -> i32;
}

struct HandleGuard(Handle);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateFileW or OpenProcessToken.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct LocalGuard(*mut c_void);

impl Drop for LocalGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from GetSecurityInfo (LocalAlloc).
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

struct WideStringGuard(*mut u16);

impl Drop for WideStringGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from ConvertSidToStringSidW (LocalAlloc).
            unsafe {
                LocalFree(self.0 as *mut c_void);
            }
        }
    }
}

fn wide_to_string(pointer: *const u16) -> String {
    let mut length = 0usize;
    // SAFETY: the pointer is a NUL-terminated string owned by WideStringGuard.
    unsafe {
        while *pointer.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length))
    }
}

pub(super) fn private_bytes(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();

    // SAFETY: `wide` is NUL terminated and lives for the whole call.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | READ_CONTROL,
            FILE_SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err("Cannot open the private discovery file".into());
    }
    let handle = HandleGuard(handle);

    let mut attributes = FileAttributeTagInfo {
        file_attributes: 0,
        reparse_tag: 0,
    };
    // SAFETY: the handle is open and the struct has the expected layout.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.0,
            FILE_ATTRIBUTE_TAG_INFO_CLASS,
            &mut attributes as *mut _ as *mut c_void,
            std::mem::size_of::<FileAttributeTagInfo>() as u32,
        )
    };
    if ok == 0 {
        return Err("Cannot inspect discovery attributes".into());
    }
    if attributes.file_attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return Err("Discovery must be a regular file without a reparse point".into());
    }

    let mut owner: Psid = std::ptr::null_mut();
    let mut dacl: Pacl = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: owner/dacl/descriptor are out parameters of the handle's security info.
    let security_result = unsafe {
        GetSecurityInfo(
            handle.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    let descriptor = LocalGuard(descriptor);
    if security_result != 0 {
        return Err("Cannot inspect discovery ownership and DACL".into());
    }
    if dacl.is_null() {
        return Err("Discovery must have an explicit private DACL".into());
    }

    let mut token: Handle = std::ptr::null_mut();
    // SAFETY: the token out parameter is valid; GetCurrentProcess returns a pseudo handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err("Cannot inspect current user".into());
    }
    let token = HandleGuard(token);

    let mut needed: u32 = 0;
    // SAFETY: a null buffer with length 0 asks for the required size.
    unsafe {
        GetTokenInformation(token.0, TOKEN_USER_CLASS, std::ptr::null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        return Err("Cannot inspect current user SID".into());
    }
    // Use usize words so the TOKEN_USER buffer is pointer-aligned.
    let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    // SAFETY: the buffer is at least `needed` bytes.
    if unsafe {
        GetTokenInformation(
            token.0,
            TOKEN_USER_CLASS,
            buffer.as_mut_ptr() as *mut c_void,
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err("Cannot inspect current user SID".into());
    }
    // TOKEN_USER starts with SID_AND_ATTRIBUTES, whose first field is the SID pointer.
    let current_sid = unsafe { *(buffer.as_ptr() as *const Psid) };
    // SAFETY: both pointers are valid SIDs.
    if unsafe { EqualSid(owner, current_sid) } == 0 {
        return Err("Discovery must belong to the current user".into());
    }

    let mut info = AclSizeInformation {
        ace_count: 0,
        acl_bytes_in_use: 0,
        acl_bytes_free: 0,
    };
    // SAFETY: dacl is a valid ACL and info has the expected layout.
    if unsafe {
        GetAclInformation(
            dacl,
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<AclSizeInformation>() as u32,
            ACL_SIZE_INFORMATION_CLASS,
        )
    } == 0
    {
        return Err("Cannot inspect discovery DACL entries".into());
    }

    for index in 0..info.ace_count {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: index is below the ACL's ACE count.
        if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
            return Err("Cannot inspect a discovery DACL entry".into());
        }
        // ACE_HEADER is AceType followed by AceFlags.
        let header = ace as *const u8;
        let (ace_type, ace_flags) = unsafe { (*header, *header.add(1)) };
        if ace_flags & INHERIT_ONLY_ACE != 0 {
            continue; // Inherit-only ACEs do not grant access to this file.
        }
        if ace_type != ACCESS_ALLOWED_ACE_TYPE && ace_type != ACCESS_DENIED_ACE_TYPE {
            return Err("Unsupported discovery DACL entry".into());
        }
        if ace_type == ACCESS_DENIED_ACE_TYPE {
            continue; // A deny ACE grants nobody access.
        }
        // ACCESS_ALLOWED_ACE: header (4 bytes) + mask (4 bytes) + SID.
        let sid = unsafe { (ace as *mut u8).add(8) as Psid };
        // SAFETY: sid points inside the ACE.
        if unsafe { EqualSid(sid, current_sid) } != 0 {
            continue;
        }
        let mut readable: *mut u16 = std::ptr::null_mut();
        // SAFETY: sid is valid and readable is an out parameter.
        if unsafe { ConvertSidToStringSidW(sid, &mut readable) } == 0 {
            return Err("Cannot inspect discovery DACL SID".into());
        }
        let readable = WideStringGuard(readable);
        if wide_to_string(readable.0) != "S-1-5-18" {
            return Err("Discovery grants access to another user or group".into());
        }
    }

    let mut data = vec![0u8; limit + 1];
    let mut count: u32 = 0;
    // SAFETY: the handle is open and the buffer is `limit + 1` bytes.
    if unsafe {
        ReadFile(
            handle.0,
            data.as_mut_ptr() as *mut c_void,
            data.len() as u32,
            &mut count,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err("Cannot read discovery".into());
    }
    if count as usize > limit {
        return Err("Discovery exceeds 16 KiB".into());
    }
    data.truncate(count as usize);
    Ok(data)
}
