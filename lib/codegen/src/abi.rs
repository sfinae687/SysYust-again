//! RV64 / LP64D 调用约定常量表。
//!
//! 这些表是所有代码生成阶段（MIR lowering、寄存器分配、帧布局、printer 校验）的
//! 单一事实来源。规范见 `docs/codegen-design.md`。
//!
//! 约定摘要（RISC-V psABI，RV64G / LP64D）：
//!
//! - 整数/指针参数：`a0`–`a7`；浮点参数：`fa0`–`fa7`；超出的部分按 8 字节槽入栈；
//! - 返回值：整数 `a0`，浮点 `fa0`；
//! - 被调用者保存：`s0`–`s11`（`s0` 可作 frame pointer）、`fs0`–`fs11`；
//! - 调用者保存：`ra`、`t0`–`t6`、`a0`–`a7`、`ft0`–`ft11`、`fa0`–`fa7`；
//! - `sp` 在过程入口对齐到 16 字节（128-bit）；栈上参数槽宽 8 字节；
//! - `x0`/`zero`、`gp`、`tp` 不参与普通分配。

use crate::reg::{
    PhysReg, A0, A1, A2, A3, A4, A5, A6, A7, FA0, FA1, FA2, FA3, FA4, FA5, FA6, FA7, FS0, FS1,
    FS10, FS11, FS2, FS3, FS4, FS5, FS6, FS7, FS8, FS9, FT0, FT1, FT10, FT11, FT2, FT3, FT4, FT5,
    FT6, FT7, FT8, FT9, RA, S0, S1, S10, S11, S2, S3, S4, S5, S6, S7, S8, S9, T0, T1, T2, T3, T4,
    T5, T6,
};

/// RV64 / LP64D 调用约定。
#[derive(Clone, Copy, Debug, Default)]
pub struct Abi;

impl Abi {
    /// 整数/指针参数寄存器（按参数顺序）。
    pub const INT_ARG_REGS: [PhysReg; 8] = [A0, A1, A2, A3, A4, A5, A6, A7];

    /// 浮点参数寄存器（按参数顺序）。
    pub const FLOAT_ARG_REGS: [PhysReg; 8] = [FA0, FA1, FA2, FA3, FA4, FA5, FA6, FA7];

    /// 整数返回值寄存器（V1 只用第一个；保留第二个便于将来聚合返回扩展）。
    pub const INT_RETURN_REGS: [PhysReg; 2] = [A0, A1];

    /// 浮点返回值寄存器（V1 只用第一个）。
    pub const FLOAT_RETURN_REGS: [PhysReg; 2] = [FA0, FA1];

    /// 被调用者保存的整数寄存器（含可作 frame pointer 的 `s0`）。
    pub const CALLEE_SAVED_GPRS: [PhysReg; 12] = [S0, S1, S2, S3, S4, S5, S6, S7, S8, S9, S10, S11];

    /// 被调用者保存的浮点寄存器。
    pub const CALLEE_SAVED_FPRS: [PhysReg; 12] =
        [FS0, FS1, FS2, FS3, FS4, FS5, FS6, FS7, FS8, FS9, FS10, FS11];

    /// 调用者保存的整数寄存器（`ra` + `t0`–`t6` + `a0`–`a7`）。
    pub const CALLER_SAVED_GPRS: [PhysReg; 16] = [
        RA, T0, T1, T2, T3, T4, T5, T6, A0, A1, A2, A3, A4, A5, A6, A7,
    ];

    /// 调用者保存的浮点寄存器（临时 + 参数寄存器）。
    pub const CALLER_SAVED_FPRS: [PhysReg; 20] = [
        FT0, FT1, FT2, FT3, FT4, FT5, FT6, FT7, FT8, FT9, FT10, FT11, FA0, FA1, FA2, FA3, FA4, FA5,
        FA6, FA7,
    ];

    /// 栈对齐（字节）。
    pub const STACK_ALIGN: u32 = 16;

    /// 栈上传参的槽宽（字节）。
    pub const STACK_ARG_SLOT_BYTES: u32 = 8;

    /// 第 `index` 个整数/指针参数寄存器。
    pub fn int_arg(index: usize) -> Option<PhysReg> {
        Self::INT_ARG_REGS.get(index).copied()
    }

    /// 第 `index` 个浮点参数寄存器。
    pub fn float_arg(index: usize) -> Option<PhysReg> {
        Self::FLOAT_ARG_REGS.get(index).copied()
    }

    /// 整数返回值寄存器。
    pub const fn int_return() -> PhysReg {
        A0
    }

    /// 浮点返回值寄存器。
    pub const fn float_return() -> PhysReg {
        FA0
    }

    /// 是否是调用者保存的整数寄存器（`ra` 也算调用者保存）。
    pub fn is_caller_saved_gpr(reg: PhysReg) -> bool {
        Self::CALLER_SAVED_GPRS.contains(&reg)
    }

    /// 是否是被调用者保存的整数寄存器。
    pub fn is_callee_saved_gpr(reg: PhysReg) -> bool {
        Self::CALLEE_SAVED_GPRS.contains(&reg)
    }

    /// 是否是调用者保存的浮点寄存器。
    pub fn is_caller_saved_fpr(reg: PhysReg) -> bool {
        Self::CALLER_SAVED_FPRS.contains(&reg)
    }

    /// 是否是被调用者保存的浮点寄存器。
    pub fn is_callee_saved_fpr(reg: PhysReg) -> bool {
        Self::CALLEE_SAVED_FPRS.contains(&reg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argument_registers_are_in_abi_order() {
        assert_eq!(Abi::int_arg(0), Some(A0));
        assert_eq!(Abi::int_arg(7), Some(A7));
        assert_eq!(Abi::int_arg(8), None);
        assert_eq!(Abi::float_arg(0), Some(FA0));
        assert_eq!(Abi::float_arg(7), Some(FA7));
        assert_eq!(Abi::float_arg(8), None);
        assert_eq!(Abi::int_return(), A0);
        assert_eq!(Abi::float_return(), FA0);
    }

    #[test]
    fn saved_register_classes_overlap_only_within_their_class() {
        assert!(Abi::is_callee_saved_gpr(S0));
        assert!(Abi::is_callee_saved_gpr(S11));
        assert!(Abi::is_callee_saved_fpr(FS11));
        assert!(Abi::is_caller_saved_gpr(RA));
        assert!(Abi::is_caller_saved_gpr(A0));
        assert!(Abi::is_caller_saved_fpr(FA0));
        assert!(!Abi::is_callee_saved_gpr(A0));
        assert!(!Abi::is_caller_saved_gpr(S0));
        assert!(!Abi::is_caller_saved_fpr(FS0));
    }

    #[test]
    fn stack_constants_match_psabi() {
        assert_eq!(Abi::STACK_ALIGN, 16);
        assert_eq!(Abi::STACK_ARG_SLOT_BYTES, 8);
    }

    #[test]
    fn caller_saved_table_contains_expected_registers() {
        // 表里每个寄存器都应被识别为 caller-saved（表本身无重复，sp/zero 不在其中）。
        for reg in Abi::CALLER_SAVED_GPRS {
            assert!(Abi::is_caller_saved_gpr(reg));
            assert!(!Abi::is_callee_saved_gpr(reg));
        }
    }
}
