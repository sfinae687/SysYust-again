//! MIR（Machine IR）：机器级、但使用虚拟寄存器的中间表示。
//!
//! MIR 是主 IR 与可打印汇编之间的稳定目标表示：
//!
//! - 指令已选择成 RISC-V 语义（`addw`/`lw`/`fadd.s` …），但寄存器还是 [`VReg`]；
//! - 保留基本块参数/边实参，供后续 block 参数消除（parallel copy）使用；
//! - 带栈槽（[`StackSlot`]）与帧布局（[`FrameLayout`]）的**表示**；
//!   具体偏移分配、寄存器分配、序言/尾声生成属于后续阶段；
//! - 全局数据/段由 Asm 层表示（[`crate::asm`]），MIR 只描述函数体。
//!
//! 规范见 `docs/codegen-design.md`。本轮只定义表示，不做 IR → MIR 的转换。

use crate::inst::{FloatBinOp, FloatCmpOp, FloatCvtOp, IntBinOp, IntImmOp, LoadOp, StoreOp};
use crate::operand::{Label, Symbol};
use crate::reg::{PhysReg, RegClass, VReg};

/// MIR 中值的类型（与主 IR 的 `TypeId` 解耦，避免表示层绑定主 IR 数据结构）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MirType {
    /// 32 位整数（RV64 上在 GPR 中保持 sign-extended 64 位表示）。
    I32,
    /// 32 位单精度浮点。
    F32,
    /// 64 位指针/地址。
    Ptr,
}

impl MirType {
    /// 该类型值所在的寄存器类。
    pub const fn reg_class(self) -> RegClass {
        match self {
            MirType::I32 | MirType::Ptr => RegClass::Gpr,
            MirType::F32 => RegClass::Fpr,
        }
    }

    /// 该类型在 RV64 上的自然对齐。
    pub const fn align(self) -> u32 {
        match self {
            MirType::Ptr => 8,
            MirType::I32 | MirType::F32 => 4,
        }
    }
}

/// 一个虚拟寄存器：寄存器类 + 可选类型（未定型临时值可为 `None`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VRegData {
    pub class: RegClass,
    pub ty: Option<MirType>,
}

impl VRegData {
    pub const fn new(class: RegClass, ty: Option<MirType>) -> Self {
        Self { class, ty }
    }
}

/// 栈槽标识（索引 [`FrameLayout::slots`]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StackSlotId(u32);

impl StackSlotId {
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

impl std::fmt::Display for StackSlotId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "slot{}", self.0)
    }
}

/// 栈槽：大小/对齐已知，`offset` 由后续帧布局分配阶段填写。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackSlot {
    pub size: u32,
    pub align: u32,
    /// 相对于栈帧基址的偏移；`None` 表示尚未分配。
    pub offset: Option<i64>,
}

impl StackSlot {
    pub const fn new(size: u32, align: u32) -> Self {
        Self {
            size,
            align,
            offset: None,
        }
    }
}

/// 帧布局的表示。
///
/// 目前只保存“有哪些栈槽/需要保存哪些寄存器/帧大小”；具体布局算法在后续
/// 帧布局阶段实现，并回填 [`StackSlot::offset`] 与 [`FrameLayout::frame_size`]。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameLayout {
    pub slots: Vec<StackSlot>,
    /// 调用其他函数时预留的传出参数区大小（字节，16 字节对齐后写入帧大小）。
    pub outgoing_arg_bytes: u32,
    /// 需要保存/恢复的物理寄存器（被调用者保存寄存器 + 可能用到的 `ra`）。
    pub saved_regs: Vec<PhysReg>,
    /// 是否需要保存 `ra`（函数内出现 call/tail 时为 true）。
    pub ra_saved: bool,
    /// 计算后的帧大小（16 字节对齐）；`None` 表示尚未分配。
    pub frame_size: Option<u32>,
}

