//! `size_t` from `stddef.h` implementation.
//!
//! See <https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/stddef.h.html>.

// Keep the generated C typedef identical to GCC's builtin __SIZE_TYPE__.
// On ILP32 targets (including AArch32), GCC uses unsigned int rather than
// unsigned long for size_t. Although both are 32 bits, they are distinct C
// types and cannot be redeclared interchangeably in the same translation unit.
#[cfg(target_pointer_width = "32")]
use crate::platform::types::c_uint;
#[cfg(target_pointer_width = "64")]
use crate::platform::types::c_ulong;

/// Unsigned integer type of the result of the sizeof operator.
#[cfg(target_pointer_width = "32")]
pub type size_t = c_uint;

/// Unsigned integer type of the result of the sizeof operator.
#[cfg(target_pointer_width = "64")]
pub type size_t = c_ulong;
