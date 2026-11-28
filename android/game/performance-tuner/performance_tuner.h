#ifndef BAMBOO_PERFORMANCE_TUNER_H
#define BAMBOO_PERFORMANCE_TUNER_H

#include <stdbool.h>

#if BAMBOO_ANDROID_PERFORMANCE_TUNER
struct ANativeActivity;
void bamboo_performance_tuner_start(struct ANativeActivity *activity, bool swappy);
void bamboo_performance_tuner_stop(void);
void bamboo_performance_tuner_begin_swap(void);
void bamboo_performance_tuner_end_swap(bool succeeded, bool swappy);
void bamboo_performance_tuner_reset_interval(void);
#endif

#endif
