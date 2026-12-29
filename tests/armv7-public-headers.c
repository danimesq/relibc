/* Public-header ABI smoke test, using OpenLibm's actual include order.
 * Run after cbindgen headers are generated and before OpenLibm is compiled.
 */
#define _GNU_SOURCE 1
#include <ctype.h>
#include <float.h>
#include <openlibm_math.h>
#include <elf.h>
#include <stdint.h>
#include <string.h>
#include <stddef.h>

_Static_assert(PT_ARM_EXIDX == 0x70000001,
               "ARMv7 ELF header must expose PT_ARM_EXIDX");
_Static_assert(sizeof(void *) == 4, "ARMv7 Redox requires 32-bit pointers");
_Static_assert(__builtin_types_compatible_p(size_t, __SIZE_TYPE__),
               "Relibc size_t must match the compiler ABI");
_Static_assert(sizeof(size_t) == sizeof(void *), "size_t width mismatch");
_Static_assert(__builtin_types_compatible_p(ptrdiff_t, __PTRDIFF_TYPE__),
               "Relibc ptrdiff_t must match the compiler ABI");

/* Force the declarations OpenLibm consumes to be visible and type-correct. */
static void *(*volatile armv7_memset)(void *, int, size_t) = memset;
static size_t (*volatile armv7_strlen)(const char *) = strlen;
