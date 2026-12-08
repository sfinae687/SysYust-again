//! Asm 层打印器：把 [`AsmModule`] 输出为确定性的 GNU as 文本。
//!
//! 格式规范见 `docs/codegen-design.md`。要点：
//!
//! - 段顺序固定：`.text`（函数）→ `.data` → `.rodata` → `.bss`；
//! - 函数：`.globl`/`.type`、函数标签、基本块、指令、`.size`；
//! - 全局对象：`.globl`/`.type`/`.balign`、标签、`.word`/`.zero`、`.size`；
//! - 指令缩进 2 空格；标签顶格；注释用 `#`；
//! - `f32` 数据用 `.word 0x<bits>` 位精确输出；
//! - 输出以 `\n` 结尾，不包含时间戳/路径等非确定性内容。

use std::fmt::Write;

use crate::asm::{
    AsmBlock, AsmFunction, AsmGlobal, AsmGlobalData, AsmInst, AsmModule, DataItem, Section,
};
use crate::inst::{BranchOp, FloatCmpOp, IntBinOp, IntImmOp};

/// 打印整个汇编模块。
pub fn format_module(module: &AsmModule) -> String {
    let mut out = String::new();
    let mut first_section = true;

    // 1) 函数（.text）。
    if !module.functions.is_empty() {
        first_section = false;
        out.push_str(".text\n");
        for (index, function) in module.functions.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            format_function(function, &mut out);
        }
    }

    // 2) 全局对象：按段固定顺序输出，段内保持模块中的相对顺序。
    let mut globals = module.globals.iter().enumerate().collect::<Vec<_>>();
    globals.sort_by_key(|(index, global)| (global.section.print_rank(), *index));
    let mut current_section: Option<Section> = None;
    for (_, global) in globals {
        if current_section != Some(global.section) {
            if !first_section || !out.is_empty() {
                out.push('\n');
            }
            first_section = false;
            current_section = Some(global.section);
            out.push_str(global.section.directive());
            out.push('\n');
        }
        format_global(global, &mut out);
    }

    out
}

/// 打印一个函数（不包含前面的 `.text`）。
pub fn format_function(function: &AsmFunction, out: &mut String) {
    if function.global {
        let _ = writeln!(out, ".globl {}", function.name);
    }
    let _ = writeln!(out, ".type {}, @function", function.name);
    let _ = writeln!(out, "{}:", function.name);
    for (index, block) in function.blocks.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        format_block(block, out);
    }
    let _ = writeln!(out, ".size {}, .-{}", function.name, function.name);
}

/// 打印一个基本块（标签 + 指令）。
pub fn format_block(block: &AsmBlock, out: &mut String) {
    let _ = writeln!(out, "{}:", block.label);
    for inst in &block.insts {
        format_inst(inst, out);
    }
}

/// 打印一条指令。
pub fn format_inst(inst: &AsmInst, out: &mut String) {
    let _ = writeln!(out, "  {}", instruction_text(inst));
}

/// 返回一条指令的文本（不含缩进和换行）。
pub fn instruction_text(inst: &AsmInst) -> String {
    match inst {
        AsmInst::IntBin { op, rd, lhs, rhs } => {
            int_bin_text(*op, &format!("{rd}"), &format!("{lhs}"), &format!("{rhs}"))
        }
        AsmInst::IntImm { op, rd, lhs, imm } => {
            int_imm_text(*op, &format!("{rd}"), &format!("{lhs}"), *imm)
        }
        AsmInst::Load { op, rd, addr } => {
            format!("{} {rd}, {addr}", op.mnemonic())
        }
        AsmInst::Store { op, src, addr } => {
            format!("{} {src}, {addr}", op.mnemonic())
        }
        AsmInst::FloatBin { op, rd, lhs, rhs } => {
            format!("{} {rd}, {lhs}, {rhs}", op.mnemonic())
        }
        AsmInst::FloatCmp { op, rd, lhs, rhs } => {
            format!("{} {rd}, {lhs}, {rhs}", float_cmp_mnemonic(*op))
        }
        AsmInst::FloatNeg { rd, src } => format!("fsgnjn.s {rd}, {src}, {src}"),
        AsmInst::FloatCvt { op, rd, src } => format!("{} {rd}, {src}", op.mnemonic()),
        AsmInst::Branch {
            op,
            lhs,
            rhs,
            target,
        } => format!("{} {lhs}, {rhs}, {target}", branch_mnemonic(*op)),
        AsmInst::BranchZero { op, rs, target } => format!("{} {rs}, {target}", op.mnemonic()),
        AsmInst::Jump(target) => format!("j {target}"),
        AsmInst::Call(symbol) => format!("call {symbol}"),
        AsmInst::Tail(symbol) => format!("tail {symbol}"),
        AsmInst::Ret => "ret".to_string(),
        AsmInst::Li { rd, imm } => format!("li {rd}, {imm}"),
        AsmInst::La { rd, symbol } => format!("la {rd}, {symbol}"),
        AsmInst::Mv { rd, src } => format!("mv {rd}, {src}"),
        AsmInst::SextW { rd, src } => format!("sext.w {rd}, {src}"),
        AsmInst::Nop => "nop".to_string(),
        AsmInst::Comment(text) => format!("# {text}"),
    }
}

