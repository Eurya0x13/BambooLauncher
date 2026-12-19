#include <stdbool.h>
static inline bool ATrace_isEnabled(void) {
    return false;
}

static inline void ATrace_beginSection(const char *name) {
    (void)name;
}

static inline void ATrace_endSection(void) {}
