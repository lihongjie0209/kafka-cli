//! Private MIT krb5 1.22.3 ABI. Link these symbols to the SAME static MIT
//! instance as Cyrus; this module deliberately has no dynamic #[link] wrapper.
use std::ffi::{c_char, c_int, c_void};

pub type Handle = *mut c_void;
#[repr(C)]
pub struct Buffer {
    pub length: usize,
    pub value: Handle,
}
#[repr(C)]
pub struct Oid {
    pub length: u32,
    pub elements: Handle,
}
#[repr(C)]
pub struct OidSet {
    pub count: usize,
    pub elements: *mut Oid,
}
#[repr(C)]
pub struct Pair {
    pub key: *const c_char,
    pub value: *const c_char,
}
#[repr(C)]
pub struct Store {
    pub count: u32,
    pub elements: *mut Pair,
}

unsafe extern "C" {
    pub fn kafka_cli_krb5_cache_tgt_times(
        context: Handle,
        cache: Handle,
        principal: *const c_char,
        now: *mut u32,
        end: *mut u32,
        renew_till: *mut u32,
        renewable: *mut c_int,
    ) -> i32;
    pub fn kafka_cli_krb5_renew_cache(
        context: Handle,
        source: Handle,
        fresh: Handle,
        principal: *const c_char,
    ) -> i32;
    pub fn gss_unwrap(
        minor: *mut u32,
        context: Handle,
        input: *const Buffer,
        output: *mut Buffer,
        confidential: *mut c_int,
        qop: *mut u32,
    ) -> u32;
    pub fn gss_wrap(
        minor: *mut u32,
        context: Handle,
        confidential: c_int,
        qop: u32,
        input: *const Buffer,
        conf_state: *mut c_int,
        output: *mut Buffer,
    ) -> u32;
    pub fn gss_compare_name(
        minor: *mut u32,
        first: Handle,
        second: Handle,
        equal: *mut c_int,
    ) -> u32;
    pub fn gss_import_name(
        minor: *mut u32,
        input: *const Buffer,
        kind: *const Oid,
        name: *mut Handle,
    ) -> u32;
    pub fn gss_release_name(minor: *mut u32, name: *mut Handle) -> u32;
    pub fn gss_release_cred(minor: *mut u32, cred: *mut Handle) -> u32;
    pub fn gss_init_sec_context(
        minor: *mut u32,
        cred: Handle,
        context: *mut Handle,
        target: Handle,
        mech: *const Oid,
        flags: u32,
        lifetime: u32,
        bindings: Handle,
        input: *const Buffer,
        actual: *mut *mut Oid,
        output: *mut Buffer,
        ret_flags: *mut u32,
        time_rec: *mut u32,
    ) -> u32;
    pub fn gss_delete_sec_context(
        minor: *mut u32,
        context: *mut Handle,
        output: *mut Buffer,
    ) -> u32;
    pub fn gss_release_buffer(minor: *mut u32, buffer: *mut Buffer) -> u32;
    pub fn gss_acquire_cred_from(
        minor: *mut u32,
        name: Handle,
        time: u32,
        mechs: *const OidSet,
        usage: c_int,
        store: *const Store,
        cred: *mut Handle,
        actual: *mut *mut OidSet,
        lifetime: *mut u32,
    ) -> u32;
    pub fn gss_inquire_cred(
        minor: *mut u32,
        cred: Handle,
        name: *mut Handle,
        lifetime: *mut u32,
        usage: *mut c_int,
        mechs: *mut *mut OidSet,
    ) -> u32;
    pub fn krb5_init_context(context: *mut Handle) -> i32;
    pub fn krb5_free_context(context: Handle);
    #[cfg(test)]
    pub fn krb5_parse_name(context: Handle, name: *const c_char, principal: *mut Handle) -> i32;
    pub fn krb5_cc_new_unique(
        context: Handle,
        kind: *const c_char,
        hint: *const c_char,
        cache: *mut Handle,
    ) -> i32;
    pub fn krb5_cc_get_name(context: Handle, cache: Handle) -> *const c_char;
    pub fn krb5_cc_resolve(context: Handle, name: *const c_char, cache: *mut Handle) -> i32;
    pub fn krb5_cc_get_principal(context: Handle, cache: Handle, principal: *mut Handle) -> i32;
    pub fn krb5_cc_initialize(context: Handle, cache: Handle, principal: Handle) -> i32;
    pub fn krb5_cc_copy_creds(context: Handle, source: Handle, destination: Handle) -> i32;
    pub fn krb5_free_principal(context: Handle, principal: Handle);
    pub fn krb5_cc_close(context: Handle, cache: Handle) -> i32;
    pub fn krb5_cc_destroy(context: Handle, cache: Handle) -> i32;
}
