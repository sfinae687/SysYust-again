//! MIR 表示层测试：虚拟寄存器、块参数、边实参、栈槽、并行拷贝。

use sysyust_codegen::mir::{
    FrameLayout, MirAddr, MirBlock, MirFunction, MirInst, MirOperand, MirTerminator, MirType,
};
use sysyust_codegen::reg::A0;
use sysyust_codegen::reg::{RegClass, VReg};
use sysyust_codegen::{FloatBinOp, IntBinOp, Label, LoadOp, MemOperand, Symbol};

#[test]
fn mirror_loop_with_block_parameters_and_parallel_copy() {
    let mut function = MirFunction::new("sum");
    let n = function.new_vreg(RegClass::Gpr, Some(MirType::I32));
    let entry = function.new_vreg(RegClass::Gpr, Some(MirType::I32));
    let acc = function.new_vreg(RegClass::Gpr, Some(MirType::I32));
    function.params.push(n);

    // entry: 跳转到 loop(i, acc) 并传入 0, 0
    let mut entry_block = MirBlock {
        label: Label::new("sum.entry"),
        params: Vec::new(),
        insts: Vec::new(),
        terminator: MirTerminator::Jump {
            target: Label::new("sum.loop"),
            args: vec![MirOperand::Imm(0), MirOperand::Imm(0)],
        },
    };
    entry_block.insts.push(MirInst::Li { rd: entry, imm: 0 });
    entry_block.insts.push(MirInst::Li { rd: acc, imm: 0 });

    // loop(%i, %acc): %i = %acc + 1; 回边携带并行拷贝
    let mut loop_block = MirBlock {
        label: Label::new("sum.loop"),
        params: vec![entry, acc],
        insts: Vec::new(),
        terminator: MirTerminator::Jump {
            target: Label::new("sum.loop"),
            args: vec![MirOperand::Reg(entry), MirOperand::Reg(acc)],
        },
    };
    loop_block.insts.push(MirInst::IntBin {
        op: IntBinOp::AddW,
        rd: entry,
        lhs: entry,
        rhs: acc,
    });
    loop_block.insts.push(MirInst::ParallelCopy(vec![
        (entry, MirOperand::Reg(acc)),
        (acc, MirOperand::Reg(entry)),
    ]));

    function.blocks.extend([entry_block, loop_block]);
    assert_eq!(function.blocks[1].params.len(), 2);
    assert_eq!(function.blocks[1].insts.len(), 2);
    assert!(matches!(
        function.blocks[1].insts[1],
        MirInst::ParallelCopy(ref copies) if copies.len() == 2
    ));
}

#[test]
fn frame_layout_models_stack_slots_and_saved_registers() {
    let mut frame = FrameLayout::default();
    let array = frame.add_slot(48, 4);
    let scalar = frame.add_slot(4, 4);
    assert_eq!(array.raw(), 0);
    assert_eq!(scalar.raw(), 1);
    frame.saved_regs.push(sysyust_codegen::reg::RA);
    frame.ra_saved = true;
    frame.outgoing_arg_bytes = 16;
    assert_eq!(frame.slots.len(), 2);
    assert!(frame.saved_regs.contains(&sysyust_codegen::reg::RA));
}

#[test]
fn mir_memory_instructions_use_vreg_addresses_and_stack_slots() {
    let mut function = MirFunction::new("f");
    let ptr = function.new_vreg(RegClass::Gpr, Some(MirType::Ptr));
    let value = function.new_vreg(RegClass::Gpr, Some(MirType::I32));
    let slot = function.frame.add_slot(4, 4);

    let insts = [
        MirInst::StackAddr { dst: ptr, slot },
        MirInst::Load {
            op: LoadOp::Lw,
            rd: value,
            addr: MirAddr::zero_offset(ptr),
        },
        MirInst::FloatBin {
            op: FloatBinOp::AddS,
            rd: function.new_vreg(RegClass::Fpr, Some(MirType::F32)),
            lhs: function.new_vreg(RegClass::Fpr, Some(MirType::F32)),
            rhs: function.new_vreg(RegClass::Fpr, Some(MirType::F32)),
        },
        MirInst::Comment("comment".into()),
    ];
    assert_eq!(insts.len(), 4);
    assert!(matches!(insts[0], MirInst::StackAddr { .. }));

    // Asm 操作数与 MIR 操作数是不同的类型，不应混用。
    let _asm_operand = MemOperand::new(A0, 0);
    let _symbol = Symbol::new("g");
    let _vreg_operand = MirOperand::Reg(VReg::new(0));
}
