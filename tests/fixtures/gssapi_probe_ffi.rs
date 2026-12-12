//! Test-only same-instance MIT calls. No dynamic library wrapper or logging.
use controller_gss_context_prototype::gssapi::{Error, Lease};
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::ptr;

#[repr(C)]
struct Oid {
    length: u32,
    elements: *mut c_void,
}
#[repr(C)]
struct Pair {
    key: *const c_char,
    value: *const c_char,
}
#[repr(C)]
struct Store {
    count: u32,
    elements: *mut Pair,
}
unsafe extern "C" {
    fn gss_store_cred_into(
        minor: *mut u32,
        credential: *mut c_void,
        usage: i32,
        mechanism: *const Oid,
        overwrite: u32,
        default: u32,
        store: *const Store,
        stored: *mut *mut c_void,
        actual_usage: *mut i32,
    ) -> u32;
}

pub fn export_file(lease: &Lease, path: &Path) -> Result<(), Error> {
    if path.exists() {
        return Err(Error::InvalidInput);
    }
    let mut value = b"FILE:".to_vec();
    value.extend_from_slice(path.as_os_str().as_encoded_bytes());
    let value = CString::new(value).map_err(|_| Error::InvalidInput)?;
    let mut pair = Pair {
        key: c"ccache".as_ptr(),
        value: value.as_ptr(),
    };
    let store = Store {
        count: 1,
        elements: &raw mut pair,
    };
    let mut bytes: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 1, 2, 2];
    let mechanism = Oid {
        length: 9,
        elements: bytes.as_mut_ptr().cast(),
    };
    let mut minor = 0;
    // SAFETY: Lease pins a real credential from the same static MIT instance.
    // Caller supplies a dedicated absent test file. All store input remains
    // live through C; INITIATE only, default_cred=false (never switch defaults).
    let major = unsafe {
        gss_store_cred_into(
            &raw mut minor,
            lease.as_raw(),
            1,
            &raw const mechanism,
            1,
            0,
            &raw const store,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if major != 0 {
        return Err(Error::Gss {
            operation: "probe_store_owned_file",
            major,
            minor,
        });
    }
    Ok(())
}
