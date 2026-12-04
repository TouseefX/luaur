use crate::records::base_code_gen_context::BaseCodeGenContext;

impl BaseCodeGenContext {
    pub fn drop(&mut self) {
        // CodeGenContext.cpp:200-203 deallocates unconditionally.
        self.code_allocator.deallocate(self.gate_allocation_data);
    }
}
