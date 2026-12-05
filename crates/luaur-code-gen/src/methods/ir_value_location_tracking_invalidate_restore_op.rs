use crate::enums::ir_op_kind::IrOpKind;
use crate::enums::ir_value_kind::IrValueKind;
use crate::functions::get_cmd_value_kind::get_cmd_value_kind;
use crate::functions::vm_reg_op::vm_reg_op;
use crate::macros::codegen_assert::CODEGEN_ASSERT;
use crate::records::ir_data::k_invalid_inst_idx;
use crate::records::ir_op::IrOp;
use crate::records::ir_value_location_tracking::IrValueLocationTracking;
use crate::records::value_restore_location::ValueRestoreLocation;

impl IrValueLocationTracking {
    pub fn invalidate_restore_op(&mut self, location: IrOp, skip_value_invalidation: bool) {
        if location.kind() == IrOpKind::VmReg {
            let reg = vm_reg_op(location) as usize;
            let inst_idx = self.vm_reg_value[reg];

            if inst_idx != k_invalid_inst_idx {
                self.invalidate_inst_restore_location(inst_idx, location, skip_value_invalidation);
                self.vm_reg_value[reg] = k_invalid_inst_idx;

                // Invalidate the chained instruction location as well (upstream
                // `IrValueLocationTracking.cpp:122`, "Invalidate chained
                // instruction location as well"). This is unconditional there,
                // and it has to be unconditional here too: `record_restore_op`
                // sets `vm_reg_dependent[reg]` on every rematerializable store,
                // so a conditional clear leaves a stale entry behind, and
                // `after_inst_lowering`'s `vm_reg_dependent[reg] ==
                // k_invalid_inst_idx` test then silently stops rematerializing.
                //
                // A port-invented `LuauCodegenForwardRematerialize` used to
                // select between this and a divergent reimplementation; the
                // flag does not exist in upstream 0.746 at all.
                let dep_inst_idx = self.vm_reg_dependent[reg];

                if dep_inst_idx != k_invalid_inst_idx {
                    self.invalidate_inst_restore_location(dep_inst_idx, location, false);
                    self.vm_reg_dependent[reg] = k_invalid_inst_idx;
                }
            }
        } else if location.kind() == IrOpKind::VmConst {
            CODEGEN_ASSERT!(false);
        }
    }

    fn invalidate_inst_restore_location(
        &mut self,
        inst_idx: u32,
        location: IrOp,
        skip_value_invalidation: bool,
    ) {
        let function = unsafe { &mut *self.function };
        let inst_cmd = function.instructions[inst_idx as usize].cmd;
        let needs_reload = function.instructions[inst_idx as usize].needs_reload;

        if skip_value_invalidation {
            match get_cmd_value_kind(inst_cmd) {
                IrValueKind::Double
                | IrValueKind::Pointer
                | IrValueKind::Int
                | IrValueKind::Int64 => {
                    return;
                }
                _ => {}
            }
        }

        if needs_reload {
            CODEGEN_ASSERT!(
                !function
                    .find_restore_location_u32_bool(inst_idx, false)
                    .lazy
            );

            if let Some(callback) = self.restore_callback {
                unsafe {
                    let inst = &mut function.instructions[inst_idx as usize];
                    callback(self.restore_callback_ctx, inst);
                }
            }
        }

        let curr_restore_location = function.find_restore_location_u32_bool(inst_idx, false);

        if location == curr_restore_location.op {
            function.record_restore_location(inst_idx, ValueRestoreLocation::default());
        }
    }
}
