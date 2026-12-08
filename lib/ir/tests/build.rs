//! Builder + 数据模型的集成测试。
//!
//! 覆盖：模块级构造（全局/声明/定义）、函数体构造（alloca/load/store/GEP、
//! 循环块参数、call）、即时错误检查。

use sysyust_ir::{
    BlockId, Constant, DataLayout, DefaultModuleBuilder, FunctionBuilder, FunctionType, Global,
    GlobalInit, Instruction, IrVerifier, ModuleBuilder, Pred, Terminator, TypeId, ValueId,
};

/// 构造一个合法模块：
///
/// ```c
/// int g[3] = {1, 2, 3};
/// int getint();
/// int sum(int n) {
///   int acc = 0;
///   int i = 0;
///   while (i < n) { acc = acc + i; i = i + 1; }
///   return acc;
/// }
/// int main() {
///   int n = getint();
///   return sum(n);
/// }
/// ```
fn build_sample_module() -> sysyust_ir::Module {
    let mut builder = DefaultModuleBuilder::rv64().unwrap();
    let i32_ty = TypeId::I32;

    // 全局 int g[3] = {1, 2, 3};
    let g_ty = builder.array_type(i32_ty, 3).unwrap();
    let g = builder
        .add_global(Global {
            name: "g".to_string(),
            ty: g_ty,
            init: GlobalInit::Leaves(vec![Constant::Int(1), Constant::Int(2), Constant::Int(3)]),
            is_const: false,
        })
        .unwrap();
    assert_eq!(g.raw(), 0);

    // 声明 int getint();
    let getint_sig = FunctionType::new(vec![], i32_ty);
    builder
        .add_declaration("getint".to_string(), getint_sig)
        .unwrap();

    // 定义 int sum(int n) { ... }
    let sum_sig = FunctionType::new(vec![i32_ty], i32_ty);
    let sum = builder.add_function("sum".to_string(), sum_sig).unwrap();
    {
        let mut fb = builder.function_builder(sum).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let loop_bb = fb
            .new_block(Some("loop".to_string()), vec![i32_ty, i32_ty])
            .unwrap();
        let body = fb.new_block(Some("body".to_string()), vec![]).unwrap();
        let exit = fb.new_block(Some("exit".to_string()), vec![]).unwrap();

        let param_n = fb.value(ValueId::new(0)).unwrap();

        // entry: acc/i 都从 0 开始，跳 loop(i=0, acc=0)
        let zero = fb.constant(Constant::Int(0)).unwrap();
        let one = fb.constant(Constant::Int(1)).unwrap();
        fb.set_terminator(
            entry,
            Terminator::Jump {
                target: loop_bb,
                args: vec![zero, zero],
            },
        )
        .unwrap();

        // loop: %i、%acc 是块参数（ValueId 顺序由 new_block 决定）
        let loop_i = fb.value(ValueId::new(1)).unwrap();
        let loop_acc = fb.value(ValueId::new(2)).unwrap();
        let cond = fb
            .push_inst(
                loop_bb,
                Instruction::Compare {
                    pred: Pred::Lt,
                    lhs: loop_i,
                    rhs: param_n,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(
            loop_bb,
            Terminator::Branch {
                cond,
                then_bb: body,
                then_args: vec![],
                else_bb: exit,
                else_args: vec![],
            },
        )
        .unwrap();

        // body: acc' = acc + i; i' = i + 1; 回 loop
        let acc_next = fb
            .push_inst(
                body,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Add,
                    lhs: loop_acc,
                    rhs: loop_i,
                },
            )
            .unwrap()
            .unwrap();
        let i_next = fb
            .push_inst(
                body,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Add,
                    lhs: loop_i,
                    rhs: one,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(
            body,
            Terminator::Jump {
                target: loop_bb,
                args: vec![i_next, acc_next],
            },
        )
        .unwrap();

        // exit: return acc
        fb.set_terminator(exit, Terminator::Return(Some(loop_acc)))
            .unwrap();
    }

    // 定义 int main() { return sum(getint()); }
    let main_sig = FunctionType::new(vec![], i32_ty);
    let main = builder.add_function("main".to_string(), main_sig).unwrap();
    {
        let mut fb = builder.function_builder(main).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let getint = fb.function_value(sysyust_ir::FunctionId::new(0)).unwrap();
        let sum_value = fb.function_value(sum).unwrap();
        let n = fb
            .push_inst(
                entry,
                Instruction::Call {
                    callee: getint,
                    args: vec![],
                },
            )
            .unwrap()
            .unwrap();
        let result = fb
            .push_inst(
                entry,
                Instruction::Call {
                    callee: sum_value,
                    args: vec![n],
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(result)))
            .unwrap();
    }

    let _ = g;
    builder.into_module()
}

#[test]
fn builds_a_complete_valid_module() {
    let module = build_sample_module();
    assert_eq!(module.data_layout, DataLayout::rv64());
    assert_eq!(module.globals.len(), 1);
    assert_eq!(module.functions.len(), 3);

    let sum = module.function(sysyust_ir::FunctionId::new(1)).unwrap();
    assert!(!sum.is_declaration);
    assert_eq!(sum.blocks.len(), 4);
    assert!(sum.blocks.iter().all(|block| block.terminator.is_some()));
    assert_eq!(sum.blocks[1].params.len(), 2);

    let getint = module.function(sysyust_ir::FunctionId::new(0)).unwrap();
    assert!(getint.is_declaration);
    assert!(getint.blocks.is_empty());

    // 验证器当前是占位实现（总能通过）；全量实现后也必须通过这个模块。
    let verifier = sysyust_ir::DefaultVerifier::new();
    assert!(verifier.verify_module(&module).is_ok());
}

#[test]
fn data_layout_and_global_layout_are_queryable() {
    let module = build_sample_module();
    let g = &module.globals[0];
    assert_eq!(module.size_of(g.ty), Some(12));
    assert_eq!(module.align_of(g.ty), Some(4));
    assert_eq!(module.types.leaf_count(g.ty), 3);
    assert_eq!(module.types.llvm_type(g.ty), "[3 x i32]");
}

#[test]
fn alloca_must_be_in_entry_block() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let f = builders
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builders.function_builder(f).unwrap();
    fb.new_block(None, vec![]).unwrap();
    let second = fb.new_block(None, vec![]).unwrap();
    let error = fb
        .push_inst(second, Instruction::Alloca(TypeId::I32))
        .unwrap_err();
    assert!(matches!(
        error,
        sysyust_ir::IrError::AllocaNotInEntry { .. }
    ));
}

#[test]
fn branch_arguments_are_checked_against_block_params() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let f = builders
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builders.function_builder(f).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let target = fb.new_block(None, vec![TypeId::I32]).unwrap();
    let error = fb
        .set_terminator(
            entry,
            Terminator::Jump {
                target,
                args: vec![], // target 需要一个 i32 实参
            },
        )
        .unwrap_err();
    assert!(matches!(
        error,
        sysyust_ir::IrError::BlockArgCountMismatch { .. }
    ));
}

