use crate::records::bytecode_builder::BytecodeBuilder;
use luaur_common::enums::luau_bytecode_tag::{LBC_VERSION_CLASSES, LBC_VERSION_TARGET};
use luaur_common::FFlag;

impl BytecodeBuilder {
    /// Mirrors upstream `BytecodeBuilder::getVersion`.
    ///
    /// Upstream returns, in order:
    /// 1. `LBC_VERSION_CLASSES` (100) when `DebugLuauUserDefinedClasses` is on,
    /// 2. `14` when `LuauCompileFastpcall` is on,
    /// 3. `LBC_VERSION_TARGET` (13) otherwise.
    ///
    /// A plain build of the upstream CLI ends up at 14 because
    /// `setLuauFlagsDefault()` turns on every `Luau*`-prefixed flag that is not
    /// an analysis flag, and `LuauCompileFastpcall` is one of them.
    pub fn get_version(&self) -> u8 {
        // Class bytecode is an out-of-band experimental version.
        if FFlag::DebugLuauUserDefinedClasses.get() {
            return LBC_VERSION_CLASSES.0 as u8;
        }

        if FFlag::LuauCompileFastpcall.get() {
            return 14;
        }

        // Versions below the target are still reachable through the individual
        // feature flags that introduced them, which keeps the older layouts
        // testable.
        if FFlag::LuauEmitCallFeedback.get() {
            return 11;
        }

        if FFlag::LuauCompileUdataDirect.get() {
            return 9;
        }

        // LBC_CONSTANT_INTEGER requires version 8
        if FFlag::LuauIntegerType2.get() {
            return 8;
        }

        // LBC_CONSTANT_TABLE_WITH_CONSTANTS requires version 7
        if FFlag::LuauCompileDuptableConstantPack2.get() {
            return 7;
        }

        LBC_VERSION_TARGET.0 as u8
    }
}
