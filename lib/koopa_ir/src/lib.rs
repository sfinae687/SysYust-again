//! **可选的** Koopa IR 适配层（默认不参与构建）。
//!
//! 本项目的主 IR 是 `sysyust_ir`（见 `docs/ir-architecture.md`）中描述的
//! LLVM IR 子集/自研 IR；Koopa IR 只是一个可选的后端目标或参考实现，不是
//! 项目的主 IR。默认 workspace 不会编译这个 crate 的外部依赖。
//!
//! - 外部 crate：`koopa = "=0.0.11"`，通过 feature `koopa` 启用；
//! - 只有在显式启用 feature 时，才会编译并 re-export 外部 `koopa`；
//! - feature `koopa` 还提供 [`text`] 模块：把 Koopa 文本解析成内存 form、
//!   把内存 form 输出回文本（基于 `koopa::front::Driver` / `koopa::back::KoopaGenerator`）；
//! - 本 crate **不依赖 `sysyust_ir`**：AST/主 IR → Koopa 的转换如果要做，应放在
//!   独立的可选 crate/feature 中，避免 Koopa 反向污染主链路（见 `docs/koopa-ir.md`）。
//!
//! ```text
//! cargo check -p sysyust_koopa_ir --features koopa
//! cargo check-koopa                        # .cargo/config.toml 中的别名
//! cargo test-koopa                         # 可选适配层的测试
//! cargo check --workspace --features koopa # 对定义了同名 feature 的成员生效
//! ```
//!
//! Koopa 0.0.11 只支持 `i32`，没有 `float`；因此它不能作为 SysY2022 的唯一 IR。
//! 设计约束、映射规则和可选的实验后端方案见 `docs/koopa-ir.md`。
//!
//! 注意：Koopa 0.0.11 使用 edition 2024，启用本 crate 的 `koopa` feature 需要
//! 比默认 workspace 的 `rust-version = 1.81` 更新的工具链（Rust ≥ 1.85）；
//! 默认构建不受影响。

#[cfg(feature = "koopa")]
pub use koopa;

/// Koopa IR 文本形态的解析/输出辅助（仅在 feature `koopa` 下编译）。
///
/// 这个模块只做“文本 ↔ 内存 form”的转换，不涉及 SysY AST 或主 IR：
/// 它是后续做实验后端（AST/主 IR → Koopa）时可以复用的最薄一层。
#[cfg(feature = "koopa")]
pub mod text {
    use std::fmt;

    use koopa::back::KoopaGenerator;
    use koopa::front::span::Error as KoopaFrontError;
    use koopa::front::Driver;
    use koopa::ir::Program;

    /// Koopa 文本解析错误。
    ///
    /// 启用 `koopa/no-front-logger` 后，koopa 的解析器不再直接向 stderr 打印，
    /// 而是把错误消息放进 `Normal`/`Fatal` 两个变体。
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum TextError {
        /// 普通解析/语义错误。
        Normal(String),
        /// 致命错误。
        Fatal(String),
    }

    impl TextError {
        /// 错误消息。
        pub fn message(&self) -> &str {
            match self {
                TextError::Normal(message) | TextError::Fatal(message) => message,
            }
        }

        /// 是否致命。
        pub fn is_fatal(&self) -> bool {
            matches!(self, TextError::Fatal(_))
        }
    }

    impl fmt::Display for TextError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                TextError::Normal(message) => write!(f, "koopa parse error: {message}"),
                TextError::Fatal(message) => write!(f, "koopa fatal parse error: {message}"),
            }
        }
    }

    impl std::error::Error for TextError {}

    impl From<KoopaFrontError> for TextError {
        fn from(error: KoopaFrontError) -> Self {
            match error {
                KoopaFrontError::Normal(message) => TextError::Normal(message),
                KoopaFrontError::Fatal(message) => TextError::Fatal(message),
            }
        }
    }

    /// 解析文本 form Koopa IR。
    pub fn parse_program(text: &str) -> Result<Program, TextError> {
        let driver: Driver<std::io::Cursor<&str>> = Driver::from(text);
        driver.generate_program().map_err(TextError::from)
    }

    /// 把内存 form Koopa IR 输出成文本。
    ///
    /// 输出是确定性的 `koopa::back::KoopaGenerator` 文本；写 `Vec<u8>` 不会失败，
    /// 因此这个函数不返回 `Result`。
    pub fn dump_program(program: &Program) -> String {
        let mut generator = KoopaGenerator::new(Vec::new());
        generator
            .generate_on(program)
            .expect("writing Koopa IR text into Vec<u8> cannot fail");
        String::from_utf8(generator.writer()).expect("Koopa IR text is valid UTF-8")
    }

    /// 文本 → 内存 form → 文本 的 round-trip。
    pub fn roundtrip_program(text: &str) -> Result<String, TextError> {
        let program = parse_program(text)?;
        Ok(dump_program(&program))
    }
}

#[cfg(all(test, feature = "koopa"))]
mod tests {
    use super::text::{dump_program, parse_program, roundtrip_program};

    const SAMPLE: &str = r#"
decl @putint(i32): i32

global @g = alloc [i32, 3], {1, 2, 3}

fun @main(): i32 {
%entry:
  %0 = getelemptr @g, 0
  %1 = load %0
  call @putint(%1)
  ret %1
}
"#;

    #[test]
    fn parses_and_dumps_text_form() {
        let program = parse_program(SAMPLE).expect("sample program should parse");
        let text = dump_program(&program);
        assert!(text.contains("fun @main"));
        assert!(text.contains("global @g"));
        assert!(text.contains("ret %1"));
    }

    #[test]
    fn roundtrip_is_stable() {
        let first = roundtrip_program(SAMPLE).expect("roundtrip");
        let second = roundtrip_program(&first).expect("second roundtrip");
        assert_eq!(first, second);
    }

    #[test]
    fn invalid_text_returns_an_error() {
        // 语法错误应返回 Err；非 EOF 错误带可读消息。
        assert!(parse_program("fun @broken(").is_err());
        let error = parse_program("garbage").err().expect("must fail");
        assert!(!error.message().is_empty());
    }
}