fn int_bin_text(op: IntBinOp, rd: &str, lhs: &str, rhs: &str) -> String {
    format!("{} {rd}, {lhs}, {rhs}", op.mnemonic())
}

fn int_imm_text(op: IntImmOp, rd: &str, lhs: &str, imm: i64) -> String {
    format!("{} {rd}, {lhs}, {imm}", op.mnemonic())
}

fn float_cmp_mnemonic(op: FloatCmpOp) -> &'static str {
    op.mnemonic()
}

fn branch_mnemonic(op: BranchOp) -> &'static str {
    op.mnemonic()
}

fn format_global(global: &AsmGlobal, out: &mut String) {
    let _ = writeln!(out, ".globl {}", global.name);
    let _ = writeln!(out, ".type {}, @object", global.name);
    let _ = writeln!(out, ".balign {}", global.align);
    let _ = writeln!(out, "{}:", global.name);
    match &global.data {
        AsmGlobalData::Items(items) => {
            for item in items {
                format_data_item(*item, out);
            }
        }
        AsmGlobalData::Zero(bytes) => {
            let _ = writeln!(out, "  .zero {bytes}");
        }
    }
    let _ = writeln!(out, ".size {}, {}", global.name, global.size());
}

fn format_data_item(item: DataItem, out: &mut String) {
    match item {
        DataItem::Int(value) => {
            let _ = writeln!(out, "  .word {value}");
        }
        DataItem::Float(value) => {
            // 位精确：不用 `.float` 的十进制格式，避免 assembler 的舍入差异。
            let _ = writeln!(out, "  .word 0x{:08X}", value.to_bits());
        }
        DataItem::Zero(bytes) => {
            let _ = writeln!(out, "  .zero {bytes}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::{AsmBlock, AsmFunction, AsmGlobal, AsmGlobalData, AsmInst, DataItem};
    use crate::inst::{IntBinOp, LoadOp, StoreOp};
    use crate::operand::{MemOperand, Symbol};
    use crate::reg::{A0, A1, RA, SP};

    #[test]
    fn instruction_text_formats_representative_instructions() {
        assert_eq!(
            instruction_text(&AsmInst::IntBin {
                op: IntBinOp::AddW,
                rd: A0,
                lhs: A0,
                rhs: A1
            }),
            "addw a0, a0, a1"
        );
        assert_eq!(
            instruction_text(&AsmInst::Load {
                op: LoadOp::Lw,
                rd: A0,
                addr: MemOperand::new(SP, -8)
            }),
            "lw a0, -8(sp)"
        );
        assert_eq!(
            instruction_text(&AsmInst::Store {
                op: StoreOp::Sd,
                src: RA,
                addr: MemOperand::new(SP, 0)
            }),
            "sd ra, 0(sp)"
        );
        assert_eq!(
            instruction_text(&AsmInst::Li { rd: A0, imm: 42 }),
            "li a0, 42"
        );
        assert_eq!(
            instruction_text(&AsmInst::Call(Symbol::new("putint"))),
            "call putint"
        );
        assert_eq!(instruction_text(&AsmInst::Ret), "ret");
        assert_eq!(
            instruction_text(&AsmInst::Comment("hello".into())),
            "# hello"
        );
    }

    #[test]
    fn modules_print_in_deterministic_section_order() {
        let mut function = AsmFunction::new("main");
        let mut block = AsmBlock::new("main");
        block.insts.push(AsmInst::Li { rd: A0, imm: 0 });
        block.insts.push(AsmInst::Ret);
        function.blocks.push(block);

        let mut module = AsmModule::new();
        module.add_function(function);
        module.add_global(AsmGlobal::new(
            "data_g",
            Section::Data,
            4,
            AsmGlobalData::Items(vec![DataItem::Int(1)]),
        ));
        module.add_global(AsmGlobal::new(
            "bss_g",
            Section::Bss,
            8,
            AsmGlobalData::Zero(16),
        ));
        module.add_global(AsmGlobal::new(
            "ro_g",
            Section::Rodata,
            4,
            AsmGlobalData::Items(vec![DataItem::Float(1.5)]),
        ));

        let text = format_module(&module);
        let text_pos = text.find(".text").unwrap();
        let data_pos = text.find(".data").unwrap();
        let rodata_pos = text.find(".rodata").unwrap();
        let bss_pos = text.find(".bss").unwrap();
        assert!(text_pos < data_pos);
        assert!(data_pos < rodata_pos);
        assert!(rodata_pos < bss_pos);
        assert!(text.contains(".globl main"));
        assert!(text.contains(".type main, @function"));
        assert!(text.contains(".size main, .-main"));
        assert!(text.contains(".word 0x3FC00000"));
        assert_eq!(text.matches(".size").count(), 4);
        assert!(text.ends_with('\n'));
    }
}
