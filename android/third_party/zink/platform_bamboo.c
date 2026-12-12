// SPDX-License-Identifier: MIT
// App-private Mesa platform. Follow Mesa's platform_x11 Kopper contract for
// windows and its surfaceless pbuffer contract for SDL's hidden windows.
// Vulkan WSI is the sole producer on the ANativeWindow throughout its lifetime.
#include <stdlib.h>
#include <string.h>
#include <android/native_window.h>
#include <vulkan/vulkan.h>
#include <vulkan/vulkan_android.h>
#include "egl_dri2.h"
#include "dri_util.h"
#include "dri_screen.h"
#include "main/mtypes.h"

static void surface_info(void *data, struct kopper_loader_info *info)
{
   struct dri2_egl_surface *s = data;
   if (!s->window)
      return;
   VkAndroidSurfaceCreateInfoKHR ci = {
      .sType = VK_STRUCTURE_TYPE_ANDROID_SURFACE_CREATE_INFO_KHR,
      .window = s->window,
   };
   static_assert(sizeof(ci) <= sizeof(info->bos), "Kopper surface storage");
   memcpy(&info->bos, &ci, sizeof(ci));
   info->present_opaque = true;
}

static void drawable_size(struct dri_drawable *draw, int *w, int *h, void *data)
{
   struct dri2_egl_surface *s = data;
   *w = s->window ? ANativeWindow_getWidth(s->window) : s->base.Width;
   *h = s->window ? ANativeWindow_getHeight(s->window) : s->base.Height;
}

static unsigned capability(void *data, enum dri_loader_cap cap)
{
   return cap == DRI_LOADER_CAP_RGBA_ORDERING;
}

static const __DRIkopperLoaderExtension loader = {
   .SetSurfaceCreateInfo = surface_info,
   .GetDrawableInfo = drawable_size,
   .getCapability = capability,
};

static const struct dri_loader_funcs funcs = {
   .image_lookup = &image_lookup_extension,
   .kopper = &loader,
};

static _EGLSurface *create_surface(_EGLDisplay *dpy, _EGLConfig *config,
                                  void *window, const EGLint *attrs)
{
   struct dri2_egl_surface *s = calloc(1, sizeof(*s));
   if (!s) {
      _eglError(EGL_BAD_ALLOC, "Bamboo drawable");
      return NULL;
   }
   EGLint type = window ? EGL_WINDOW_BIT : EGL_PBUFFER_BIT;
   if (!dri2_init_surface(&s->base, dpy, type, config, attrs, false, window)) {
      free(s);
      return NULL;
   }
   s->window = window;
   if (window)
      drawable_size(NULL, &s->base.Width, &s->base.Height, s);
   const struct dri_config *cfg = dri2_get_dri_config(dri2_egl_config(config), type, s->base.GLColorspace);
   if (!cfg || !dri2_create_drawable(dri2_egl_display(dpy), cfg, s, s)) {
      if (!cfg)
         _eglError(EGL_BAD_MATCH, "Bamboo surface config");
      dri2_fini_surface(&s->base);
      free(s);
      return NULL;
   }
   if (window)
      ANativeWindow_acquire(window);
   return &s->base;
}

static _EGLSurface *create_pbuffer(_EGLDisplay *dpy, _EGLConfig *cfg, const EGLint *attrs)
{
   return create_surface(dpy, cfg, NULL, attrs);
}

static EGLBoolean destroy_surface(_EGLDisplay *dpy, _EGLSurface *surface)
{
   struct dri2_egl_surface *s = dri2_egl_surface(surface);
   driDestroyDrawable(s->dri_drawable);
   if (s->window)
      ANativeWindow_release(s->window);
   dri2_fini_surface(surface);
   free(s);
   return EGL_TRUE;
}

static EGLBoolean interval(_EGLDisplay *dpy, _EGLSurface *surface, EGLint value)
{
   struct dri2_egl_surface *s = dri2_egl_surface(surface);
   if (s->window)
      kopperSetSwapInterval(s->dri_drawable, value);
   surface->SwapInterval = value;
   return EGL_TRUE;
}

static EGLBoolean swap(_EGLDisplay *dpy, _EGLSurface *surface, const EGLint *rects, EGLint count)
{
   struct dri2_egl_surface *s = dri2_egl_surface(surface);
   if (!s->window)
      return EGL_TRUE;
   if (kopperSwapBuffers(s->dri_drawable, __DRI2_FLUSH_CONTEXT | __DRI2_FLUSH_INVALIDATE_ANCILLARY,
                         count, rects) < 0)
      return _eglError(EGL_BAD_SURFACE, "Bamboo swapchain");
   kopperQuerySurfaceSize(s->dri_drawable, &surface->Width, &surface->Height);
   return EGL_TRUE;
}

static const struct dri2_egl_display_vtbl vtbl = {
   .create_window_surface = create_surface,
   .create_pbuffer_surface = create_pbuffer,
   .destroy_surface = destroy_surface,
   .create_image = dri2_create_image_khr,
   .swap_interval = interval,
   .swap_buffers = swap,
};

EGLBoolean dri2_initialize_android(_EGLDisplay *disp)
{
   struct dri2_egl_display *dpy = dri2_egl_display(disp);
   dpy->fd_render_gpu = dpy->fd_display_gpu = -1;
   dpy->loader_funcs = &funcs;
   dpy->driver_name = strdup("zink");
   dpy->kopper = true;
   // The APK has no DRM node. Select Mesa's fd-less EGL device as on X11 Kopper.
   if (!dpy->driver_name || !dri2_setup_device(disp, true) || !dri2_create_screen(disp))
      return EGL_FALSE;
   dri2_setup_screen(disp);
   dri2_setup_swap_interval(disp, 1);
   const EGLint attrs[] = {EGL_NATIVE_VISUAL_ID, WINDOW_FORMAT_RGBA_8888,
                           EGL_NATIVE_VISUAL_TYPE, WINDOW_FORMAT_RGBA_8888, EGL_NONE};
   for (unsigned i = 0; dpy->driver_configs[i]; ++i) {
      const struct gl_config *cfg = (const struct gl_config *)dpy->driver_configs[i];
      if (util_format_linear(cfg->color_format) == PIPE_FORMAT_RGBA8888_UNORM)
         dri2_add_config(disp, dpy->driver_configs[i], EGL_WINDOW_BIT | EGL_PBUFFER_BIT, attrs);
   }
   dpy->vtbl = &vtbl;
   return EGL_TRUE;
}

// LWJGL's Linux OpenGL provider looks up the GLX resolver even when GLFW uses EGL.
PUBLIC __eglMustCastToProperFunctionPointerType glXGetProcAddress(const unsigned char *name);
PUBLIC __eglMustCastToProperFunctionPointerType glXGetProcAddressARB(const unsigned char *name);

PUBLIC __eglMustCastToProperFunctionPointerType glXGetProcAddress(const unsigned char *name)
{
   return eglGetProcAddress((const char *)name);
}

PUBLIC __eglMustCastToProperFunctionPointerType glXGetProcAddressARB(const unsigned char *name)
{
   return glXGetProcAddress(name);
}
