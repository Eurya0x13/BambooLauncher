#ifndef BAMBOO_MOD_THREAD_ROLES_H
#define BAMBOO_MOD_THREAD_ROLES_H

#include "../thread_sched.h"
#include <string.h>

// Linux comm carries at most 15 bytes. Match a specific job, never a whole
// mod. Only classify the thread here; the host owns all scheduler calls.
typedef struct {
    const char *name;
    enum { MOD_EXACT, MOD_PREFIX } match;
    BambooThreadRole role;
} BambooModThreadRule;

static inline BambooThreadRole bamboo_mod_thread_role(const char *name) {
    static const BambooModThreadRule rules[] = {
#include "distant_horizons.inc"
#include "sodium.inc"
#include "c2me.inc"
#include "chunky.inc"
    };
    for (size_t i = 0; i < sizeof(rules) / sizeof(rules[0]); ++i) {
        const BambooModThreadRule *rule = &rules[i];
        const int diff = rule->match == MOD_EXACT ? strcmp(name, rule->name)
                                                  : strncmp(name, rule->name, strlen(rule->name));
        if (diff == 0) return rule->role;
    }
    return BAMBOO_THREAD_OTHER;
}

#endif
