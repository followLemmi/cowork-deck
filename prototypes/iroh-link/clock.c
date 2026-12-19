// A paused container keeps its monotonic clock running; a sleeping laptop does
// not. This makes a pause look like sleep: the seconds in /lab/slept are taken
// off the monotonic clock, so timers do not know that time has passed.
#define _GNU_SOURCE
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
static volatile long *slept;
__attribute__((constructor)) static void open_it(void) {
  int fd = open("/lab/slept", O_RDONLY);
  void *p = fd < 0 ? MAP_FAILED : mmap(0, 8, PROT_READ, MAP_SHARED, fd, 0);
  if (p != MAP_FAILED) slept = p;
}
int clock_gettime(clockid_t c, struct timespec *t) {
  int r = syscall(SYS_clock_gettime, c, t);
  if (slept && (c == CLOCK_MONOTONIC || c == CLOCK_MONOTONIC_RAW || c == CLOCK_MONOTONIC_COARSE)) t->tv_sec -= *slept;
  return r;
}
