#ifndef BAMBOO_RENDERER_H
#define BAMBOO_RENDERER_H

#include <stdbool.h>

#define BAMBOO_MOBILEGL_LIBRARY "libMobileGL.so"
#define BAMBOO_ZINK_LIBRARY "libEGL_bamboo_zink.so"

typedef struct {
    char renderer[256];
    char vendor[128];
    char version[256];
} GraphicsInfo;

typedef struct {
    const char *id;
    const char *library;
    bool bundled;
} BambooVkDriver;

typedef struct {
    const BambooVkDriver *first;
    const BambooVkDriver *fallback;
} BambooDriverPlan;

typedef enum { BAMBOO_NATIVE_EGL, BAMBOO_KOPPER } BambooPresentRoute;

typedef struct {
    const char *files;
    const char *log;
    bool legacy;
    GraphicsInfo *graphics;
    bool needs_pbuffer;
} BambooRendererContext;

// Optional extension names are resolved on the selected provider's own handle.
typedef struct {
    const char *swap;
    const char *interval;
    const char *observer;
    const char *sample;
} BambooRendererHooks;

typedef struct {
    const BambooVkDriver *driver;
    char failure[160];
} BambooProbeResult;

typedef struct {
    const char *wire;
    const char *name;
    const char *probe_label;
    const char *library;
    const char *trace;
    BambooPresentRoute present;
    BambooRendererHooks hooks;
    bool (*prepare)(const BambooRendererContext *, BambooDriverPlan, BambooProbeResult *);
} BambooGlProvider;

// Selection is immutable after the first context is exposed. Only handoff confirms activity.
typedef struct {
    const BambooGlProvider *provider;
    BambooProbeResult probe;
} BambooRendererSelection;

extern const BambooGlProvider bamboo_default_gl;
const BambooVkDriver *bamboo_vk_driver(const char *id);
bool bamboo_renderer_prepare(const char *wire, const BambooRendererContext *ctx,
                             BambooRendererSelection *out);
void bamboo_select_gl(const BambooGlProvider *provider);
const BambooGlProvider *bamboo_selected_gl(void);
const char *bamboo_glfw_egl_library(void);
bool bamboo_configure_mobilegl(const char *files);

#endif
