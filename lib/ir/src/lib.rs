//! 主 IR：LLVM IR 子集 / 自研 typed SSA IR（**设计阶段，尚未实现**）。
//!
//! 本 crate 是编译器的主 IR 边界：
//!
//! - `sysyust_ir_emitter` 把 `sysyust_ast::Program` 降到这里；
//! - `sysyust_codegen` 从这里生成 RISC-V 汇编；
//! - 解释器暂时直接解释 AST，作为 lowering 的语义参考实现。
//!
//! 设计目标是 **语义上兼容 LLVM IR 的一个受限子集**，但实现上不依赖 LLVM：
//! 使用项目自己的类型/模块/函数/基本块/指令表示，后续需要时再加 LLVM 导出层。
//!
//! 当前已确定的决策：
//!
//! - 合并值使用**基本块参数**，内部 IR 不出现 phi；
//! - 函数参数单独存放，entry block 没有块参数；
//! - **dump 使用 LLVM 语法**，打印时把块参数机械降级成 phi；
//! - **builder 分两层**：`ModuleBuilder` 管理模块/全局/函数声明，
//!   `FunctionBuilder` 借用单个函数管理基本块、块参数、指令和 terminator；
//!   verifier 也以 trait 提供；
//! - V1 不维护 IR 级 Span 旁表，调试信息不是本阶段重点。
//!
//! Koopa IR 不是本 crate 的基础，也不在主链路上；它只是 `sysyust_koopa_ir`
//! 中一个默认关闭的可选实验目标。Koopa 0.0.11 只有 `i32`，无法覆盖 SysY2022
//! 的 `float`。
//!
//! 主 IR 的类型系统、指令集、AST 映射约定、verifier 和里程碑见：
//! `docs/ir-architecture.md`；Koopa 的关系见 `docs/koopa-ir.md`。
//!
//! 当前 crate 只有文档骨架，没有导出任何 IR 类型；实现从里程碑 I0 开始。
