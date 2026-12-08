//! RISC-V 寄存器：寄存器类、物理寄存器与虚拟寄存器。
//!
//! 物理寄存器在 Asm 层使用，虚拟寄存器在 MIR 层使用。寄存器名统一按 RISC-V
//! psABI 的 ABI 名（`a0`/`fa0`/`s0`/`t0` …）打印，整数/浮点寄存器是两类不同的
//! 寄存器类，不能混用。

use std::fmt;

/// 寄存器类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RegClass {
    /// 通用整数寄存器（x0–x31）。
    Gpr,
    /// 单精度浮点寄存器（f0–f31，RV64F）。
    Fpr,
}

impl fmt::Display for RegClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegClass::Gpr => f.write_str("gpr"),
            RegClass::Fpr => f.write_str("fpr"),
        }
    }
}

/// 物理寄存器：由寄存器类 + 5 位编号确定。
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhysReg {
    class: RegClass,
    index: u8,
}

/// GPR 的 ABI 名（按 x0–x31 的顺序）。
const GPR_ABI_NAMES: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
    "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
    "t5", "t6",
];

/// FPR 的 ABI 名（按 f0–f31 的顺序）。
const FPR_ABI_NAMES: [&str; 32] = [
    "ft0", "ft1", "ft2", "ft3", "ft4", "ft5", "ft6", "ft7", "fs0", "fs1", "fa0", "fa1", "fa2",
    "fa3", "fa4", "fa5", "fa6", "fa7", "fs2", "fs3", "fs4", "fs5", "fs6", "fs7", "fs8", "fs9",
    "fs10", "fs11", "ft8", "ft9", "ft10", "ft11",
];

impl PhysReg {
    /// 构造一个物理寄存器；`index` 必须在 `0..32`。
    pub const fn new(class: RegClass, index: u8) -> Self {
        assert!(index < 32, "physical register index must be < 32");
        Self { class, index }
    }

    pub const fn gpr(index: u8) -> Self {
        Self::new(RegClass::Gpr, index)
    }

    pub const fn fpr(index: u8) -> Self {
        Self::new(RegClass::Fpr, index)
    }

    pub const fn class(self) -> RegClass {
        self.class
    }

    pub const fn index(self) -> u8 {
        self.index
    }

    /// ABI 名（打印用）。
    pub fn abi_name(self) -> &'static str {
        match self.class {
            RegClass::Gpr => GPR_ABI_NAMES[self.index as usize],
            RegClass::Fpr => FPR_ABI_NAMES[self.index as usize],
        }
    }

    pub const fn is_gpr(self) -> bool {
        matches!(self.class, RegClass::Gpr)
    }

    pub const fn is_fpr(self) -> bool {
        matches!(self.class, RegClass::Fpr)
    }

    /// 是否是 `x0`/`zero`。
    pub const fn is_zero(self) -> bool {
        matches!(self.class, RegClass::Gpr) && self.index == 0
    }
}

impl fmt::Debug for PhysReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.class, self.index)
    }
}

impl fmt::Display for PhysReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.abi_name())
    }
}

/// 通用整数寄存器常量（x0–x31）。
pub const ZERO: PhysReg = PhysReg::gpr(0);
pub const RA: PhysReg = PhysReg::gpr(1);
pub const SP: PhysReg = PhysReg::gpr(2);
pub const GP: PhysReg = PhysReg::gpr(3);
pub const TP: PhysReg = PhysReg::gpr(4);
pub const T0: PhysReg = PhysReg::gpr(5);
pub const T1: PhysReg = PhysReg::gpr(6);
pub const T2: PhysReg = PhysReg::gpr(7);
pub const S0: PhysReg = PhysReg::gpr(8);
pub const S1: PhysReg = PhysReg::gpr(9);
pub const A0: PhysReg = PhysReg::gpr(10);
pub const A1: PhysReg = PhysReg::gpr(11);
pub const A2: PhysReg = PhysReg::gpr(12);
pub const A3: PhysReg = PhysReg::gpr(13);
pub const A4: PhysReg = PhysReg::gpr(14);
pub const A5: PhysReg = PhysReg::gpr(15);
pub const A6: PhysReg = PhysReg::gpr(16);
pub const A7: PhysReg = PhysReg::gpr(17);
pub const S2: PhysReg = PhysReg::gpr(18);
pub const S3: PhysReg = PhysReg::gpr(19);
pub const S4: PhysReg = PhysReg::gpr(20);
pub const S5: PhysReg = PhysReg::gpr(21);
pub const S6: PhysReg = PhysReg::gpr(22);
pub const S7: PhysReg = PhysReg::gpr(23);
pub const S8: PhysReg = PhysReg::gpr(24);
pub const S9: PhysReg = PhysReg::gpr(25);
pub const S10: PhysReg = PhysReg::gpr(26);
pub const S11: PhysReg = PhysReg::gpr(27);
pub const T3: PhysReg = PhysReg::gpr(28);
pub const T4: PhysReg = PhysReg::gpr(29);
pub const T5: PhysReg = PhysReg::gpr(30);
pub const T6: PhysReg = PhysReg::gpr(31);

