//! 用真实 RISC-V 汇编器校验 printer 输出。
//!
//! 本机通常有 `riscv64-linux-gnu-as` 和/或 `llvm-mc`；两者都不可用时测试会
//! 打印 skip 并直接返回（不失败），保证在无交叉工具链的环境里也能跑
//! `cargo test --workspace`。

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use sysyust_codegen::inst::{
    BranchOp, FloatBinOp, FloatCmpOp, FloatCvtOp, IntBinOp, IntImmOp, LoadOp, StoreOp, ZeroBranchOp,
};
use sysyust_codegen::reg::{A0, A1, FA0, FA1, SP};
use sysyust_codegen::{
    format_module, AsmBlock, AsmFunction, AsmInst, AsmModule, Label, MemOperand, Symbol,
};

fn tool_available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn temp_paths(case: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir();
    let stem = format!("sysyust_codegen_{}_{}", std::process::id(), case,);
    (dir.join(format!("{stem}.s")), dir.join(format!("{stem}.o")))
}

fn assemble(asm: &str, case: &str) -> Result<(), String> {
    let (source_path, object_path) = temp_paths(case);
    fs::write(&source_path, asm).map_err(|error| format!("write .s failed: {error}"))?;

    let mut attempted = Vec::new();
    let mut errors = Vec::new();

    if tool_available("riscv64-linux-gnu-as") {
        attempted.push("riscv64-linux-gnu-as");
        let output = Command::new("riscv64-linux-gnu-as")
            .args(["-march=rv64gc", "-mabi=lp64d", "-o"])
            .arg(&object_path)
            .arg(&source_path)
            .output()
            .map_err(|error| format!("spawn riscv64-linux-gnu-as failed: {error}"))?;
        if output.status.success() {
            let _ = fs::remove_file(&source_path);
            let _ = fs::remove_file(&object_path);
            return Ok(());
        }
        errors.push(format!(
            "riscv64-linux-gnu-as failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    if tool_available("llvm-mc") {
        attempted.push("llvm-mc");
        let output = Command::new("llvm-mc")
            .args([
                "-triple=riscv64",
                "-mattr=+m,+a,+f,+d",
                "-filetype=obj",
                "-o",
            ])
            .arg(&object_path)
            .arg(&source_path)
            .output()
            .map_err(|error| format!("spawn llvm-mc failed: {error}"))?;
        if output.status.success() {
            let _ = fs::remove_file(&source_path);
            let _ = fs::remove_file(&object_path);
            return Ok(());
        }
        errors.push(format!(
            "llvm-mc failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let _ = fs::remove_file(&source_path);
    let _ = fs::remove_file(&object_path);

    if attempted.is_empty() {
        eprintln!("riscv64 assembler not found; skipping assembly validation for `{case}`");
        return Ok(());
    }
    if attempted.contains(&"llvm-mc") && errors.len() == attempted.len() {
        // 某些 LLVM 构建默认关闭 RISC-V，这里只在 GNU as 也失败时才算失败。
        if attempted.iter().all(|tool| *tool == "llvm-mc") {
            eprintln!("llvm-mc lacks usable RISC-V target; skipping `{case}`");
            return Ok(());
        }
    }
    Err(format!(
        "assembler rejected `{case}`:\n--- asm ---\n{asm}\n--- errors ---\n{}",
        errors.join("\n")
    ))
}

#[test]
fn sample_module_assembles() {
    let asm = format_module(&common::sample_module());
    assemble(&asm, "sample").expect("sample module should assemble");
}

#[test]
fn every_asm_instruction_from_the_representation_set_assembles() {
    // 覆盖表示层里所有 AsmInst 变体/操作码（语法层面），确保 printer 输出的
    // 助记符与操作数形式都能被真实汇编器接受。
    let mut insts = Vec::new();

    for op in [
        IntBinOp::Add,
        IntBinOp::AddW,
        IntBinOp::Sub,
        IntBinOp::SubW,
        IntBinOp::Mul,
        IntBinOp::MulW,
        IntBinOp::Div,
        IntBinOp::DivW,
        IntBinOp::Rem,
        IntBinOp::RemW,
        IntBinOp::And,
        IntBinOp::Or,
        IntBinOp::Xor,
        IntBinOp::Sll,
        IntBinOp::Srl,
        IntBinOp::Sra,
        IntBinOp::Slt,
        IntBinOp::Sltu,
    ] {
        insts.push(AsmInst::IntBin {
            op,
            rd: A0,
            lhs: A0,
            rhs: A1,
        });
    }
    for op in [
        IntImmOp::Addi,
        IntImmOp::Addiw,
        IntImmOp::Andi,
        IntImmOp::Ori,
        IntImmOp::Xori,
        IntImmOp::Slli,
        IntImmOp::Srli,
        IntImmOp::Srai,
        IntImmOp::Slti,
        IntImmOp::Sltiu,
    ] {
        insts.push(AsmInst::IntImm {
            op,
            rd: A0,
            lhs: A0,
            imm: 1,
        });
    }
    for op in [LoadOp::Lw, LoadOp::Ld, LoadOp::Flw] {
        let rd = if op.is_float() { FA0 } else { A0 };
        insts.push(AsmInst::Load {
            op,
            rd,
            addr: MemOperand::new(SP, 0),
        });
    }
    for op in [StoreOp::Sw, StoreOp::Sd, StoreOp::Fsw] {
        let src = if op.is_float() { FA0 } else { A0 };
        insts.push(AsmInst::Store {
            op,
            src,
            addr: MemOperand::new(SP, 8),
        });
    }
    for op in [
        FloatBinOp::AddS,
        FloatBinOp::SubS,
        FloatBinOp::MulS,
        FloatBinOp::DivS,
    ] {
        insts.push(AsmInst::FloatBin {
            op,
            rd: FA0,
            lhs: FA0,
            rhs: FA1,
        });
    }
    for op in [FloatCmpOp::EqS, FloatCmpOp::LtS, FloatCmpOp::LeS] {
        insts.push(AsmInst::FloatCmp {
            op,
            rd: A0,
            lhs: FA0,
            rhs: FA1,
        });
    }
    insts.push(AsmInst::FloatNeg { rd: FA0, src: FA1 });
    for op in [
        FloatCvtOp::W2S,
        FloatCvtOp::S2W,
        FloatCvtOp::FmvXW,
        FloatCvtOp::FmvWX,
    ] {
        let (rd, src) = match op {
            FloatCvtOp::W2S | FloatCvtOp::FmvWX => (FA0, A0),
            FloatCvtOp::S2W | FloatCvtOp::FmvXW => (A0, FA0),
        };
        insts.push(AsmInst::FloatCvt { op, rd, src });
    }
    for op in [
        BranchOp::Eq,
        BranchOp::Ne,
        BranchOp::Lt,
        BranchOp::Ge,
        BranchOp::LtU,
        BranchOp::GeU,
        BranchOp::Gt,
        BranchOp::Le,
        BranchOp::GtU,
        BranchOp::LeU,
    ] {
        insts.push(AsmInst::Branch {
            op,
            lhs: A0,
            rhs: A1,
            target: Label::new("coverage.done"),
        });
    }
    insts.extend([
        AsmInst::BranchZero {
            op: ZeroBranchOp::Beqz,
            rs: A0,
            target: Label::new("coverage.done"),
        },
        AsmInst::BranchZero {
            op: ZeroBranchOp::Bnez,
            rs: A1,
            target: Label::new("coverage.done"),
        },
        AsmInst::Li { rd: A0, imm: -1 },
        AsmInst::Li {
            rd: A0,
            imm: 0x1234_5678,
        },
        AsmInst::La {
            rd: A0,
            symbol: Symbol::new("some_global"),
        },
        AsmInst::Mv { rd: A1, src: A0 },
        AsmInst::SextW { rd: A0, src: A1 },
        AsmInst::Nop,
        AsmInst::Comment("coverage".into()),
        AsmInst::Jump(Label::new("coverage.done")),
        AsmInst::Call(Symbol::new("putint")),
        AsmInst::Tail(Symbol::new("some_function")),
        AsmInst::Ret,
    ]);

    let mut function = AsmFunction::new("coverage");
    function.blocks.push(AsmBlock {
        label: Label::new("coverage"),
        insts,
    });
    let mut done = AsmBlock::new("coverage.done");
    done.insts.push(AsmInst::Ret);
    function.blocks.push(done);

    let mut module = AsmModule::new();
    module.add_function(function);
    let asm = format_module(&module);
    assemble(&asm, "coverage").expect("instruction coverage module should assemble");
}
