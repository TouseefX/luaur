#[allow(non_snake_case)]
pub unsafe fn visit_fde_entries(
    pos: *mut core::ffi::c_char,
    cb: unsafe extern "C" fn(*const core::ffi::c_void),
) {
    // GCC's Linux registration API consumes an entire .eh_frame section.
    // Apple and Android's LLVM libunwind API consume one FDE per call.
    #[cfg(not(any(target_vendor = "apple", target_os = "android")))]
    cb(pos as *const core::ffi::c_void);

    #[cfg(any(target_vendor = "apple", target_os = "android"))]
    visit_individual_fdes(pos, cb);
}

/// `pos` must point to a valid, zero-terminated generated .eh_frame section.
/// The section is produced by our unwind builder and remains live until its
/// matching deregistration. This is not a parser for untrusted input.
#[cfg(any(target_vendor = "apple", target_os = "android", test))]
unsafe fn visit_individual_fdes(
    pos: *mut core::ffi::c_char,
    cb: unsafe extern "C" fn(*const core::ffi::c_void),
) {
    let mut current = pos;
    loop {
        let length = core::ptr::read_unaligned(current.cast::<u32>());
        if length == 0 {
            break;
        }
        let id = core::ptr::read_unaligned(current.add(4).cast::<u32>());
        // An id of zero is the CIE, not an FDE.
        if id != 0 {
            cb(current.cast());
        }
        current = current.add(length as usize + 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    static FIRST: AtomicUsize = AtomicUsize::new(0);
    static SECOND: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn record(ptr: *const core::ffi::c_void) {
        match COUNT.fetch_add(1, Ordering::SeqCst) {
            0 => FIRST.store(ptr as usize, Ordering::SeqCst),
            1 => SECOND.store(ptr as usize, Ordering::SeqCst),
            _ => {}
        }
    }

    #[test]
    fn individual_registration_visits_fdes_but_not_cie_or_terminator() {
        // A CIE, two FDEs, and a zero-length terminator. Native-endian words
        // match the section builder on the host; callback never dereferences.
        let mut section = [4u32, 0, 4, 8, 4, 16, 0];
        COUNT.store(0, Ordering::SeqCst);
        unsafe { visit_individual_fdes(section.as_mut_ptr().cast(), record) };
        assert_eq!(COUNT.load(Ordering::SeqCst), 2);
        assert_eq!(
            FIRST.load(Ordering::SeqCst),
            unsafe { section.as_ptr().add(2) } as usize
        );
        assert_eq!(
            SECOND.load(Ordering::SeqCst),
            unsafe { section.as_ptr().add(4) } as usize
        );
    }
}
