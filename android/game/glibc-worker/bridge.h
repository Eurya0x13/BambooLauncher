#pragma once

#include "host_bridge.h"

#if !BAMBOO_GLIBC_BORROWED
int bamboo_start_guest(JNIEnv *env, char *loader, char *service, const char *library_path,
                       struct gw_host_bridge_config *bridge);
#endif

JNIEXPORT jint JNICALL Java_dev_bamboo_game_GlibcWorker_initialize(
    JNIEnv *, jclass, jstring, jstring, jstring, jstring, jstring);
