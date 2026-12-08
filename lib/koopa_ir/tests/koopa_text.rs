//! Koopa 文本适配层的集成测试（仅在 `--features koopa` 下编译）。
//!
//! 默认 `cargo test --workspace` 不会启用 feature，因此这些测试不会编译或运行；
//! 使用 `cargo test-koopa` / `cargo test -p sysyust_koopa_ir --features koopa`。

#![cfg(feature = "koopa")]

use sysyust_koopa_ir::text::{dump_program, parse_program, roundtrip_program, TextError};

const LOOP_PROGRAM: &str = r#"
fun @sum(@n: i32): i32 {
%entry:
  jump %loop(0, 0)

%loop(%i: i32, %acc: i32):
  %cond = lt %i, @n
  br %cond, %body, %exit

%body:
  %ni = add %i, 1
  %nacc = add %acc, %i
  jump %loop(%ni, %nacc)

%exit:
  ret %acc
}
"#;

const GLOBAL_PROGRAM: &str = r#"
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
fn parses_functions_globals_and_block_parameters() {
    let program = parse_program(GLOBAL_PROGRAM).expect("global program should parse");
    let text = dump_program(&program);
    assert!(text.contains("fun @main"), "dump:\n{text}");
    assert!(text.contains("global @g"), "dump:\n{text}");

    let loop_program = parse_program(LOOP_PROGRAM).expect("loop program should parse");
    let loop_text = dump_program(&loop_program);
    assert!(loop_text.contains("@sum"), "dump:\n{loop_text}");
    assert!(loop_text.contains("%loop"), "dump:\n{loop_text}");
}

#[test]
fn roundtrip_is_deterministic() {
    let first = roundtrip_program(GLOBAL_PROGRAM).expect("roundtrip");
    let second = roundtrip_program(&first).expect("second roundtrip");
    assert_eq!(first, second);

    let loop_first = roundtrip_program(LOOP_PROGRAM).expect("loop roundtrip");
    let loop_second = roundtrip_program(&loop_first).expect("second loop roundtrip");
    assert_eq!(loop_first, loop_second);
}

#[test]
fn empty_program_roundtrips() {
    let program = parse_program("").expect("empty program should parse");
    let text = dump_program(&program);
    assert!(parse_program(&text).is_ok());
}

#[test]
fn invalid_text_returns_structured_error() {
    // 截断的输入（EOF）也必须返回 Err；koopa 对部分 EOF 错误只给空消息。
    assert!(parse_program("fun @broken(").is_err());

    let error = parse_program("garbage")
        .err()
        .expect("invalid syntax must fail");
    match &error {
        TextError::Normal(message) | TextError::Fatal(message) => {
            assert!(!message.is_empty());
        }
    }
    assert!(error.to_string().contains("koopa parse error"));
}

#[test]
fn re_export_is_available_under_feature() {
    // 直接使用 re-export 的 koopa crate，确认 feature 依赖正确暴露。
    let _program = sysyust_koopa_ir::koopa::ir::Program::new();
}
