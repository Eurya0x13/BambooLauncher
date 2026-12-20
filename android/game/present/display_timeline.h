#ifndef BAMBOO_DISPLAY_TIMELINE_H
#define BAMBOO_DISPLAY_TIMELINE_H

#include "frame_schedule.h"

enum { BAMBOO_DISPLAY_SLOTS = 32 };

// NativeActivity looper, foreground only. The game thread can copy the latest slots.
void bamboo_observe_display(bool foreground);
// Releases looper-bound state before the NativeActivity thread exits.
void bamboo_detach_display_timeline(void);
#if BAMBOO_ANDROID_DEADLINE_PACING
// Wakes the NativeActivity looper only when the render thread's demand changes.
void bamboo_request_display_timeline(bool requested);
#endif
size_t bamboo_display_slots(BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS]);
int64_t bamboo_monotonic_ns(void);

#endif
