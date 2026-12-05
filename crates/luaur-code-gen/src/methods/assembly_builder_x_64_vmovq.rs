use crate::enums::category_x_64::CategoryX64;
use crate::enums::size_x_64::SizeX64;
use crate::macros::codegen_assert::CODEGEN_ASSERT;
use crate::records::assembly_builder_x_64::AssemblyBuilderX64;
use crate::records::operand_x_64::OperandX64;

impl AssemblyBuilderX64 {
    pub fn vmovq(&mut self, dst: OperandX64, src: OperandX64) {
        if dst.base.size() == SizeX64::xmmword {
            CODEGEN_ASSERT!(dst.cat == CategoryX64::reg);
            CODEGEN_ASSERT!(src.base.size() == SizeX64::qword);
            self.place_avx_c_char_operand_x_64_operand_x_64_u8_bool_u8_u8(
                c"vmovq".as_ptr(),
                dst,
                src,
                0x6e,
                true,
                0b0001,
                0b01,
            );
        } else if dst.base.size() == SizeX64::qword {
            CODEGEN_ASSERT!(src.cat == CategoryX64::reg);
            CODEGEN_ASSERT!(src.base.size() == SizeX64::xmmword);
            self.place_avx_c_char_operand_x_64_operand_x_64_u8_bool_u8_u8(
                c"vmovq".as_ptr(),
                src,
                dst,
                0x7e,
                true,
                0b0001,
                0b01,
            );
        } else {
            CODEGEN_ASSERT!(false, "No encoding for this operand combination");
        }
    }
}
