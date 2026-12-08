//! RISC-V 指令的共享操作码分类。
//!
//! MIR 层和 Asm 层使用同一套操作码枚举，区别只在寄存器类型（`VReg` vs `PhysReg`）
//! 以及操作数表示（栈槽/符号 vs 物理寻址）。这样降低两层表示漂移的风险，也能让
//! printer/后续选择逻辑共享 `mnemonic()`。

/// 整数二元运算（寄存器-寄存器形式）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IntBinOp {
    Add,
    AddW,
    Sub,
    SubW,
    Mul,
    MulW,
    Div,
    DivW,
    Rem,
    RemW,
    And,
    Or,
    Xor,
    Sll,
    Srl,
    Sra,
    Slt,
    Sltu,
}

impl IntBinOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            IntBinOp::Add => "add",
            IntBinOp::AddW => "addw",
            IntBinOp::Sub => "sub",
            IntBinOp::SubW => "subw",
            IntBinOp::Mul => "mul",
            IntBinOp::MulW => "mulw",
            IntBinOp::Div => "div",
            IntBinOp::DivW => "divw",
            IntBinOp::Rem => "rem",
            IntBinOp::RemW => "remw",
            IntBinOp::And => "and",
            IntBinOp::Or => "or",
            IntBinOp::Xor => "xor",
            IntBinOp::Sll => "sll",
            IntBinOp::Srl => "srl",
            IntBinOp::Sra => "sra",
            IntBinOp::Slt => "slt",
            IntBinOp::Sltu => "sltu",
        }
    }

    /// 是否是 32 位截断形式（`*w` / `*w` immediate）。
    pub const fn is_word(self) -> bool {
        matches!(
            self,
            IntBinOp::AddW | IntBinOp::SubW | IntBinOp::MulW | IntBinOp::DivW | IntBinOp::RemW
        )
    }
}

/// 整数二元运算（寄存器-立即数形式）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IntImmOp {
    Addi,
    Addiw,
    Andi,
    Ori,
    Xori,
    Slli,
    Srli,
    Srai,
    Slti,
    Sltiu,
}

impl IntImmOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            IntImmOp::Addi => "addi",
            IntImmOp::Addiw => "addiw",
            IntImmOp::Andi => "andi",
            IntImmOp::Ori => "ori",
            IntImmOp::Xori => "xori",
            IntImmOp::Slli => "slli",
            IntImmOp::Srli => "srli",
            IntImmOp::Srai => "srai",
            IntImmOp::Slti => "slti",
            IntImmOp::Sltiu => "sltiu",
        }
    }
}

/// 支持的 load 指令。
///
/// SysY 只有 32 位 `int`/`float` 和 64 位指针/地址，因此 V1 不需要字节/半字访问。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoadOp {
    /// 32 位有符号字加载（`int`）。
    Lw,
    /// 64 位双字加载（指针）。
    Ld,
    /// 32 位单精度浮点加载（`float`）。
    Flw,
}

impl LoadOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            LoadOp::Lw => "lw",
            LoadOp::Ld => "ld",
            LoadOp::Flw => "flw",
        }
    }

    pub const fn is_float(self) -> bool {
        matches!(self, LoadOp::Flw)
    }
}

/// 支持的 store 指令。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoreOp {
    /// 32 位字存储（`int`）。
    Sw,
    /// 64 位双字存储（指针）。
    Sd,
    /// 32 位单精度浮点存储（`float`）。
    Fsw,
}

impl StoreOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            StoreOp::Sw => "sw",
            StoreOp::Sd => "sd",
            StoreOp::Fsw => "fsw",
        }
    }

    pub const fn is_float(self) -> bool {
        matches!(self, StoreOp::Fsw)
    }
}

/// 浮点二元运算（RV64F 单精度）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatBinOp {
    AddS,
    SubS,
    MulS,
    DivS,
}

impl FloatBinOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            FloatBinOp::AddS => "fadd.s",
            FloatBinOp::SubS => "fsub.s",
            FloatBinOp::MulS => "fmul.s",
            FloatBinOp::DivS => "fdiv.s",
        }
    }
}

