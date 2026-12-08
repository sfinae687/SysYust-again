//! **可选的** Koopa IR 适配层（默认不参与构建）。
//!
//! 本项目的主 IR 是 `sysyust_ir`（见 docs/ir-architecture.md）中描述的
//! LLVM IR 子集/自研 IR；Koopa IR 只是一个可选的后端目标或参考实现，不是
//! 项目的主 IR。默认 workspace 不会编译这个 crate 的外部依赖。
//!
//! - 外部 crate：`koopa = "=0.0.11"`，通过 feature `koopa` 启用；
//! - 只有在显式启用 feature 时，才会编译并 re-export 外部 `koopa`；
//! - 后续如果决定把 Koopa 作为实验性后端，可以在这里放薄封装、文本 dump/parse
//!   和从主 IR 到 Koopa 的转换辅助。
//!
//! ```text
//! cargo check -p sysyust_koopa_ir --features koopa
//! cargo check-koopa                        # .cargo/config.toml 中的别名
//! cargo check --workspace --features koopa # 对定义了同名 feature 的成员生效
//! ```
//!
//! Koopa 0.0.11 只支持 `i32`，没有 `float`；因此它不能作为 SysY2022 的唯一 IR。
//! 设计约束和可选的实验后端方案见 `docs/koopa-ir.md`。

#[cfg(feature = "koopa")]
pub use koopa;
