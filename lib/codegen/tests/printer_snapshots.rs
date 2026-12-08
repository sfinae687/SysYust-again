//! Asm 层 printer 的快照测试。

mod common;

use sysyust_codegen::{format_module, AsmFunction, AsmModule};

#[test]
fn sample_module_matches_expected_snapshot() {
    let text = format_module(&common::sample_module());
    assert_eq!(text, common::SAMPLE_MODULE_TEXT);
}

#[test]
fn empty_module_prints_empty_string() {
    assert_eq!(format_module(&AsmModule::new()), "");
}

#[test]
fn function_without_globals_has_no_trailing_blank_section() {
    let mut function = AsmFunction::new("f");
    function.blocks.push(sysyust_codegen::AsmBlock::new("f"));
    let mut module = AsmModule::new();
    module.add_function(function);
    let text = format_module(&module);
    assert!(text.starts_with(".text\n"));
    assert!(text.ends_with(".size f, .-f\n"));
}
