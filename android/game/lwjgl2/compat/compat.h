#ifndef BAMBOO_LEGACY_GL_COMPAT_H
#define BAMBOO_LEGACY_GL_COMPAT_H

#include <stdbool.h>

typedef void (*BambooLegacyGlProc)(void);
typedef BambooLegacyGlProc (*BambooLegacyGlResolver)(const char *name);

// Bind only after EGL has made the host's Context current. Pass NULL to suspend it.
bool bambooLegacyGlBind(void *context, BambooLegacyGlResolver resolve);
void bambooLegacyGlDestroy(void *context);
BambooLegacyGlProc bambooLegacyGlGetProcAddress(const char *name);

#endif
