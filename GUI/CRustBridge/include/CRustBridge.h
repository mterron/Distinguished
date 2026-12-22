#ifndef CRUSTBRIDGE_H
#define CRUSTBRIDGE_H
#include <stdint.h>
#include <stdbool.h>

char *dl_query(const char *server, const char *user, const char *password,
               const char *base, const char *filter, int32_t scope,
               int32_t page_size, int32_t max_entries);
char *dl_page_start(const char *server, const char *user, const char *password,
                    const char *base, int32_t size);
char *dl_page_next(uint64_t session);
void dl_page_close(uint64_t session);
void dl_set_tls_exception(const char *server, const char *user, bool enabled);
char *dl_decode_attribute(const char *name, const char *value, const char *syntax);
char *dl_load_schema(const char *server, const char *user, const char *password);
char *dl_read_entry(const char *server, const char *user, const char *password, const char *dn);
void dl_disconnect(const char *server, const char *user);
char *dl_profiles_load(void);
char *dl_profiles_save(const char *json);
void dl_free(char *ptr);
#endif
