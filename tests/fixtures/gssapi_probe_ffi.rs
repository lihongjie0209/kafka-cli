//! Test-only same-instance MIT calls. No dynamic library wrapper or logging.
#![expect(
    unsafe_code,
    reason = "Test-only same-instance MIT ABI and owned credential buffers; each call documents its safety boundary"
)]
use controller_gss_context_prototype::gssapi::{Error, Lease};
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::ptr;
use zeroize::Zeroize;

#[repr(C)]
struct Buffer {
    length: usize,
    value: *mut c_void,
}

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
    fn krb5_init_context(context: *mut *mut c_void) -> i32;
    fn krb5_free_context(context: *mut c_void);
    fn krb5_cc_resolve(context: *mut c_void, name: *const c_char, cache: *mut *mut c_void) -> i32;
    fn krb5_cc_close(context: *mut c_void, cache: *mut c_void) -> i32;
    fn kafka_cli_krb5_cache_tgt_times(
        context: *mut c_void,
        cache: *mut c_void,
        principal: *const c_char,
        now: *mut u32,
        end: *mut u32,
        until: *mut u32,
        renewable: *mut i32,
    ) -> i32;
    fn gss_inquire_cred(
        minor: *mut u32,
        cred: *mut c_void,
        name: *mut *mut c_void,
        lifetime: *mut u32,
        usage: *mut i32,
        mechs: *mut *mut c_void,
    ) -> u32;
    fn gss_display_name(
        minor: *mut u32,
        name: *mut c_void,
        output: *mut Buffer,
        kind: *mut *mut c_void,
    ) -> u32;
    fn gss_release_name(minor: *mut u32, name: *mut *mut c_void) -> u32;
    fn gss_release_buffer(minor: *mut u32, output: *mut Buffer) -> u32;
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

pub struct TgtTimes {
    pub now: u32,
    pub end: u32,
    pub renew_till: u32,
    pub renewable: i32,
}

pub fn read_file_times(path: &Path, principal: &str) -> Result<TgtTimes, Error> {
    let mut value = b"FILE:".to_vec();
    value.extend_from_slice(path.as_os_str().as_encoded_bytes());
    let value = CString::new(value).map_err(|_| Error::InvalidInput)?;
    let principal = CString::new(principal).map_err(|_| Error::InvalidInput)?;
    let (mut context, mut cache) = (ptr::null_mut(), ptr::null_mut());
    let (mut now, mut end, mut until, mut renewable) = (0, 0, 0, 0);
    // SAFETY: this read-only diagnostic has an exclusive private context on
    // this one thread; all cache operations and teardown are sequential.
    let code = unsafe {
        let mut code = krb5_init_context(&raw mut context);
        if code == 0 {
            code = krb5_cc_resolve(context, value.as_ptr(), &raw mut cache);
        }
        if code == 0 {
            code = kafka_cli_krb5_cache_tgt_times(
                context,
                cache,
                principal.as_ptr(),
                &raw mut now,
                &raw mut end,
                &raw mut until,
                &raw mut renewable,
            );
        }
        if !cache.is_null() {
            krb5_cc_close(context, cache);
        }
        if !context.is_null() {
            krb5_free_context(context);
        }
        code
    };
    if code != 0 {
        return Err(Error::Kerberos {
            operation: "probe_file_tgt_times",
            code,
        });
    }
    Ok(TgtTimes {
        now,
        end,
        renew_till: until,
        renewable,
    })
}
pub fn print_file_times(path: &Path, principal: &str) -> Result<(), Error> {
    let TgtTimes {
        now,
        end,
        renew_till,
        renewable,
    } = read_file_times(path, principal)?;
    println!(
        "GSS_TGT_TIMES {{\"now\":{now},\"end\":{end},\"renew_till\":{renew_till},\"renewable\":{renewable}}}"
    );
    Ok(())
}

pub fn identity_lifetime(lease: &Lease, expected: &str) -> Result<u32, Error> {
    let mut name = ptr::null_mut();
    let mut lifetime = 0;
    let mut minor = 0;
    // SAFETY: the borrowed Lease pins a same-instance real MIT credential.
    let major = unsafe {
        gss_inquire_cred(
            &raw mut minor,
            lease.as_raw(),
            &raw mut name,
            &raw mut lifetime,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if major != 0 {
        let failure_minor = minor;
        if !name.is_null() {
            // SAFETY: release any partial name output before returning failure.
            unsafe {
                gss_release_name(&raw mut minor, &raw mut name);
            }
        }
        return Err(Error::Gss {
            operation: "probe_inquire_identity",
            major,
            minor: failure_minor,
        });
    }
    let mut output = Buffer {
        length: 0,
        value: ptr::null_mut(),
    };
    // SAFETY: MIT owns the queried name/output, both released on all paths.
    let major = unsafe { gss_display_name(&raw mut minor, name, &raw mut output, ptr::null_mut()) };
    let failure_minor = minor;
    let matched = major == 0
        && !output.value.is_null()
        && output.length == expected.len()
        && unsafe { std::slice::from_raw_parts(output.value.cast::<u8>(), output.length) }
            == expected.as_bytes();
    unsafe {
        if !output.value.is_null() {
            if output.length <= 16 * 1024 {
                std::slice::from_raw_parts_mut(output.value.cast::<u8>(), output.length).zeroize();
            }
            gss_release_buffer(&raw mut minor, &raw mut output);
        }
        if !name.is_null() {
            gss_release_name(&raw mut minor, &raw mut name);
        }
    }
    if major != 0 {
        return Err(Error::Gss {
            operation: "probe_display_identity",
            major,
            minor: failure_minor,
        });
    }
    if !matched || lifetime == 0 {
        return Err(Error::InvalidInput);
    }
    Ok(lifetime)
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
