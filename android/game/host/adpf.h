#ifndef BAMBOO_GAME_ADPF_H
#define BAMBOO_GAME_ADPF_H

#include <stdbool.h>
#include <stdint.h>

void bamboo_adpf_set_foreground(bool foreground, uint64_t revision);
// Single consumer (BambooSched). 1000 = one frame budget, 0 = no new data.
unsigned bamboo_adpf_frame_pressure(void);
// Accepted onscreen present without a measured work interval (Vulkan).
void bamboo_adpf_presented(void);
// Call after an accepted swap. work_end_ns is CLOCK_MONOTONIC at swap entry.
void bamboo_adpf_frame_complete(int64_t target_ns, int64_t work_end_ns, int64_t cpu_end_ns,
                                bool focused);
void bamboo_adpf_vulkan_complete(int refresh_millihz, int64_t work_end_ns, int64_t cpu_end_ns);
void bamboo_adpf_scene(unsigned scene);
int64_t bamboo_adpf_cpu_time(void);
void bamboo_adpf_note_sleep(int64_t sleep_ns, int64_t cpu_start_ns);
void bamboo_adpf_reset_frame(void);
// A GLFW window can be recreated while the Activity remains in the foreground.
void bamboo_adpf_reset_session(void);

#endif