impl FrameLayout {
    /// 添加一个栈槽，返回其 ID。
    ///
    /// `align` 必须是 2 的幂；`size` 允许为 0（表示零字节对象，具体 lowering 应
    /// 拒绝零尺寸对象，见主 IR 的内存格式）。
    pub fn add_slot(&mut self, size: u32, align: u32) -> StackSlotId {
        assert!(
            align.is_power_of_two(),
            "stack slot alignment must be a power of two"
        );
        let id = StackSlotId::new(self.slots.len() as u32);
        self.slots.push(StackSlot::new(size, align));
        id
    }

    pub fn slot(&self, slot: StackSlotId) -> Option<&StackSlot> {
        self.slots.get(slot.index())
    }

    pub fn slot_mut(&mut self, slot: StackSlotId) -> Option<&mut StackSlot> {
        self.slots.get_mut(slot.index())
    }
}

/// MIR 操作数。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirOperand {
    /// 虚拟寄存器。
    Reg(VReg),
    /// 立即数。
    Imm(i64),
    /// 符号（全局地址/函数）。
    Symbol(Symbol),
    /// 栈槽地址（后续 lowering 会把 alloca 变成栈槽引用）。
    StackSlot(StackSlotId),
}

/// MIR 内存寻址：`offset(base)`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirAddr {
    pub base: VReg,
    pub offset: i64,
}

impl MirAddr {
    pub const fn new(base: VReg, offset: i64) -> Self {
        Self { base, offset }
    }

    pub const fn zero_offset(base: VReg) -> Self {
        Self::new(base, 0)
    }
}

/// MIR 指令（不含终结指令）。
///
/// 指令选择阶段会把主 IR 的 `Binary`/`Compare`/`Load`/`Store`/`GEP` 等映射到这里；
/// 本轮只定义表示，不实现选择。伪指令 `Li`/`La`/`Mv`/`Comment` 保留到 Asm 层。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirInst {
    /// 整数二元运算：`rd = lhs op rhs`。
    IntBin {
        op: IntBinOp,
        rd: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// 整数立即数运算：`rd = lhs op imm`。
    IntImm {
        op: IntImmOp,
        rd: VReg,
        lhs: VReg,
        imm: i64,
    },
    /// 加载：`rd = mem[addr]`。
    Load { op: LoadOp, rd: VReg, addr: MirAddr },
    /// 存储：`mem[addr] = src`。
    Store {
        op: StoreOp,
        src: VReg,
        addr: MirAddr,
    },
    /// 浮点二元运算。
    FloatBin {
        op: FloatBinOp,
        rd: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// 浮点比较，结果写入整数虚拟寄存器（0/1）。
    FloatCmp {
        op: FloatCmpOp,
        rd: VReg,
        lhs: VReg,
        rhs: VReg,
    },
    /// 浮点取负（`fsgnjn.s`）。
    FloatNeg { rd: VReg, src: VReg },
    /// 浮点转换/搬运。
    FloatCvt { op: FloatCvtOp, rd: VReg, src: VReg },
    /// `rd = imm`。
    Li { rd: VReg, imm: i64 },
    /// `rd = &symbol`。
    La { rd: VReg, symbol: Symbol },
    /// `rd = src`。
    Mv { rd: VReg, src: VReg },
    /// 符号扩展 32 位：`rd = sext32(src)`（伪指令 `sext.w`）。
    SextW { rd: VReg, src: VReg },
    /// 通用拷贝：`dst = src`（源可以是立即数/符号/栈槽）。
    Copy { dst: VReg, src: MirOperand },
    /// 栈槽地址物化：`dst = &slot`。
    StackAddr { dst: VReg, slot: StackSlotId },
    /// 并行拷贝：所有赋值语义上同时发生（用于 block 参数消除 / phi 降级）。
    ParallelCopy(Vec<(VReg, MirOperand)>),
    /// 注释（不进入机器码）。
    Comment(String),
}

/// MIR 终结指令。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirTerminator {
    /// 跳到目标块，并传入目标块参数。
    Jump {
        target: Label,
        args: Vec<MirOperand>,
    },
    /// 条件分支；两个目标块各带自己的实参。
    Branch {
        cond: VReg,
        then_label: Label,
        then_args: Vec<MirOperand>,
        else_label: Label,
        else_args: Vec<MirOperand>,
    },
    /// 函数返回；`void` 函数用 `None`。
    Return(Option<MirOperand>),
}

