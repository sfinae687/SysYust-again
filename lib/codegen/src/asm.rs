//! Asm 层表示：物理寄存器 + 可直接打印为 GNU as 语法的 RISC-V 汇编 AST。
//!
//! 与 MIR 的区别：
//!
//! - 寄存器是物理寄存器 [`PhysReg`]（打印成 ABI 名）；
//! - 指令已经是最终要输出的 RISC-V 指令/伪指令（`li`/`la`/`mv`/`call`/`ret` 等
//!   允许由 GNU as 展开）；
//! - 包含数据段/段/汇编指示符的表示（[`AsmGlobal`] / [`Section`] / [`DataItem`]）；
//! - 不包含栈槽/虚拟寄存器/块参数，这些在 MIR 层解决。
//!
//! 打印规则见 [`crate::printer`]。

use crate::inst::{
    BranchOp, FloatBinOp, FloatCmpOp, FloatCvtOp, IntBinOp, IntImmOp, LoadOp, StoreOp, ZeroBranchOp,
};
use crate::operand::{Label, MemOperand, Symbol};
use crate::reg::PhysReg;

/// 汇编段。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Text,
    Data,
    Rodata,
    Bss,
}

impl Section {
    /// GNU as 段指令。
    pub const fn directive(self) -> &'static str {
        match self {
            Section::Text => ".text",
            Section::Data => ".data",
            Section::Rodata => ".rodata",
            Section::Bss => ".bss",
        }
    }

    /// printer 的固定输出顺序：代码 → 只读数据 → 可写数据 → bss。
    pub const fn print_rank(self) -> u8 {
        match self {
            Section::Text => 0,
            Section::Data => 1,
            Section::Rodata => 2,
            Section::Bss => 3,
        }
    }
}

/// 数据段中的一个数据项。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DataItem {
    /// 32 位整数（`.word <value>`）。
    Int(i32),
    /// 32 位浮点（打印为 `.word 0x<bits>`，位精确）。
    Float(f32),
    /// 一段零填充（`.zero <bytes>`）。
    Zero(u32),
}

impl DataItem {
    /// 该项占用的字节数。
    pub const fn bytes(self) -> u32 {
        match self {
            DataItem::Int(_) | DataItem::Float(_) => 4,
            DataItem::Zero(bytes) => bytes,
        }
    }

    /// 是否表示全零数据（用于将来的 `.bss`/`zeroinitializer` 规范化）。
    pub fn is_zero(self) -> bool {
        match self {
            DataItem::Int(value) => value == 0,
            DataItem::Float(value) => value.to_bits() == 0,
            DataItem::Zero(_) => true,
        }
    }
}

/// 全局对象的数据表示。
#[derive(Clone, Debug, PartialEq)]
pub enum AsmGlobalData {
    /// 逐项数据（`.word` / `.zero` 混合）。
    Items(Vec<DataItem>),
    /// 整块零初始化（通常放 `.bss`，用 `.zero <size>`）。
    Zero(u32),
}

impl AsmGlobalData {
    /// 数据区总字节数。
    pub fn bytes(&self) -> u32 {
        match self {
            AsmGlobalData::Items(items) => items.iter().map(|item| item.bytes()).sum(),
            AsmGlobalData::Zero(bytes) => *bytes,
        }
    }
}

/// 全局对象（对应主 IR 的 `Global`，但已完成段/对齐/数据项选择）。
#[derive(Clone, Debug, PartialEq)]
pub struct AsmGlobal {
    pub name: String,
    pub section: Section,
    pub align: u32,
    pub data: AsmGlobalData,
}

impl AsmGlobal {
    pub fn new(name: impl Into<String>, section: Section, align: u32, data: AsmGlobalData) -> Self {
        Self {
            name: name.into(),
            section,
            align,
            data,
        }
    }

    /// 对象字节数。
    pub fn size(&self) -> u32 {
        self.data.bytes()
    }
}

/// 汇编基本块。
#[derive(Clone, Debug, PartialEq)]
pub struct AsmBlock {
    pub label: Label,
    pub insts: Vec<AsmInst>,
}

impl AsmBlock {
    pub fn new(label: impl Into<Label>) -> Self {
        Self {
            label: label.into(),
            insts: Vec::new(),
        }
    }
}

/// 汇编函数。
#[derive(Clone, Debug, PartialEq)]
pub struct AsmFunction {
    pub name: String,
    /// 是否输出 `.globl`（外部可见）。
    pub global: bool,
    pub blocks: Vec<AsmBlock>,
}

impl AsmFunction {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            global: true,
            blocks: Vec::new(),
        }
    }

    pub fn with_global(mut self, global: bool) -> Self {
        self.global = global;
        self
    }
}

/// 汇编模块：函数 + 全局数据。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AsmModule {
    pub functions: Vec<AsmFunction>,
    pub globals: Vec<AsmGlobal>,
}

impl AsmModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_function(&mut self, function: AsmFunction) {
        self.functions.push(function);
    }

    pub fn add_global(&mut self, global: AsmGlobal) {
        self.globals.push(global);
    }
}

