/* A slow disk for one test: preloaded into the Loja, it holds the sync of the files whose path has
 * $SLOW_DISK_OF in it until the test makes "release" in $SLOW_DISK, where it leaves "held" meanwhile.
 * With $SLOW_DISK_OTHER, the downloads folder answers a move as another disk does. It also leaves
 * "cancelled" there when the program cancels something, and "named" when it syncs the folder that
 * has the file under its own name, which no screen shows. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void mark(const char *dir, const char *what) {
    char file[PATH_MAX];
    snprintf(file, sizeof file, "%s/%s", dir, what);
    close(open(file, O_CREAT | O_WRONLY, 0600));
}

/* GLib's, called and then told of. */
void g_cancellable_cancel(void *cancellable) {
    void (*real)(void *) = (void (*)(void *))dlsym(RTLD_NEXT, "g_cancellable_cancel");
    const char *dir = getenv("SLOW_DISK");
    real(cancellable);
    if (dir)
        mark(dir, "cancelled");
}

int fsync(int fd) {
    const char *dir = getenv("SLOW_DISK"), *of = getenv("SLOW_DISK_OF");
    char link[64], name[PATH_MAX], file[PATH_MAX + 32];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, name, sizeof name - 1);
    if (dir && of && n > 0) {
        name[n] = 0;
        snprintf(file, sizeof file, "%s/Tool.AppImage", name);
        if (access(file, F_OK) == 0)
            mark(dir, "named");
        if (strstr(name, of)) {
            mark(dir, "held");
            snprintf(file, sizeof file, "%s/release", dir);
            while (access(file, F_OK) != 0)
                usleep(5000);
        }
    }
    return fdatasync(fd);
}

int rename(const char *from, const char *to) {
    if (getenv("SLOW_DISK_OTHER") && strstr(to, "/Downloads/") && !strstr(from, "/Downloads/")) {
        errno = EXDEV;
        return -1;
    }
    return renameat(AT_FDCWD, from, AT_FDCWD, to);
}
