//! 代码生成表示层的测试公共模块（不单独作为测试 target）。

use sysyust_codegen::reg::{A0, A1, FA0, RA, SP};
use sysyust_codegen::{
    AsmBlock, AsmFunction, AsmGlobal, AsmGlobalData, AsmInst, AsmModule, BranchOp, DataItem,
    FloatBinOp, FloatCmpOp, FloatCvtOp, IntBinOp, IntImmOp, Label, LoadOp, MemOperand, Section,
    StoreOp, Symbol, ZeroBranchOp,
};

/// 手工构造一个覆盖主要 Asm 构造的模块，供 printer/assembler 测试复用。
pub fn sample_module() -> AsmModule {
    let mut function = AsmFunction::new("main");
    let mut entry = AsmBlock::new("entry");
    entry.insts.extend([
        AsmInst::Comment("prologue (example only, not generated yet)".into()),
        AsmInst::IntImm {
            op: IntImmOp::Addi,
            rd: SP,
            lhs: SP,
            imm: -32,
        },
        AsmInst::Store {
            op: StoreOp::Sd,
            src: RA,
            addr: MemOperand::new(SP, 24),
        },
        AsmInst::Li { rd: A0, imm: 42 },
        AsmInst::Call(Symbol::new("putint")),
        AsmInst::Load {
            op: LoadOp::Lw,
            rd: A0,
            addr: MemOperand::new(SP, 8),
        },
        AsmInst::IntBin {
            op: IntBinOp::AddW,
            rd: A1,
            lhs: A0,
            rhs: A0,
        },
        AsmInst::IntImm {
            op: IntImmOp::Addiw,
            rd: A1,
            lhs: A1,
            imm: -1,
        },
        AsmInst::BranchZero {
            op: ZeroBranchOp::Bnez,
            rs: A1,
            target: Label::new("main.done"),
        },
        AsmInst::Jump(Label::new("main.done")),
        AsmInst::FloatBin {
            op: FloatBinOp::AddS,
            rd: FA0,
            lhs: FA0,
            rhs: FA0,
        },
        AsmInst::FloatCvt {
            op: FloatCvtOp::W2S,
            rd: FA0,
            src: A0,
        },
        AsmInst::FloatCmp {
            op: FloatCmpOp::LtS,
            rd: A0,
            lhs: FA0,
            rhs: FA0,
        },
        AsmInst::Branch {
            op: BranchOp::Eq,
            lhs: A0,
            rhs: A1,
            target: Label::new("main.done"),
        },
        AsmInst::Ret,
    ]);

    let mut done = AsmBlock::new("main.done");
    done.insts
        .extend([AsmInst::Li { rd: A0, imm: 0 }, AsmInst::Ret]);
    function.blocks.extend([entry, done]);

    let mut module = AsmModule::new();
    module.add_function(function);
    module.add_global(AsmGlobal::new(
        "g",
        Section::Data,
        4,
        AsmGlobalData::Items(vec![DataItem::Int(1), DataItem::Int(-2), DataItem::Zero(8)]),
    ));
    module.add_global(AsmGlobal::new(
        "c",
        Section::Rodata,
        4,
        AsmGlobalData::Items(vec![DataItem::Float(1.5), DataItem::Float(-0.0)]),
    ));
    module.add_global(AsmGlobal::new(
        "z",
        Section::Bss,
        8,
        AsmGlobalData::Zero(24),
    ));
    module
}

/// 期望的完整 dump 文本（与 [`sample_module`] 一一对应）。
#[allow(dead_code)] // 只在 printer_snapshots 中使用；assemble 测试也会编译本模块。
pub const SAMPLE_MODULE_TEXT: &str = ".text
.globl main
.type main, @function
main:
entry:
  # prologue (example only, not generated yet)
  addi sp, sp, -32
  sd ra, 24(sp)
  li a0, 42
  call putint
  lw a0, 8(sp)
  addw a1, a0, a0
  addiw a1, a1, -1
  bnez a1, main.done
  j main.done
  fadd.s fa0, fa0, fa0
  fcvt.s.w fa0, a0
  flt.s a0, fa0, fa0
  beq a0, a1, main.done
  ret

main.done:
  li a0, 0
  ret
.size main, .-main

.data
.globl g
.type g, @object
.balign 4
g:
  .word 1
  .word -2
  .zero 8
.size g, 16

.rodata
.globl c
.type c, @object
.balign 4
c:
  .word 0x3FC00000
  .word 0x80000000
.size c, 8

.bss
.globl z
.type z, @object
.balign 8
z:
  .zero 24
.size z, 24
";
