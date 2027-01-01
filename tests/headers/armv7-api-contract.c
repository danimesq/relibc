/* Compile-time public-header contract for the AArch32 Redox target. */
#define _GNU_SOURCE 1

/* Keep string.h first: it must provide size_t without a prior stddef include. */
#include <string.h>
/* err.h must provide FILE and the err_set_file declaration by itself. */
#include <err.h>
#include <sys/un.h>
#include <pthread.h>
#include <semaphore.h>
#include <spawn.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/shm.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/wait.h>
#include <netdb.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <ifaddrs.h>
#include <wctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include <wchar.h>
#include <fcntl.h>
#include <time.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/select.h>
#include <termios.h>
#include <pty.h>
#include <shadow.h>
#include <inttypes.h>
#include <sys/timeb.h>
#include <link.h>
#include <getopt.h>
#include <sgtty.h>
#include <endian.h>
#include <elf.h>
#include <malloc.h>

/* These values are part of Redox's public clock ABI. */
_Static_assert(CLOCK_REALTIME == 1, "Redox CLOCK_REALTIME must be 1");
_Static_assert(CLOCK_MONOTONIC == 4, "Redox CLOCK_MONOTONIC must be 4");

/* These declarations fail if cbindgen omitted the public C types or APIs. */
static void (*const armv7_err_set_file_api)(FILE *) = err_set_file;
static struct sockaddr_un armv7_unix_address;
static pthread_mutex_t armv7_mutex = PTHREAD_MUTEX_INITIALIZER;
static sem_t armv7_semaphore;
static posix_spawnattr_t armv7_spawn_attributes;
static struct addrinfo armv7_address_info;
static struct ifaddrs armv7_interface_address;
static struct itimerspec armv7_timer_spec;
static struct timeval armv7_timeout;
static fd_set armv7_descriptors;
static sigset_t armv7_signal_set;
static uint32_t armv7_network_integer;
static wchar_t armv7_wide_character;
static wint_t armv7_wide_integer;

int armv7_relibc_public_header_contract(void) {
    const char *format = PRIu32;
    (void)format;
    armv7_err_set_file_api((FILE *)0);
    struct timespec now;
    (void)clock_gettime(CLOCK_REALTIME, &now);
    (void)clock_gettime(CLOCK_MONOTONIC, &now);
    return (int)(sizeof(armv7_unix_address.sun_path)
        + sizeof(armv7_mutex)
        + sizeof(armv7_semaphore)
        + sizeof(armv7_spawn_attributes)
        + sizeof(armv7_address_info)
        + sizeof(armv7_interface_address)
        + sizeof(armv7_timer_spec)
        + sizeof(armv7_timeout)
        + sizeof(armv7_descriptors)
        + sizeof(armv7_signal_set)
        + sizeof(armv7_wide_character)
        + sizeof(armv7_wide_integer)
        + sizeof(armv7_network_integer));
}
