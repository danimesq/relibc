//! Architecture-specific static TLS layout arithmetic.
//!
//! This module deliberately has no runtime dependencies so its layout tests
//! can be executed directly with rustc, without initializing Relibc's TCB.

/// Return the start of an AArch32 Variant I TLS module relative to TP.
///
/// TP points to the beginning of the TCB allocation, so every static TLS
/// module offset includes the TCB page before its offset within the TLS area.
#[inline]
pub(crate) fn arm_tls_offset_from_tp(tcb_page_size: usize, module_offset: usize) -> usize {
    tcb_page_size + module_offset
}

/// Convert an AArch32 TP-relative static TLS offset into its DTV module base.
#[inline]
pub(crate) unsafe fn arm_static_tls_dtv_entry(
    tp: *mut u8,
    tp_relative_offset: usize,
) -> *mut u8 {
    unsafe { tp.add(tp_relative_offset) }
}

#[cfg(test)]
mod tests {
    use super::{arm_static_tls_dtv_entry, arm_tls_offset_from_tp};

    #[test]
    fn variant_one_dtv_entries_point_to_module_starts_without_double_page() {
        const TCB_PAGE_SIZE: usize = 4096;

        let mut storage = [0u8; TCB_PAGE_SIZE * 3];
        let tp = storage.as_mut_ptr();
        let tls_start = unsafe { tp.add(TCB_PAGE_SIZE) };

        // The first module starts at TLS offset zero; the second starts after
        // the first module's 64-byte, 16-byte-aligned static TLS allocation.
        for module_offset in [0, 64] {
            // DSO::tls_offset is measured from TP, not from tls_start.
            let dso_tls_offset = arm_tls_offset_from_tp(TCB_PAGE_SIZE, module_offset);
            let actual = unsafe { arm_static_tls_dtv_entry(tp, dso_tls_offset) };
            let expected = unsafe { tls_start.add(module_offset) };

            // This is the old broken expression: it counts the TCB page twice.
            let double_page_offset = unsafe { tls_start.add(dso_tls_offset) };

            assert_eq!(actual, expected, "module offset {module_offset}");
            assert_ne!(actual, double_page_offset, "module offset {module_offset}");
            assert_eq!(
                unsafe { actual.offset_from(tp) as usize },
                dso_tls_offset,
                "module offset {module_offset}"
            );
        }
    }
}
