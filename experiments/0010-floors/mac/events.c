// Says the path of whatever changes in a folder as soon as FSEvents tells it, until its input ends.
#include <CoreServices/CoreServices.h>
#include <stdio.h>

static void heard(ConstFSEventStreamRef stream, void *info, size_t count, void *paths,
                  const FSEventStreamEventFlags *flags, const FSEventStreamEventId *ids) {
    for (size_t at = 0; at < count; at++) puts(((char **)paths)[at]);
    fflush(stdout);
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    CFStringRef path = CFStringCreateWithCString(NULL, argv[1], kCFStringEncodingUTF8);
    CFArrayRef paths = CFArrayCreate(NULL, (const void **)&path, 1, &kCFTypeArrayCallBacks);
    // No waiting to join events: the least that it can take.
    FSEventStreamRef stream =
        FSEventStreamCreate(NULL, heard, NULL, paths, kFSEventStreamEventIdSinceNow, 0,
                            kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagNoDefer);
    FSEventStreamSetDispatchQueue(stream, dispatch_queue_create("events", NULL));
    if (!FSEventStreamStart(stream)) return 1;
    puts("ready");
    fflush(stdout);
    while (getchar() != EOF) {}
    return 0;
}
