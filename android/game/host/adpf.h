#ifndef BAMBOO_GAME_ADPF_H
#define BAMBOO_GAME_ADPF_H

#include <stdbool.h>
#include <stdint.h>

void bamboo_adpf_set_foreground(bool foreground, uint64_t revision);
void bamboo_adpf_frame_complete(int64_t target_ns, bool focused);
void bamboo_adpf_note_sleep(int64_t sleep_ns);
void bamboo_adpf_reset_frame(void);
// A GLFW window can be recreated while the Activity remains in the foreground.
void bamboo_adpf_reset_session(void);

#endif
