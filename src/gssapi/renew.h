/* SPDX-License-Identifier: Apache-2.0 */
#ifndef KAFKA_CLI_GSSAPI_RENEW_H
#define KAFKA_CLI_GSSAPI_RENEW_H
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ctx/cache are valid borrowed MIT handles. principal is NUL-terminated.
 * All output pointers are required; outputs are zeroed on error. Success
 * reports unsigned Kerberos timestamp bits (seconds) and renewable as 0/1.
 * Matches exactly client and krbtgt/CLIENT_REALM@CLIENT_REALM, not a service
 * ticket or cross-realm TGT. Source credentials are never initialized/stored.
 * Returns 0, a native MIT error code, or EINVAL for invalid arguments.
 */
int32_t kafka_cli_krb5_cache_tgt_times(void *ctx, void *cache,
                                    const char *principal, uint32_t *now,
                                    uint32_t *end, uint32_t *renew_till,
                                    int *renewable);

/* Synchronous KDC request using the source TGT. Both handles/context remain
 * caller-owned and must stay alive. Destination must be an exclusive, fresh,
 * uninitialized MEMORY cache (normally cc_new_unique), different from source
 * by handle AND backend/name. FILE and other destination types are rejected.
 * No source initialize/store, default cache mutation, legacy renewal API,
 * external command or layout guessed outside the public MIT headers is used.
 * A renewed client/server mismatch is rejected before destination writes.
 * On failure the caller must discard/destroy fresh_destination; it may be
 * initialized if store failed. Publish a new generation only after success.
 * Caller serializes cache ownership and runs blocking KDC work on its worker.
 */
int32_t kafka_cli_krb5_renew_cache(void *ctx, void *source,
                                void *fresh_destination,
                                const char *principal);

#ifdef __cplusplus
}
#endif
#endif