/// 浮点比较（ordered 语义，结果写入整数寄存器 0/1）。
///
/// 只包含硬件直接支持的单精度比较；`!=`/`>`/`>=` 由后续 lowering 用
/// 取反或交换操作数实现（例如 `feq.s` + `xori`，或 `flt.s` 交换两个操作数）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatCmpOp {
    EqS,
    LtS,
    LeS,
}

impl FloatCmpOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            FloatCmpOp::EqS => "feq.s",
            FloatCmpOp::LtS => "flt.s",
            FloatCmpOp::LeS => "fle.s",
        }
    }
}

/// 浮点转换/搬运指令。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatCvtOp {
    /// `fcvt.s.w`：i32 -> f32。
    W2S,
    /// `fcvt.w.s`：f32 -> i32（向零截断）。
    S2W,
    /// `fmv.x.w`：f32 位模式搬进整数寄存器。
    FmvXW,
    /// `fmv.w.x`：整数寄存器位模式搬进 f32。
    FmvWX,
}

impl FloatCvtOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            FloatCvtOp::W2S => "fcvt.s.w",
            FloatCvtOp::S2W => "fcvt.w.s",
            FloatCvtOp::FmvXW => "fmv.x.w",
            FloatCvtOp::FmvWX => "fmv.w.x",
        }
    }
}

/// 条件分支谓词（有符号/无符号组合）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BranchOp {
    Eq,
    Ne,
    Lt,
    Ge,
    LtU,
    GeU,
    Gt,
    Le,
    GtU,
    LeU,
}

impl BranchOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            BranchOp::Eq => "beq",
            BranchOp::Ne => "bne",
            BranchOp::Lt => "blt",
            BranchOp::Ge => "bge",
            BranchOp::LtU => "bltu",
            BranchOp::GeU => "bgeu",
            BranchOp::Gt => "bgt",
            BranchOp::Le => "ble",
            BranchOp::GtU => "bgtu",
            BranchOp::LeU => "bleu",
        }
    }

    /// 是否是“直接对应硬件分支指令”的谓词（`bgt/ble` 是伪指令）。
    pub const fn is_direct(self) -> bool {
        matches!(
            self,
            BranchOp::Eq
                | BranchOp::Ne
                | BranchOp::Lt
                | BranchOp::Ge
                | BranchOp::LtU
                | BranchOp::GeU
        )
    }
}

/// 与零比较的分支（`beqz` / `bnez` 伪指令）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZeroBranchOp {
    Beqz,
    Bnez,
}

impl ZeroBranchOp {
    pub const fn mnemonic(self) -> &'static str {
        match self {
            ZeroBranchOp::Beqz => "beqz",
            ZeroBranchOp::Bnez => "bnez",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonics_are_stable() {
        assert_eq!(IntBinOp::AddW.mnemonic(), "addw");
        assert_eq!(IntBinOp::Sltu.mnemonic(), "sltu");
        assert_eq!(IntImmOp::Srai.mnemonic(), "srai");
        assert_eq!(LoadOp::Flw.mnemonic(), "flw");
        assert_eq!(StoreOp::Sd.mnemonic(), "sd");
        assert_eq!(FloatBinOp::DivS.mnemonic(), "fdiv.s");
        assert_eq!(FloatCmpOp::LeS.mnemonic(), "fle.s");
        assert_eq!(FloatCvtOp::S2W.mnemonic(), "fcvt.w.s");
        assert_eq!(BranchOp::GeU.mnemonic(), "bgeu");
        assert_eq!(ZeroBranchOp::Bnez.mnemonic(), "bnez");
    }

    #[test]
    fn width_and_class_helpers() {
        assert!(IntBinOp::MulW.is_word());
        assert!(!IntBinOp::Mul.is_word());
        assert!(LoadOp::Flw.is_float());
        assert!(!LoadOp::Ld.is_float());
        assert!(StoreOp::Fsw.is_float());
        assert!(!BranchOp::Gt.is_direct());
        assert!(BranchOp::Lt.is_direct());
    }
}
