//! RISC-V 代码生成的**表示层**（里程碑 C0，尚未实现 IR → 机器码的转换）。
//!
//! 本 crate 从 [`sysyust_ir`] 生成 RISC-V 汇编。目前只定义“各个构造的表示”：
//!
//! - [`reg`]：寄存器类、物理寄存器（ABI 名）、虚拟寄存器；
//! - [`inst`]：RISC-V 指令操作码分类（MIR/Asm 共用）；
//! - [`operand`]：标签、符号、汇编操作数、内存寻址；
//! - [`abi`]：RV64 / LP64D 调用约定常量表；
//! - [`mir`]：MIR——机器级但使用虚拟寄存器/块参数/栈槽的表示；
//! - [`asm`]：Asm——物理寄存器 + 段/数据/可打印指令的表示；
//! - [`printer`]：确定性的 GNU as 文本打印器。
//!
//! **本轮不包含**：IR → MIR lowering、block 参数消除、帧布局分配、寄存器分配、
//! 序言/尾声生成、优化。这些在后续 C1–C4 阶段实现；设计见
//! `docs/codegen-design.md`。
//!
//! 目标约定（RV64 / LP64D）：
//!
//! - `i32` 值在 GPR 中保持 sign-extended 64 位表示；`i32` 运算用 `*w` 指令；
//! - `f32` 在 F 寄存器中，使用 `flw/fsw` 与 `f*.s`；
//! - 指针/地址是 64 位；栈 16 字节对齐；
//! - 允许 GNU as 伪指令（`li/la/mv/sext.w/j/call/tail/ret` 等），由汇编器展开。
//!
//! ```text
//! lib/codegen/src/
//!   reg.rs      寄存器
//!   inst.rs     操作码分类
//!   operand.rs  标签/符号/操作数/寻址
//!   abi.rs      RV64 LP64D 调用约定
//!   mir.rs      MIR 表示
//!   asm.rs      Asm 表示
//!   printer.rs  Asm -> GNU as 文本
//! ```

#![forbid(unsafe_code)]

pub mod abi;
pub mod asm;
pub mod inst;
pub mod mir;
pub mod operand;
pub mod printer;
pub mod reg;

pub use abi::Abi;
pub use asm::{
    AsmBlock, AsmFunction, AsmGlobal, AsmGlobalData, AsmInst, AsmModule, DataItem, Section,
};
pub use inst::{
    BranchOp, FloatBinOp, FloatCmpOp, FloatCvtOp, IntBinOp, IntImmOp, LoadOp, StoreOp, ZeroBranchOp,
};
pub use mir::{
    FrameLayout, MirAddr, MirBlock, MirFunction, MirInst, MirModule, MirOperand, MirTerminator,
    MirType, StackSlot, StackSlotId, VRegData,
};
pub use operand::{AsmOperand, Label, MemOperand, Symbol};
pub use printer::{format_block, format_function, format_inst, format_module, instruction_text};
pub use reg::{PhysReg, RegClass, VReg};
