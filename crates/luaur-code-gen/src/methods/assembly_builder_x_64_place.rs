use crate::macros::codegen_assert::CODEGEN_ASSERT;
use crate::records::assembly_builder_x_64::AssemblyBuilderX64;

impl AssemblyBuilderX64 {
    pub fn place(&mut self, byte: u8) {
        CODEGEN_ASSERT!(self.code_pos < self.code_end);
        unsafe {
            *self.code_pos = byte;
            self.code_pos = self.code_pos.add(1);
        }
    }
}
