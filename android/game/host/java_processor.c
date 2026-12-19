#include "host.h"

#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <sys/file.h>
#include <unistd.h>

int main(int argc, char **argv) {
    enum { PROGRAM, JAVA_HOME, LIBRARIES, STAGE, CLASSPATH, MAIN_CLASS, FIRST_ARG };
    if (argc < FIRST_ARG || argc - FIRST_ARG > BAMBOO_MAX_GAME_ARGS) {
        fputs("Invalid Java processor arguments\n", stderr);
        return 1;
    }

    char lock_path[PATH_MAX];
    if (snprintf(lock_path, sizeof(lock_path), "%s/../.lock",
                 argv[JAVA_HOME]) >= (int)sizeof(lock_path)) {
        fputs("Java runtime lock path is too long\n", stderr);
        return 1;
    }

    int lock = open(lock_path, O_RDONLY | O_CLOEXEC);
    if (lock < 0 || flock(lock, LOCK_SH | LOCK_NB) != 0 || access(argv[JAVA_HOME], F_OK) != 0) {
        fputs("Java runtime is unavailable or being updated\n", stderr);
        return 1;
    }

    const char *options[] = {"-Djava.awt.headless=true"};
    int result = bamboo_run_java(argv[JAVA_HOME], argv[LIBRARIES], argv[CLASSPATH],
                                 argv[STAGE], "", argv[MAIN_CLASS], options, 1,
                                 (const char *const *)&argv[FIRST_ARG], argc - FIRST_ARG,
                                 NULL, NULL, true, -1);
    close(lock);

    return result;
}
