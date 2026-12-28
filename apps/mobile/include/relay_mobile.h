#ifndef RELAY_MOBILE_H
#define RELAY_MOBILE_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
/* All returned strings and buffers must be freed by the matching function. */
char *relay_mobile_generate_identity(void);
char *relay_mobile_open(const char *key, const char *cert, const char *directory);
char *relay_mobile_call(uint64_t handle, const char *command);
void relay_mobile_close(uint64_t handle);
/* Media readers are bound to the session that created them. */
uint8_t *relay_mobile_take(uint64_t handle, const char *session_id, uint32_t kind, size_t *length);
void relay_mobile_free_string(char *ptr);
void relay_mobile_free_bytes(uint8_t *ptr, size_t length);
#ifdef __cplusplus
}
#endif
#endif