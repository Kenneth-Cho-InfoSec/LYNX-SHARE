//! Port of `src/platform/MingwFixes.cpp`: the COM interface id a smart pointer asks for.
//!
//! The C++ is a MinGW-only template specialization: JUCE 8's `ComSmartPtr<IDXGIDevice>` uses `__uuidof` on the
//! pointer, MSVC resolves it through the pointee type, but MinGW looks for a `__mingw_uuidof` specialization of the
//! *smart pointer* itself, so the file declares one for `ComSmartPtr<IDXGIDevice>` and `ComSmartPtr<IDXGISurface>`.
//!
//! In Rust that whole problem is gone: there is no compiler `__uuidof`, and a smart pointer is generic over its
//! interface, so the IID is a constant of the interface type (windows-rs implements it per COM interface). The
//! behaviour ported here is that rule: [`ComPtr`] asks its *pointee* for the IID through [`ComInterface`], never a
//! specialization of the pointer. No DXGI GUIDs are spelled out: they belong to the windows crate.

/// A COM interface: it knows its own interface id.
pub trait ComInterface {
    const IID: Guid;
}

/// A GUID (`{data1-data2-data3-data4}`), in the order COM compares it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    pub const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self { data1, data2, data3, data4 }
    }
}

impl std::fmt::Display for Guid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{{{:08X}-{:04X}-{:04X}-", self.data1, self.data2, self.data3)?;
        for (i, b) in self.data4.iter().enumerate() {
            if i == 2 {
                f.write_str("-")?;
            }
            write!(f, "{b:02X}")?;
        }
        f.write_str("}")
    }
}

/// A COM pointer over an interface `T`. Its identity is `T`'s, as `ComSmartPtr<IDXGIDevice>` should have been.
pub struct ComPtr<T: ComInterface> {
    raw: Option<usize>,
    _marker: std::marker::PhantomData<T>,
}

impl<T: ComInterface> Default for ComPtr<T> {
    fn default() -> Self {
        Self { raw: None, _marker: std::marker::PhantomData }
    }
}

impl<T: ComInterface> ComPtr<T> {
    /// The IID a `QueryInterface` on this pointer asks for: the pointee's.
    pub fn iid() -> Guid {
        T::IID
    }

    pub fn is_null(&self) -> bool {
        self.raw.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Device;
    struct Surface;

    impl ComInterface for Device {
        const IID: Guid = Guid::new(0x54ec77fa, 0x1377, 0x44e6, [0x8c, 0x32, 0x88, 0xfd, 0x5f, 0x44, 0xc8, 0x4c]);
    }

    impl ComInterface for Surface {
        const IID: Guid = Guid::new(0xcafcb56c, 0x6ac3, 0x4889, [0xbb, 0xf9, 0x47, 0xd7, 0x9c, 0xa2, 0xc0, 0x1b]);
    }

    #[test]
    fn the_pointer_asks_its_interface_not_itself() {
        // two smart pointers of the same shape over different interfaces ask for different IIDs
        assert_eq!(ComPtr::<Device>::iid(), Device::IID);
        assert_eq!(ComPtr::<Surface>::iid(), Surface::IID);
        assert_ne!(ComPtr::<Device>::iid(), ComPtr::<Surface>::iid());
        assert!(ComPtr::<Device>::default().is_null());
    }

    #[test]
    fn guids_format_like_com() {
        assert_eq!(Device::IID.to_string(), "{54EC77FA-1377-44E6-8C32-88FD5F44C84C}");
        assert_eq!(Guid::default().to_string(), "{00000000-0000-0000-0000-000000000000}");
    }
}
