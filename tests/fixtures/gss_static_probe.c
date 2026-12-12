/* SPDX-License-Identifier: Apache-2.0
 * Local static-link/API probe. No KDC, password, ticket acquisition or kinit.
 */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <sasl/sasl.h>
#include <sasl/saslplug.h>
#include <gssapi/gssapi.h>
#include <gssapi/gssapi_ext.h>
#include <gssapi/gssapi_krb5.h>
#include <krb5.h>

static void plugin(client_sasl_mechanism_t *m,
                   sasl_info_callback_stage_t stage, void *context) {
    if (stage != SASL_INFO_LIST_START && stage != SASL_INFO_LIST_END && m) {
        puts(m->plug->mech_name);
        if (!strcmp(m->plug->mech_name, "GSSAPI"))
            ++*(int *)context;
    }
}

int main(int argc, char **argv) {
    assert(argc == 2);
    int found = 0;
    assert(sasl_client_init(NULL) == SASL_OK);
    assert(sasl_client_plugin_info(NULL, plugin, &found) == SASL_OK);
    assert(found == 1);

    krb5_context ctx = NULL;
    krb5_principal principal = NULL;
    krb5_ccache cache = NULL;
    assert(krb5_init_context(&ctx) == 0);
    assert(krb5_parse_name(ctx, "static-probe@INVALID.TEST", &principal) == 0);
    assert(krb5_cc_new_unique(ctx, "MEMORY", NULL, &cache) == 0);
    assert(krb5_cc_initialize(ctx, cache, principal) == 0);
    krb5_principal actual = NULL;
    assert(krb5_cc_get_principal(ctx, cache, &actual) == 0);
    assert(krb5_principal_compare(ctx, principal, actual));
    krb5_free_principal(ctx, actual);
    assert(krb5_cc_destroy(ctx, cache) == 0);
    krb5_keytab empty_keytab = NULL;
    char empty_name[] = "MEMORY:kafka-static-probe-empty-keytab";
    assert(krb5_kt_resolve(ctx, empty_name, &empty_keytab) == 0);

    OM_uint32 major, minor;
    gss_name_t name = GSS_C_NO_NAME;
    char text[] = "static-probe@INVALID.TEST";
    gss_buffer_desc buffer = {sizeof(text) - 1, text};
    major = gss_import_name(&minor, &buffer, GSS_KRB5_NT_PRINCIPAL_NAME, &name);
    assert(major == GSS_S_COMPLETE);
    /* MIT otherwise falls back to the process's default client keytab even
     * with an explicit ccache. Hold an empty process-private MEMORY keytab. */
    gss_key_value_element_desc entries[] = {{"ccache", argv[1]},
                                           {"client_keytab", empty_name}};
    gss_key_value_set_desc store = {2, entries};
    gss_OID_set_desc mechanisms = {1, (gss_OID)gss_mech_krb5};
    gss_cred_id_t credential = GSS_C_NO_CREDENTIAL;
    major = gss_acquire_cred_from(&minor, name, 0, &mechanisms, GSS_C_INITIATE,
                                 &store, &credential, NULL, NULL);
    assert(GSS_ERROR(major));
    assert(credential == GSS_C_NO_CREDENTIAL);
    assert(gss_release_name(&minor, &name) == GSS_S_COMPLETE);
    assert(krb5_kt_close(ctx, empty_keytab) == 0);
    krb5_free_principal(ctx, principal);
    krb5_free_context(ctx);
    sasl_done();
    puts("PASS one static Cyrus GSSAPI plugin; native MEMORY lifecycle; missing FILE rejected");
    return 0;
}
