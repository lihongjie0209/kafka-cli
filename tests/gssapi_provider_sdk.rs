//! Native GSS provider ownership tests; no KDC authentication is simulated.
#![expect(
    unsafe_code,
    reason = "Exercise the patched C ownership ABI using test-owned allocations and matching callbacks"
)]
use rdkafka::config::ClientConfig;
use rdkafka_sys as sys;
use std::{
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

const unsafe extern "C" fn acquire(
    _: *mut sys::rd_kafka_t,
    _: *const libc::c_char,
    _: *const libc::c_char,
    _: *mut c_void,
    _: *mut *mut c_void,
    _: *mut libc::c_char,
    _: usize,
) -> *mut c_void {
    std::ptr::null_mut()
}
const unsafe extern "C" fn release(_: *mut c_void) {}
unsafe extern "C" fn clone_owner(raw: *mut c_void) -> *mut c_void {
    // SAFETY: only this test's Box<Arc<AtomicUsize>> enters this callback.
    Box::into_raw(Box::new(
        unsafe { &*raw.cast::<Arc<AtomicUsize>>() }.clone(),
    ))
    .cast()
}
unsafe extern "C" fn destroy_owner(raw: *mut c_void) {
    // SAFETY: each successful setter/copy transfers one unique Box here.
    let owner = unsafe { Box::from_raw(raw.cast::<Arc<AtomicUsize>>()) };
    owner.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn native_conf_duplicate_owns_independent_references_and_validates_hook_identity() {
    let destroyed = Arc::new(AtomicUsize::new(0));
    let conf = ClientConfig::new()
        .create_native_config()
        .expect("native config");
    let raw = Box::into_raw(Box::new(destroyed.clone())).cast();
    // SAFETY: callbacks match their owned allocation and are retained through
    // configuration destruction. The acquire callback never returns a handle.
    unsafe {
        assert_eq!(
            sys::rd_kafka_conf_set_gssapi_credential_provider(
                conf.ptr(),
                Some(acquire),
                Some(release),
                raw,
                Some(clone_owner),
                Some(destroy_owner),
            ),
            sys::rd_kafka_resp_err_t::RD_KAFKA_RESP_ERR_NO_ERROR
        );
        assert_eq!(
            sys::rd_kafka_conf_get_gssapi_credential_provider_opaque(
                conf.ptr(),
                Some(acquire),
                Some(release),
                Some(clone_owner),
                Some(destroy_owner),
            ),
            raw
        );
        assert!(
            sys::rd_kafka_conf_get_gssapi_credential_provider_opaque(
                conf.ptr(),
                None,
                Some(release),
                Some(clone_owner),
                Some(destroy_owner),
            )
            .is_null()
        );
    }
    let copy = conf.clone();
    assert_eq!(Arc::strong_count(&destroyed), 3);
    drop(conf);
    assert_eq!(destroyed.load(Ordering::SeqCst), 1);
    drop(copy);
    assert_eq!(destroyed.load(Ordering::SeqCst), 2);
    assert_eq!(Arc::strong_count(&destroyed), 1);
}

#[test]
fn partial_hook_set_is_rejected_without_taking_ownership() {
    let destroyed = Arc::new(AtomicUsize::new(0));
    let conf = ClientConfig::new()
        .create_native_config()
        .expect("native config");
    let raw = Box::into_raw(Box::new(destroyed.clone())).cast();
    // SAFETY: the invalid setter must leave ownership with the caller.
    unsafe {
        assert_eq!(
            sys::rd_kafka_conf_set_gssapi_credential_provider(
                conf.ptr(),
                Some(acquire),
                None,
                raw,
                Some(clone_owner),
                Some(destroy_owner),
            ),
            sys::rd_kafka_resp_err_t::RD_KAFKA_RESP_ERR__INVALID_ARG
        );
        destroy_owner(raw);
    }
    drop(conf);
    assert_eq!(destroyed.load(Ordering::SeqCst), 1);
    assert_eq!(Arc::strong_count(&destroyed), 1);
}

#[test]
fn filtering_provider_state_preserves_explicit_credentials_required_marker() {
    let destroyed = Arc::new(AtomicUsize::new(0));
    let conf = ClientConfig::new()
        .create_native_config()
        .expect("native config");
    let raw = Box::into_raw(Box::new(destroyed.clone())).cast();
    // SAFETY: callback allocations follow the same ownership contract above;
    // the filtered configuration is destroyed exactly once in this scope.
    unsafe {
        assert_eq!(
            sys::rd_kafka_conf_set_gssapi_credential_provider(
                conf.ptr(),
                Some(acquire),
                Some(release),
                raw,
                Some(clone_owner),
                Some(destroy_owner),
            ),
            sys::rd_kafka_resp_err_t::RD_KAFKA_RESP_ERR_NO_ERROR
        );
        let mut filters = [c"gssapi_".as_ptr()];
        let filtered =
            sys::rd_kafka_conf_dup_filter(conf.ptr(), filters.len(), filters.as_mut_ptr());
        assert!(!filtered.is_null());
        let mut value = [0; 16];
        let mut size = value.len();
        let result = sys::rd_kafka_conf_get(
            filtered,
            c"gssapi_native_credentials".as_ptr(),
            value.as_mut_ptr(),
            &raw mut size,
        );
        let required = std::ffi::CStr::from_ptr(value.as_ptr()).to_bytes() == b"true";
        let state = sys::rd_kafka_conf_get_gssapi_credential_provider_opaque(
            filtered,
            Some(acquire),
            Some(release),
            Some(clone_owner),
            Some(destroy_owner),
        );
        sys::rd_kafka_conf_destroy(filtered);
        assert_eq!(result, sys::rd_kafka_conf_res_t::RD_KAFKA_CONF_OK);
        assert!(required);
        assert!(state.is_null());
    }
    drop(conf);
    assert_eq!(destroyed.load(Ordering::SeqCst), 1);
}
