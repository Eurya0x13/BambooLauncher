#ifndef BAMBOO_ZINK_H
#define BAMBOO_ZINK_H

#include "zink_route.h"

typedef struct {
    char renderer[256];
    char vendor[128];
    char version[256];
} GraphicsInfo;

bool bamboo_probe_zink(BambooZinkRoute route, bool legacy, GraphicsInfo *info,
                       const char *log_path);

#endif