/// MIR 基本块。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirBlock {
    pub label: Label,
    /// 块参数（合流值的表示；后续 pass 会消除）。
    pub params: Vec<VReg>,
    pub insts: Vec<MirInst>,
    pub terminator: MirTerminator,
}

/// MIR 函数。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirFunction {
    pub name: String,
    /// 函数参数对应的虚拟寄存器。
    pub params: Vec<VReg>,
    pub blocks: Vec<MirBlock>,
    pub vregs: Vec<VRegData>,
    pub frame: FrameLayout,
    /// 是否是仅有声明（无函数体）的函数。
    pub is_declaration: bool,
}

impl MirFunction {
    /// 创建空函数。
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            params: Vec::new(),
            blocks: Vec::new(),
            vregs: Vec::new(),
            frame: FrameLayout::default(),
            is_declaration: false,
        }
    }

    /// 新增一个虚拟寄存器。
    pub fn new_vreg(&mut self, class: RegClass, ty: Option<MirType>) -> VReg {
        let reg = VReg::new(self.vregs.len() as u32);
        self.vregs.push(VRegData::new(class, ty));
        reg
    }

    /// 计算并返回 `reg` 的寄存器类/类型。
    pub fn vreg_data(&self, reg: VReg) -> Option<&VRegData> {
        self.vregs.get(reg.index())
    }
}

/// MIR 模块。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MirModule {
    pub functions: Vec<MirFunction>,
}

impl MirModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn function(&self, index: usize) -> Option<&MirFunction> {
        self.functions.get(index)
    }

    pub fn function_mut(&mut self, index: usize) -> Option<&mut MirFunction> {
        self.functions.get_mut(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reg::{RegClass, VReg};

    #[test]
    fn mir_types_map_to_register_classes() {
        assert_eq!(MirType::I32.reg_class(), RegClass::Gpr);
        assert_eq!(MirType::Ptr.reg_class(), RegClass::Gpr);
        assert_eq!(MirType::F32.reg_class(), RegClass::Fpr);
        assert_eq!(MirType::Ptr.align(), 8);
        assert_eq!(MirType::I32.align(), 4);
    }

    #[test]
    fn frame_layout_tracks_slots_and_alignment() {
        let mut frame = FrameLayout::default();
        let a = frame.add_slot(4, 4);
        let b = frame.add_slot(8, 8);
        assert_eq!(a.index(), 0);
        assert_eq!(b.index(), 1);
        assert_eq!(frame.slots.len(), 2);
        assert_eq!(frame.slot(a).unwrap().size, 4);
        assert_eq!(frame.slot(b).unwrap().align, 8);
        assert!(frame.slot(a).unwrap().offset.is_none());
        frame.slot_mut(a).unwrap().offset = Some(-4);
        assert_eq!(frame.slot(a).unwrap().offset, Some(-4));
    }

    #[test]
    fn function_allocates_vregs_with_types() {
        let mut function = MirFunction::new("f");
        let a = function.new_vreg(RegClass::Gpr, Some(MirType::I32));
        let b = function.new_vreg(RegClass::Fpr, Some(MirType::F32));
        assert_eq!(a, VReg::new(0));
        assert_eq!(b, VReg::new(1));
        assert_eq!(function.vreg_data(a).unwrap().class, RegClass::Gpr);
        assert_eq!(function.vreg_data(b).unwrap().ty, Some(MirType::F32));
        assert!(function.vreg_data(VReg::new(99)).is_none());
    }

    #[test]
    fn mir_operands_and_terminators_are_constructible() {
        let block = MirBlock {
            label: Label::new("entry"),
            params: vec![VReg::new(0)],
            insts: vec![MirInst::Comment("hello".into())],
            terminator: MirTerminator::Return(Some(MirOperand::Reg(VReg::new(0)))),
        };
        assert_eq!(block.label.as_str(), "entry");
        assert_eq!(
            block.terminator,
            MirTerminator::Return(Some(MirOperand::Reg(VReg::new(0))))
        );
    }
}
