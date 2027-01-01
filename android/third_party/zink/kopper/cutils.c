// SPDX-License-Identifier: MIT
// App-local subset used by the optional Kopper EGL and Gallium libraries.
#include <stdint.h>
#include <string.h>
#include <sys/system_properties.h>

int property_get(const char *key, char *value, const char *fallback) {
    int length = __system_property_get(key, value);
    if (length > 0) return length;

    strlcpy(value, fallback ? fallback : "", PROP_VALUE_MAX);
    return (int)strlen(value);
}

// No private Android tracing API is needed when the trace mask is empty.
uint64_t atrace_get_enabled_tags(void) {
    return 0;
}

void atrace_begin_body(const char *name) {
    (void)name;
}

void atrace_end_body(void) {}