#[test]
fn duplicate_global_names_are_rejected() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    builders
        .add_global(Global {
            name: "x".to_string(),
            ty: TypeId::I32,
            init: GlobalInit::Zero,
            is_const: false,
        })
        .unwrap();
    let error = builders
        .add_global(Global {
            name: "x".to_string(),
            ty: TypeId::I32,
            init: GlobalInit::Zero,
            is_const: false,
        })
        .unwrap_err();
    assert!(matches!(error, sysyust_ir::IrError::DuplicateName { .. }));

    // 全局名和函数名共享命名空间。
    assert!(builders
        .add_function("x".to_string(), FunctionType::new(vec![], TypeId::I32))
        .is_err());
}

#[test]
fn local_array_gep_and_memory_ops_are_built() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let array_ty = builders.array_type(TypeId::I32, 3).unwrap();
    let f = builders
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    {
        let mut fb = builders.function_builder(f).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let array = fb
            .push_inst(entry, Instruction::Alloca(array_ty))
            .unwrap()
            .unwrap();
        assert!(fb
            .push_inst(entry, Instruction::Alloca(TypeId::I32))
            .is_ok());

        let value = fb.constant(Constant::Int(7)).unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
        let one = fb.constant(Constant::Int(1)).unwrap();
        let elem = fb
            .push_inst(
                entry,
                Instruction::GetElementPtr {
                    base: array,
                    indices: vec![zero, one],
                },
            )
            .unwrap()
            .unwrap();
        fb.push_inst(entry, Instruction::Store { value, ptr: elem })
            .unwrap();
        let loaded = fb
            .push_inst(entry, Instruction::Load { ptr: elem })
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(loaded)))
            .unwrap();
    }

    let module = builders.into_module();
    let verifier = sysyust_ir::DefaultVerifier::new();
    assert!(verifier.verify_module(&module).is_ok());
}

#[test]
fn zero_sized_globals_and_bad_types_are_rejected() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let zero_array = builders.array_type(TypeId::I32, 0).unwrap();
    let error = builders
        .add_global(Global {
            name: "z".to_string(),
            ty: zero_array,
            init: GlobalInit::Zero,
            is_const: false,
        })
        .unwrap_err();
    assert!(matches!(
        error,
        sysyust_ir::IrError::InvalidGlobalDef { .. }
    ));

    // 数组不能以指针为元素。
    let pointer = builders.pointer_type(TypeId::I32).unwrap();
    assert!(builders.array_type(pointer, 3).is_err());
}

#[test]
fn invalid_instructions_are_rejected_by_the_builder() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let f = builders
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builders.function_builder(f).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let scalar = fb.constant(Constant::Int(1)).unwrap();

    // load 的操作数必须是标量指针。
    assert!(fb
        .push_inst(entry, Instruction::Load { ptr: scalar })
        .is_err());
    // binary 的整数/浮点类型必须一致。
    let float = fb.constant(Constant::Float(1.0)).unwrap();
    assert!(fb
        .push_inst(
            entry,
            Instruction::Binary {
                op: sysyust_ir::BinaryOp::Add,
                lhs: scalar,
                rhs: float,
            },
        )
        .is_err());
    // GEP 索引必须是 i32。
    let pointer = fb
        .push_inst(entry, Instruction::Alloca(TypeId::I32))
        .unwrap()
        .unwrap();
    let index_float = fb.constant(Constant::Float(1.0)).unwrap();
    assert!(fb
        .push_inst(
            entry,
            Instruction::GetElementPtr {
                base: pointer,
                indices: vec![index_float],
            },
        )
        .is_err());
}

#[test]
fn blocks_must_be_terminated_before_new_instructions() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let f = builders
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builders.function_builder(f).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let zero = fb.constant(Constant::Int(0)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(zero)))
        .unwrap();
    assert!(fb
        .push_inst(entry, Instruction::Alloca(TypeId::I32))
        .is_err());
    // 一个块只能有一个 terminator。
    assert!(fb.set_terminator(entry, Terminator::Return(None)).is_err());
}

#[test]
fn block_ids_are_stable_indices() {
    let mut builders = DefaultModuleBuilder::rv64().unwrap();
    let f = builders
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builders.function_builder(f).unwrap();
    assert_eq!(fb.new_block(None, vec![]).unwrap(), BlockId::new(0));
    assert_eq!(fb.new_block(None, vec![]).unwrap(), BlockId::new(1));
}
