#[allow(non_camel_case_types)]
#[derive(Debug)]
#[repr(C)]
pub struct LuauBuffer {
    pub(crate) tt: u8,
    pub(crate) marked: u8,
    pub(crate) memcat: u8,
    pub(crate) len: core::ffi::c_uint,
    pub(crate) _align: [u64; 0],
    pub(crate) data: [core::ffi::c_char; 1],
}

#[allow(non_camel_case_types)]
pub type Buffer = LuauBuffer;

/// `offsetof(LuauBuffer, len)`.
///
/// Derived rather than repeated as a literal: the two codegen backends had
/// drifted to 16 (A64) and 12 (x64) for the same field.
pub const offset_of_len: usize = core::mem::offset_of!(LuauBuffer, len);
