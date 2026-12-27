// Gives a program a clone of a file wherever it asks for a hard link, and a hard link if the disk makes no clones.
// cc -O2 -dynamiclib -o clone.dylib clone.c, and then DYLD_INSERT_LIBRARIES says where it is.
#include <errno.h>
#include <sys/clonefile.h>
#include <unistd.h>

static int clone_or_link(int from, const char *file, int to, const char *name, int flags) {
    if (flags == 0) { // Then a hard link to a symbolic link is one more name of the link itself.
        int said = clonefileat(from, file, to, name, CLONE_NOFOLLOW);
        if (said == 0 || errno == EEXIST) return said;
    }
    return linkat(from, file, to, name, flags);
}

__attribute__((used, section("__DATA,__interpose"))) static const struct {
    const void *ours, *theirs;
} instead[] = {{(const void *)clone_or_link, (const void *)linkat}};
