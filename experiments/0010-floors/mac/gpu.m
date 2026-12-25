// Sends an empty command to the GPU for each byte that it reads, waits for it, and says how many nanoseconds it took.
#import <Metal/Metal.h>
#include <stdio.h>
#include <time.h>

int main(void) {
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    id<MTLCommandQueue> queue = [device newCommandQueue];
    puts(queue ? "ready" : "none");
    fflush(stdout);
    while (queue && getchar() != EOF) {
        @autoreleasepool {
            uint64_t started = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
            id<MTLCommandBuffer> command = [queue commandBuffer];
            [command commit];
            [command waitUntilCompleted];
            uint64_t took = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - started;
            if (command.status == MTLCommandBufferStatusCompleted) printf("%llu\n", took);
            else puts("it failed");
            fflush(stdout);
        }
    }
    return 0;
}
