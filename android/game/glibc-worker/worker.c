#include "bridge.h"
#include "loader_image.h"
#include "internal/protocol.h"

#include <errno.h>
#include <inttypes.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

// Provided by glibc-worker core. The child enters the GNU loader on its own stack.
extern long launch_guest(unsigned long flags, void *stack, void *entry);
static struct shared session;

int bamboo_start_guest(JNIEnv *env, char *loader, char *service, const char *library_path,
                       struct gw_host_bridge_config *bridge) {
    if (full_host_state() != GW_HOST_NEW) return EALREADY;
    struct gw_bootstrap_image image;
    int error = gw_bootstrap_map_checked(loader, &image);
    if (error) return error;

    size_t stack_size = 8 * 1024 * 1024;
    long page = sysconf(_SC_PAGESIZE);
    void *stack = mmap(NULL, stack_size, PROT_READ | PROT_WRITE,
                       MAP_PRIVATE | MAP_ANONYMOUS | MAP_STACK, -1, 0);
    if (stack == MAP_FAILED || page <= 0 || mprotect(stack, (size_t)page, PROT_NONE) != 0) {
        error = page <= 0 ? EINVAL : errno;
        goto dispose;
    }

    char address[2 * sizeof(uintptr_t) + 1];
    snprintf(address, sizeof(address), "%" PRIxPTR, (uintptr_t)&session);
    char *args[] = {loader, "--library-path", (char *)library_path, service, address};
    void *sp;
    error = gw_bootstrap_stack_checked(image, (char *)stack + page, stack_size - page,
                                       args, sizeof(args) / sizeof(args[0]), &sp);
    if (error) goto dispose;

    session.magic = MAGIC;
    session.host_pid = getpid();
    session.host_tid = gettid();
    if (full_host_start(&session, env, bridge) != JNI_OK) {
        error = EIO;
        goto dispose;
    }

    // Only the new GNU worker inherits this mask. ART and HotSpot retain their handlers.
    sigset_t blocked, previous;
    sigfillset(&blocked);
    sigdelset(&blocked, SIGSYS);
    error = pthread_sigmask(SIG_SETMASK, &blocked, &previous);
    if (error) goto dispose;
    long tid = launch_guest(CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND |
                            CLONE_THREAD | CLONE_SYSVSEM, sp, image.entry);
    error = pthread_sigmask(SIG_SETMASK, &previous, NULL);
    if (tid < 0) {
        error = (int)-tid;
        goto dispose;
    }

    // The Guest now owns its stack and loader mapping until the game process exits.
    // The SDK validates the protocol, JNI capabilities and layout in full_host_ready.
    if (error) return error;
    struct timespec deadline, now;
    if (clock_gettime(CLOCK_MONOTONIC, &deadline) != 0) return errno;
    deadline.tv_sec += 15;
    const struct timespec pause = {.tv_nsec = 1000000};
    int phase;
    while ((phase = atomic_load_explicit(&session.phase, memory_order_acquire)) == 0) {
        if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) return errno;
        if (now.tv_sec > deadline.tv_sec ||
            (now.tv_sec == deadline.tv_sec && now.tv_nsec >= deadline.tv_nsec)) return ETIMEDOUT;
        nanosleep(&pause, NULL);
    }
    return phase == 2 && full_host_ready() == JNI_OK ? 0 : EPROTO;

dispose:
    if (stack != MAP_FAILED) munmap(stack, stack_size);
    munmap(image.base, image.size);
    return error;
}