/// 一条 RISC-V 汇编指令（含 GNU as 伪指令）。
///
/// 这是**可打印**表示：寄存器必须是物理寄存器，地址必须是物理寻址。
/// 伪指令（`li`/`la`/`mv`/`sext.w`/`j`/`call`/`ret`/`bgt` 等）允许由汇编器展开。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AsmInst {
    /// 整数二元运算：`<op> rd, lhs, rhs`。
    IntBin {
        op: IntBinOp,
        rd: PhysReg,
        lhs: PhysReg,
        rhs: PhysReg,
    },
    /// 整数立即数运算：`<op> rd, lhs, imm`。
    IntImm {
        op: IntImmOp,
        rd: PhysReg,
        lhs: PhysReg,
        imm: i64,
    },
    /// 加载：`<op> rd, offset(base)`。
    Load {
        op: LoadOp,
        rd: PhysReg,
        addr: MemOperand,
    },
    /// 存储：`<op> src, offset(base)`。
    Store {
        op: StoreOp,
        src: PhysReg,
        addr: MemOperand,
    },
    /// 浮点二元运算。
    FloatBin {
        op: FloatBinOp,
        rd: PhysReg,
        lhs: PhysReg,
        rhs: PhysReg,
    },
    /// 浮点比较，结果写入整数寄存器（0/1）。
    FloatCmp {
        op: FloatCmpOp,
        rd: PhysReg,
        lhs: PhysReg,
        rhs: PhysReg,
    },
    /// 浮点取负（`fsgnjn.s rd, src, src`）。
    FloatNeg { rd: PhysReg, src: PhysReg },
    /// 浮点转换/搬运。
    FloatCvt {
        op: FloatCvtOp,
        rd: PhysReg,
        src: PhysReg,
    },
    /// 条件分支：`<op> lhs, rhs, target`。
    Branch {
        op: BranchOp,
        lhs: PhysReg,
        rhs: PhysReg,
        target: Label,
    },
    /// 与零比较的分支：`beqz/bnez rs, target`。
    BranchZero {
        op: ZeroBranchOp,
        rs: PhysReg,
        target: Label,
    },
    /// 无条件跳转：`j target`。
    Jump(Label),
    /// 直接调用：`call symbol`。
    Call(Symbol),
    /// 尾调用：`tail symbol`。
    Tail(Symbol),
    /// 函数返回：`ret`。
    Ret,
    /// `rd = imm`（伪指令 `li`）。
    Li { rd: PhysReg, imm: i64 },
    /// `rd = &symbol`（伪指令 `la`，medany 代码模型）。
    La { rd: PhysReg, symbol: Symbol },
    /// `rd = src`（伪指令 `mv`）。
    Mv { rd: PhysReg, src: PhysReg },
    /// 32 位符号扩展（伪指令 `sext.w`）。
    SextW { rd: PhysReg, src: PhysReg },
    /// `nop`。
    Nop,
    /// 汇编注释（打印为 `# ...`，不进入机器码）。
    Comment(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inst::{BranchOp, IntBinOp, LoadOp};
    use crate::operand::MemOperand;
    use crate::reg::{A0, A1, SP};

    #[test]
    fn sections_have_expected_directives_and_rank() {
        assert_eq!(Section::Text.directive(), ".text");
        assert_eq!(Section::Data.directive(), ".data");
        assert_eq!(Section::Rodata.directive(), ".rodata");
        assert_eq!(Section::Bss.directive(), ".bss");
        assert!(Section::Text.print_rank() < Section::Bss.print_rank());
    }

    #[test]
    fn data_items_compute_sizes() {
        assert_eq!(DataItem::Int(1).bytes(), 4);
        assert_eq!(DataItem::Float(1.5).bytes(), 4);
        assert_eq!(DataItem::Zero(12).bytes(), 12);
        assert_eq!(
            AsmGlobalData::Items(vec![DataItem::Int(1), DataItem::Zero(8)]).bytes(),
            12
        );
        assert_eq!(AsmGlobalData::Zero(16).bytes(), 16);
    }

    #[test]
    fn globals_and_functions_are_constructible() {
        let global = AsmGlobal::new(
            "g",
            Section::Data,
            4,
            AsmGlobalData::Items(vec![DataItem::Int(1), DataItem::Int(2)]),
        );
        assert_eq!(global.size(), 8);

        let mut function = AsmFunction::new("main");
        let mut block = AsmBlock::new("main");
        block.insts.push(AsmInst::IntBin {
            op: IntBinOp::Add,
            rd: A0,
            lhs: A0,
            rhs: A1,
        });
        block.insts.push(AsmInst::Load {
            op: LoadOp::Lw,
            rd: A0,
            addr: MemOperand::new(SP, 0),
        });
        block.insts.push(AsmInst::Branch {
            op: BranchOp::Eq,
            lhs: A0,
            rhs: A1,
            target: Label::new("main.done"),
        });
        block.insts.push(AsmInst::Ret);
        function.blocks.push(block);

        let mut module = AsmModule::new();
        module.add_global(global);
        module.add_function(function);
        assert_eq!(module.globals.len(), 1);
        assert_eq!(module.functions.len(), 1);
        assert_eq!(module.functions[0].blocks[0].insts.len(), 4);
    }

    #[test]
    fn asm_inst_equality_is_structural() {
        let a = AsmInst::Mv { rd: A0, src: A1 };
        let b = AsmInst::Mv { rd: A0, src: A1 };
        let c = AsmInst::Mv { rd: A1, src: A0 };
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
