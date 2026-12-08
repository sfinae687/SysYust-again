//! 汇编操作数：标签、符号、寄存器/立即数操作数与内存寻址。
//!
//! 这些类型只描述「怎么引用一个值」，不负责打印格式；打印规则集中在
//! [`crate::printer`]。

use std::fmt;

use crate::reg::PhysReg;

/// 汇编标签（函数入口、基本块等）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Label(String);

impl Label {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Label {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl From<String> for Label {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

/// 汇编符号（全局变量/函数名）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Symbol(String);

impl Symbol {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Symbol {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl From<String> for Symbol {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

/// 汇编指令的普通操作数。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AsmOperand {
    Reg(PhysReg),
    Imm(i64),
    Symbol(Symbol),
}

impl fmt::Display for AsmOperand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AsmOperand::Reg(reg) => write!(f, "{reg}"),
            AsmOperand::Imm(imm) => write!(f, "{imm}"),
            AsmOperand::Symbol(symbol) => write!(f, "{symbol}"),
        }
    }
}

/// 内存操作数：`offset(base)`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemOperand {
    pub base: PhysReg,
    pub offset: i64,
}

impl MemOperand {
    pub const fn new(base: PhysReg, offset: i64) -> Self {
        Self { base, offset }
    }

    /// 偏移为 0 的 `(base)` 形式。
    pub const fn zero_offset(base: PhysReg) -> Self {
        Self::new(base, 0)
    }
}

impl fmt::Display for MemOperand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.offset, self.base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reg::{A0, SP};

    #[test]
    fn labels_and_symbols_are_distinct_newtypes() {
        let label = Label::new("main");
        let symbol = Symbol::new("main");
        assert_eq!(label.as_str(), "main");
        assert_eq!(symbol.as_str(), "main");
        assert_eq!(label.to_string(), "main");
        assert_eq!(symbol.to_string(), "main");
        assert_eq!(Label::from("x"), Label::new("x"));
        assert_eq!(Symbol::from(String::from("x")), Symbol::new("x"));
    }

    #[test]
    fn operands_print_as_expected() {
        assert_eq!(AsmOperand::Reg(A0).to_string(), "a0");
        assert_eq!(AsmOperand::Imm(-12).to_string(), "-12");
        assert_eq!(AsmOperand::Symbol(Symbol::new("g")).to_string(), "g");
    }

    #[test]
    fn memory_operands_print_offset_and_base() {
        assert_eq!(MemOperand::new(SP, -16).to_string(), "-16(sp)");
        assert_eq!(MemOperand::zero_offset(SP).to_string(), "0(sp)");
    }
}
