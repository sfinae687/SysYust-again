//! 主 IR：LLVM IR 子集 / 自研 typed SSA IR（**I0/I1：数据结构、Builder、Verifier、dump**）。
//!
//! 本 crate 是编译器的主 IR 边界：
//!
//! - `sysyust_ir_emitter` 把 `sysyust_ast::Program` 降到这里；
//! - `sysyust_codegen` 从这里生成 RISC-V 汇编；
//! - 解释器是规划中的 AST 解释器（尚未实现），将作为 lowering 的语义参考。
//!
//! 设计目标是 **语义上兼容 LLVM IR 的一个受限子集**，但实现上不依赖 LLVM：
//! 使用项目自己的类型/模块/函数/基本块/指令表示，后续需要时再加 LLVM 导出层。
//!
//! 当前已确定的决策：
//!
//! - 合并值使用**基本块参数**，内部 IR 不出现 phi；
//! - 函数参数单独存放，entry block 没有块参数；
//! - **dump 使用 LLVM 语法**，打印时把块参数机械降级成 phi；
//! - **builder 分两层**：`ModuleBuilder` 管理类型驻留、模块/全局/函数声明；
//!   `FunctionBuilder` 管理单个函数的基本块、块参数、指令和 terminator；
//!   verifier 也以 trait 提供；
//! - **内存格式显式定义**：`Module` 携带 `DataLayout`（V1 固定 RV64 / LP64D，
//!   ptr 8 字节、i32/f32 4 字节、栈 16 字节对齐、小端），类型通过模块私有的
//!   `TypeTable` 驻留；数组行优先无 padding、全局初始化镜像、`alloca` 只在
//!   entry block、自然对齐访问、GEP 带 inbounds 语义、禁止类型双关和聚合
//!   load/store；完整规范见文档“内存模型与内存格式”一节；
//! - SSA 值放在 `Function::values` arena（`ValueId` 索引），函数声明/定义用
//!   `is_declaration` 区分；
//! - dump 使用 LLVM opaque pointer 语法，并打印 `target datalayout`、全局对象的
//!   `global`/`constant`、`declare`、嵌套初始化和 `alloca`/`load`/`store` 的
//!   `align`（GEP 打印 `inbounds`，不打印 align）；
//! - V1 不维护 IR 级 Span 旁表，调试信息不是本阶段重点。
//!
//! Koopa IR 不是本 crate 的基础，也不在主链路上；它只是 `sysyust_koopa_ir`
//! 中一个默认关闭的可选实验目标。Koopa 0.0.11 只有 `i32`，无法覆盖 SysY2022
//! 的 `float`。
//!
//! 主 IR 的类型系统、指令集、AST 映射约定、verifier 和里程碑见：
//! `docs/ir-architecture.md`；审查记录见 `docs/ir-design-review.md`；
//! Koopa 的关系见 `docs/koopa-ir.md`。

pub mod builder;
pub mod dump;
pub mod error;
pub mod id;
pub mod model;
pub mod ty;
pub mod verify;

pub use builder::{DefaultFunctionBuilder, DefaultModuleBuilder, FunctionBuilder, ModuleBuilder};
pub use dump::dump_module;
pub use error::{BuildResult, IrError};
pub use id::{BlockId, FunctionId, GlobalId, InstructionId, ValueId};
pub use model::{
    BasicBlock, BinaryOp, Constant, DataLayout, Edge, Function, FunctionType, Global, GlobalInit,
    Instruction, Module, Pred, Terminator, ValueData, ValueKind,
};
pub use ty::{Type, TypeId, TypeTable};
pub use verify::{DefaultVerifier, IrVerifier};
