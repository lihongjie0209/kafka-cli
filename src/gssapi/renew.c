/* SPDX-License-Identifier: Apache-2.0
 * Thin public-MIT-API bridge; no Rust view of krb5_creds/principal layouts.
 */
#include "renew.h"
#include <errno.h>
#include <krb5.h>
#include <string.h>

static krb5_error_code home_tgt(krb5_context ctx, krb5_principal client,
                                krb5_principal *server) {
    const krb5_data *realm = krb5_princ_realm(ctx, client);
    if (realm->length == 0 || realm->data == NULL)
        return EINVAL;
    return krb5_build_principal_ext(ctx, server, realm->length, realm->data,
                                   (unsigned int)KRB5_TGS_NAME_SIZE,
                                   KRB5_TGS_NAME, realm->length, realm->data,
                                   (unsigned int)0);
}

static krb5_error_code matching_cache_client(krb5_context ctx, krb5_ccache cache,
                                            krb5_principal expected) {
    krb5_principal actual = NULL;
    krb5_error_code code = krb5_cc_get_principal(ctx, cache, &actual);
    if (code == 0 && (actual == NULL ||
                     !krb5_principal_compare(ctx, expected, actual)))
        code = KRB5_PRINC_NOMATCH;
    krb5_free_principal(ctx, actual);
    return code;
}

int32_t kafka_cli_krb5_cache_tgt_times(void *raw_ctx, void *raw_cache,
                                    const char *principal, uint32_t *now,
                                    uint32_t *end, uint32_t *renew_till,
                                    int *renewable) {
    krb5_context ctx = (krb5_context)raw_ctx;
    krb5_ccache cache = (krb5_ccache)raw_cache;
    krb5_principal client = NULL, server = NULL;
    krb5_creds match = {0}, found = {0};
    krb5_timestamp current = 0;
    krb5_error_code code;
    if (now) *now = 0;
    if (end) *end = 0;
    if (renew_till) *renew_till = 0;
    if (renewable) *renewable = 0;
    if (!ctx || !cache || !principal || !now || !end || !renew_till || !renewable)
        return EINVAL;
    code = krb5_parse_name(ctx, principal, &client);
    if (code != 0) goto cleanup;
    code = matching_cache_client(ctx, cache, client);
    if (code != 0) goto cleanup;
    code = home_tgt(ctx, client, &server);
    if (code != 0) goto cleanup;
    match.client = client;
    match.server = server;
    code = krb5_cc_retrieve_cred(ctx, cache, KRB5_TC_SUPPORTED_KTYPES,
                                 &match, &found);
    if (code != 0) goto cleanup;
    if (!found.client || !found.server ||
        !krb5_principal_compare(ctx, client, found.client) ||
        !krb5_principal_compare(ctx, server, found.server)) {
        code = KRB5_PRINC_NOMATCH;
        goto cleanup;
    }
    code = krb5_timeofday(ctx, &current);
    if (code != 0) goto cleanup;
    *now = (uint32_t)current;
    *end = (uint32_t)found.times.endtime;
    *renew_till = (uint32_t)found.times.renew_till;
    *renewable = (found.ticket_flags & TKT_FLG_RENEWABLE) != 0;
cleanup:
    krb5_free_cred_contents(ctx, &found);
    krb5_free_principal(ctx, server);
    krb5_free_principal(ctx, client);
    return (int32_t)code;
}

static krb5_error_code fresh_memory(krb5_context ctx, krb5_ccache source,
                                    krb5_ccache destination) {
    const char *type = krb5_cc_get_type(ctx, destination);
    const char *source_type = krb5_cc_get_type(ctx, source);
    const char *name = krb5_cc_get_name(ctx, destination);
    const char *source_name = krb5_cc_get_name(ctx, source);
    krb5_principal existing = NULL;
    krb5_cc_cursor cursor;
    krb5_creds entry = {0};
    krb5_error_code code, close_code;
    if (!type || strcmp(type, "MEMORY") != 0 || !name || !source_type || !source_name)
        return EINVAL;
    if (source == destination || (strcmp(type, source_type) == 0 &&
                                 strcmp(name, source_name) == 0))
        return EINVAL;
    code = krb5_cc_get_principal(ctx, destination, &existing);
    krb5_free_principal(ctx, existing);
    if (code == 0) return EINVAL;
    if (code != KRB5_FCC_NOFILE) return code;
    /* A cache with credentials but no default principal is not fresh either. */
    code = krb5_cc_start_seq_get(ctx, destination, &cursor);
    if (code != 0) return code;
    code = krb5_cc_next_cred(ctx, destination, &cursor, &entry);
    close_code = krb5_cc_end_seq_get(ctx, destination, &cursor);
    krb5_free_cred_contents(ctx, &entry);
    if (code == 0) return EINVAL;
    if (code != KRB5_CC_END) return code;
    return close_code;
}

int32_t kafka_cli_krb5_renew_cache(void *raw_ctx, void *raw_source,
                                void *raw_destination, const char *principal) {
    krb5_context ctx = (krb5_context)raw_ctx;
    krb5_ccache source = (krb5_ccache)raw_source;
    krb5_ccache destination = (krb5_ccache)raw_destination;
    krb5_principal client = NULL, server = NULL;
    krb5_creds renewed = {0};
    krb5_error_code code;
    if (!ctx || !source || !destination || !principal) return EINVAL;
    code = fresh_memory(ctx, source, destination);
    if (code != 0) goto cleanup;
    code = krb5_parse_name(ctx, principal, &client);
    if (code != 0) goto cleanup;
    code = matching_cache_client(ctx, source, client);
    if (code != 0) goto cleanup;
    code = home_tgt(ctx, client, &server);
    if (code != 0) goto cleanup;
    code = krb5_get_renewed_creds(ctx, &renewed, client, source, NULL);
    if (code != 0) goto cleanup;
    if (!renewed.client || !renewed.server ||
        !krb5_principal_compare(ctx, client, renewed.client) ||
        !krb5_principal_compare(ctx, server, renewed.server)) {
        code = KRB5_PRINC_NOMATCH;
        goto cleanup;
    }
    code = krb5_cc_initialize(ctx, destination, client);
    if (code != 0) goto cleanup;
    code = krb5_cc_store_cred(ctx, destination, &renewed);
cleanup:
    krb5_free_cred_contents(ctx, &renewed);
    krb5_free_principal(ctx, server);
    krb5_free_principal(ctx, client);
    return (int32_t)code;
}
