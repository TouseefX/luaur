use crate::macros::codegen_assert::CODEGEN_ASSERT;
use crate::records::assembly_builder_a_64::AssemblyBuilderA64;

impl AssemblyBuilderA64 {
    pub fn place(&mut self, word: u32) {
        CODEGEN_ASSERT!(self.code_pos < self.code_end);
        unsafe {
            *self.code_pos = word;
            self.code_pos = self.code_pos.add(1);
        }
    }
}
