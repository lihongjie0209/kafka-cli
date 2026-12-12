/* Compile against the SAME MIT 1.22.3 headers as the static Cyrus provider.
 * No library is loaded here. Function pointer assignments check C prototypes;
 * printed layouts are compared with Rust's private #[repr(C)] structs. */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <gssapi/gssapi.h>
#include <gssapi/gssapi_ext.h>
#include <krb5.h>

_Static_assert(sizeof(OM_uint32) == sizeof(uint32_t), "OM_uint32");
_Static_assert(sizeof(gss_cred_usage_t) == sizeof(int), "cred usage");
_Static_assert(sizeof(krb5_error_code) == sizeof(int32_t), "krb5 error");
_Static_assert(sizeof(((gss_OID_set_desc *)0)->count) == sizeof(size_t), "OID set count");
_Static_assert(sizeof(((gss_key_value_set_desc *)0)->count) == sizeof(uint32_t), "store count");

int main(void) {
    OM_uint32 (*acquire)(OM_uint32 *, gss_name_t, OM_uint32, gss_OID_set,
                        gss_cred_usage_t, gss_const_key_value_set_t,
                        gss_cred_id_t *, gss_OID_set *, OM_uint32 *) = gss_acquire_cred_from;
    OM_uint32 (*inquire)(OM_uint32 *, gss_cred_id_t, gss_name_t *, OM_uint32 *,
                        gss_cred_usage_t *, gss_OID_set *) = gss_inquire_cred;
    OM_uint32 (*init)(OM_uint32 *, gss_cred_id_t, gss_ctx_id_t *, gss_name_t,
                     gss_OID, OM_uint32, OM_uint32, gss_channel_bindings_t,
                     gss_buffer_t, gss_OID *, gss_buffer_t, OM_uint32 *,
                     OM_uint32 *) = gss_init_sec_context;
    OM_uint32 (*unwrap)(OM_uint32 *, gss_ctx_id_t, gss_buffer_t, gss_buffer_t,
                       int *, gss_qop_t *) = gss_unwrap;
    OM_uint32 (*wrap)(OM_uint32 *, gss_ctx_id_t, int, gss_qop_t, gss_buffer_t,
                     int *, gss_buffer_t) = gss_wrap;
    OM_uint32 (*remove_context)(OM_uint32 *, gss_ctx_id_t *, gss_buffer_t) = gss_delete_sec_context;
    (void)acquire;
    (void)inquire;
    (void)init;
    (void)unwrap;
    (void)wrap;
    (void)remove_context;
    printf("buffer=%zu/%zu oid=%zu/%zu oidset=%zu/%zu pair=%zu/%zu store=%zu/%zu\n",
           sizeof(gss_buffer_desc), offsetof(gss_buffer_desc, value),
           sizeof(gss_OID_desc), offsetof(gss_OID_desc, elements),
           sizeof(gss_OID_set_desc), offsetof(gss_OID_set_desc, elements),
           sizeof(gss_key_value_element_desc), offsetof(gss_key_value_element_desc, value),
           sizeof(gss_key_value_set_desc), offsetof(gss_key_value_set_desc, elements));
    return 0;
}