/// 单精度浮点寄存器常量（f0–f31）。
pub const FT0: PhysReg = PhysReg::fpr(0);
pub const FT1: PhysReg = PhysReg::fpr(1);
pub const FT2: PhysReg = PhysReg::fpr(2);
pub const FT3: PhysReg = PhysReg::fpr(3);
pub const FT4: PhysReg = PhysReg::fpr(4);
pub const FT5: PhysReg = PhysReg::fpr(5);
pub const FT6: PhysReg = PhysReg::fpr(6);
pub const FT7: PhysReg = PhysReg::fpr(7);
pub const FS0: PhysReg = PhysReg::fpr(8);
pub const FS1: PhysReg = PhysReg::fpr(9);
pub const FA0: PhysReg = PhysReg::fpr(10);
pub const FA1: PhysReg = PhysReg::fpr(11);
pub const FA2: PhysReg = PhysReg::fpr(12);
pub const FA3: PhysReg = PhysReg::fpr(13);
pub const FA4: PhysReg = PhysReg::fpr(14);
pub const FA5: PhysReg = PhysReg::fpr(15);
pub const FA6: PhysReg = PhysReg::fpr(16);
pub const FA7: PhysReg = PhysReg::fpr(17);
pub const FS2: PhysReg = PhysReg::fpr(18);
pub const FS3: PhysReg = PhysReg::fpr(19);
pub const FS4: PhysReg = PhysReg::fpr(20);
pub const FS5: PhysReg = PhysReg::fpr(21);
pub const FS6: PhysReg = PhysReg::fpr(22);
pub const FS7: PhysReg = PhysReg::fpr(23);
pub const FS8: PhysReg = PhysReg::fpr(24);
pub const FS9: PhysReg = PhysReg::fpr(25);
pub const FS10: PhysReg = PhysReg::fpr(26);
pub const FS11: PhysReg = PhysReg::fpr(27);
pub const FT8: PhysReg = PhysReg::fpr(28);
pub const FT9: PhysReg = PhysReg::fpr(29);
pub const FT10: PhysReg = PhysReg::fpr(30);
pub const FT11: PhysReg = PhysReg::fpr(31);

/// 虚拟寄存器标识（MIR 层）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct VReg(u32);

impl VReg {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for VReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_registers_use_abi_names() {
        assert_eq!(ZERO.abi_name(), "zero");
        assert_eq!(RA.abi_name(), "ra");
        assert_eq!(SP.abi_name(), "sp");
        assert_eq!(A0.abi_name(), "a0");
        assert_eq!(A7.abi_name(), "a7");
        assert_eq!(S11.abi_name(), "s11");
        assert_eq!(FA0.abi_name(), "fa0");
        assert_eq!(FS11.abi_name(), "fs11");
        assert_eq!(FT11.abi_name(), "ft11");
        assert_eq!(A0.to_string(), "a0");
        assert_eq!(FA0.to_string(), "fa0");
    }

    #[test]
    fn classes_and_zero_are_distinguished() {
        assert!(A0.is_gpr());
        assert!(FA0.is_fpr());
        assert!(ZERO.is_zero());
        assert!(!A0.is_zero());
        assert_eq!(A0.class(), RegClass::Gpr);
        assert_eq!(FA0.class(), RegClass::Fpr);
        assert_eq!(A0.index(), 10);
        assert_eq!(FA0.index(), 10);
        assert_ne!(A0, FA0);
    }

    #[test]
    fn virtual_registers_have_stable_display() {
        assert_eq!(VReg::new(0).to_string(), "v0");
        assert_eq!(VReg::new(7).raw(), 7);
        assert_eq!(VReg::new(7).index(), 7);
    }

    #[test]
    fn registers_are_ordered_and_hashable() {
        use std::collections::HashSet;
        let mut set = HashSet::new();
        set.insert(A0);
        set.insert(FA0);
        assert_eq!(set.len(), 2);
        assert!(A0 < A1);
    }
}
