//! `sysyust_ir` verifier 的集成测试。
//!
//! 覆盖两类用例：
//!
//! 1. 用 [`DefaultModuleBuilder`] 构造的合法模块（含全局、声明、数组/指针、块参数、
//!    回边）必须通过验证；
//! 2. 手工篡改/手工构造的非法 IR 必须返回**对应变体**的 [`IrError`]，并且绝不能
//!    panic（坏 `TypeId`/`ValueId`/`BlockId`/`InstructionId`）。
//!
//! 这些测试只依赖 `sysyust_ir` 的公开 API（`Module` 字段本身是 `pub` 的，允许直接
//! 篡改以模拟反序列化/优化 pass 之后的坏 IR）。

// 测试里用 `drop(function_builder)` 显式结束对 `&mut Module` 的借用；builder 本身
// 没有 Drop 实现，这个 clippy 提示不适用于本文件。
#![allow(clippy::drop_non_drop)]

use sysyust_ir::{
    BasicBlock, BinaryOp, BlockId, Constant, DataLayout, DefaultModuleBuilder, DefaultVerifier,
    FunctionBuilder, FunctionId, FunctionType, Global, GlobalInit, Instruction, InstructionId,
    IrError, IrVerifier, Module, ModuleBuilder, Terminator, Type, TypeId, TypeTable, ValueData,
    ValueId, ValueKind,
};

fn verifier() -> DefaultVerifier {
    DefaultVerifier::new()
}

fn test_builder() -> DefaultModuleBuilder {
    DefaultModuleBuilder::rv64().expect("RV64 builder")
}

fn assert_valid(module: &Module) {
    if let Err(errors) = verifier().verify_module(module) {
        panic!(
            "expected a valid module, got {} errors: {errors:#?}",
            errors.len()
        );
    }
}

/// 断言 `verify_module` 失败且错误集合中至少有一个匹配 `predicate` 的错误；返回全部错误。
fn assert_verify_error(module: &Module, predicate: impl Fn(&IrError) -> bool) -> Vec<IrError> {
    match verifier().verify_module(module) {
        Ok(()) => panic!("expected the module to be rejected, but it verified successfully"),
        Err(errors) => {
            assert!(
                errors.iter().any(predicate),
                "no error matched the expected variant; got {errors:#?}"
            );
            errors
        }
    }
}

// -- 合法模块 -----------------------------------------------------------------

/// `define i32 @main() { entry: ret i32 1 }`
fn simple_module() -> Module {
    let mut builder = test_builder();
    let function = builder
        .add_function("main".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut function_builder = builder.function_builder(function).unwrap();
    let entry = function_builder.new_block(None, vec![]).unwrap();
    let one = function_builder.constant(Constant::Int(1)).unwrap();
    function_builder
        .set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(function_builder);
    builder.into_module()
}

/// 合法的、带块参数的函数：
/// `define i32 @f() { entry: br ^next(1); next(%x: i32): ret i32 %x }`
fn module_with_block_param() -> Module {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut function_builder = builder.function_builder(function).unwrap();
    let entry = function_builder.new_block(None, vec![]).unwrap();
    let next = function_builder.new_block(None, vec![TypeId::I32]).unwrap();
    let one = function_builder.constant(Constant::Int(1)).unwrap();
    function_builder
        .set_terminator(
            entry,
            Terminator::Jump {
                target: next,
                args: vec![one],
            },
        )
        .unwrap();
    drop(function_builder);

    // 块参数值要在 `Function::blocks` 里读出来，需要重新借用模块。
    let parameter = builder.module().function(function).unwrap().blocks[next.index()].params[0];
    let mut function_builder = builder.function_builder(function).unwrap();
    function_builder
        .set_terminator(next, Terminator::Return(Some(parameter)))
        .unwrap();
    drop(function_builder);
    builder.into_module()
}

/// 合法的、带一个 i32 形参的函数：`define i32 @f(i32 %x) { entry: ret i32 %x }`
fn module_with_function_param() -> Module {
    let mut builder = test_builder();
    let function = builder
        .add_function(
            "f".to_string(),
            FunctionType::new(vec![TypeId::I32], TypeId::I32),
        )
        .unwrap();
    let parameter = builder.module().function(function).unwrap().params[0];
    let mut function_builder = builder.function_builder(function).unwrap();
    let entry = function_builder.new_block(None, vec![]).unwrap();
    function_builder
        .set_terminator(entry, Terminator::Return(Some(parameter)))
        .unwrap();
    drop(function_builder);
    builder.into_module()
}

#[test]
fn builder_constructed_module_verifies() {
    let mut builder = test_builder();
    let i32_ty = builder.intern_type(Type::I32).unwrap();
    let array_ty = builder.array_type(i32_ty, 3).unwrap();
    let pointer_ty = builder.pointer_type(array_ty).unwrap();

    let global = builder
        .add_global(Global {
            name: "g".to_string(),
            ty: array_ty,
            init: GlobalInit::Leaves(vec![Constant::Int(1), Constant::Int(2), Constant::Int(3)]),
            is_const: false,
        })
        .unwrap();
    let getint = builder
        .add_declaration("getint".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();

    // i32 @f(ptr %a)：读全局 + alloca/store/load + 调用 + 分支 + 块参数 + 自递归调用。
    let f = builder
        .add_function(
            "f".to_string(),
            FunctionType::new(vec![pointer_ty], TypeId::I32),
        )
        .unwrap();
    let param = builder.module().function(f).unwrap().params[0];

    let mut function_builder = builder.function_builder(f).unwrap();
    let entry = function_builder.new_block(None, vec![]).unwrap();
    let loop_block = function_builder.new_block(None, vec![TypeId::I32]).unwrap();
    let exit = function_builder.new_block(None, vec![]).unwrap();

    let global_value = function_builder.global_value(global).unwrap();
    let zero = function_builder.constant(Constant::Int(0)).unwrap();
    let two = function_builder.constant(Constant::Int(2)).unwrap();
    let element_ptr = function_builder
        .push_inst(
            entry,
            Instruction::GetElementPtr {
                base: global_value,
                indices: vec![zero, two],
            },
        )
        .unwrap()
        .unwrap();
    let loaded = function_builder
        .push_inst(entry, Instruction::Load { ptr: element_ptr })
        .unwrap()
        .unwrap();
    let slot = function_builder
        .push_inst(entry, Instruction::Alloca(TypeId::I32))
        .unwrap()
        .unwrap();
    function_builder
        .push_inst(
            entry,
            Instruction::Store {
                value: loaded,
                ptr: slot,
            },
        )
        .unwrap();
    let reloaded = function_builder
        .push_inst(entry, Instruction::Load { ptr: slot })
        .unwrap()
        .unwrap();
    let callee = function_builder.function_value(getint).unwrap();
    let called = function_builder
        .push_inst(
            entry,
            Instruction::Call {
                callee,
                args: vec![],
            },
        )
        .unwrap()
        .unwrap();
    let sum = function_builder
        .push_inst(
            entry,
            Instruction::Binary {
                op: BinaryOp::Add,
                lhs: reloaded,
                rhs: called,
            },
        )
        .unwrap()
        .unwrap();
    function_builder
        .set_terminator(
            entry,
            Terminator::Branch {
                cond: sum,
                then_bb: loop_block,
                then_args: vec![sum],
                else_bb: exit,
                else_args: vec![],
            },
        )
        .unwrap();

    let self_value = function_builder.function_value(f).unwrap();
    let recursive = function_builder
        .push_inst(
            loop_block,
            Instruction::Call {
                callee: self_value,
                args: vec![param],
            },
        )
        .unwrap()
        .unwrap();
    function_builder
        .set_terminator(loop_block, Terminator::Return(Some(recursive)))
        .unwrap();
    function_builder
        .set_terminator(
            exit,
            Terminator::Jump {
                target: loop_block,
                args: vec![two],
            },
        )
        .unwrap();
    drop(function_builder);

    let module = builder.into_module();
    assert_valid(&module);

    assert!(
        verifier().verify_function(&module, f).is_ok(),
        "valid function must pass verify_function"
    );
    assert!(
        verifier().verify_function(&module, getint).is_ok(),
        "a declaration must pass verify_function"
    );
}

#[test]
fn block_params_and_back_edges_verify() {
    // 合法的循环：body 的 terminator 使用 body 内定义的指令结果（回边实参在源块使用）。
    let mut builder = test_builder();
    let f = builder
        .add_function(
            "loop".to_string(),
            FunctionType::new(vec![TypeId::I32], TypeId::I32),
        )
        .unwrap();
    let param = builder.module().function(f).unwrap().params[0];
    let mut fb = builder.function_builder(f).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let header = fb.new_block(None, vec![TypeId::I32]).unwrap();
    let body = fb.new_block(None, vec![TypeId::I32]).unwrap();
    let zero = fb.constant(Constant::Int(0)).unwrap();
    fb.set_terminator(
        entry,
        Terminator::Jump {
            target: header,
            args: vec![param],
        },
    )
    .unwrap();
    drop(fb);

    let header_param = builder.module().function(f).unwrap().blocks[header.index()].params[0];
    let body_param = builder.module().function(f).unwrap().blocks[body.index()].params[0];
    let mut fb = builder.function_builder(f).unwrap();
    // header: cond = 0 < 1（常量），branch body(%header_param) / exit
    let zero2 = fb.constant(Constant::Int(0)).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    let cond = fb
        .push_inst(
            header,
            Instruction::Compare {
                pred: sysyust_ir::Pred::Lt,
                lhs: zero2,
                rhs: one,
            },
        )
        .unwrap()
        .unwrap();
    let exit = fb.new_block(None, vec![]).unwrap();
    let nine = fb.constant(Constant::Int(9)).unwrap();
    fb.set_terminator(
        header,
        Terminator::Branch {
            cond,
            then_bb: body,
            then_args: vec![header_param],
            else_bb: exit,
            else_args: vec![],
        },
    )
    .unwrap();
    // body：使用 body_param（块参数）与常量做加法，回边把结果送回 header。
    let sum = fb
        .push_inst(
            body,
            Instruction::Binary {
                op: BinaryOp::Add,
                lhs: body_param,
                rhs: zero,
            },
        )
        .unwrap()
        .unwrap();
    fb.set_terminator(
        body,
        Terminator::Jump {
            target: header,
            args: vec![sum],
        },
    )
    .unwrap();
    fb.set_terminator(exit, Terminator::Return(Some(nine)))
        .unwrap();
    drop(fb);

    let module = builder.into_module();
    assert_valid(&module);
}

#[test]
fn incoming_edge_self_reference_is_not_a_dominance_use() {
    // body 的回边实参是 header 自己的块参数：不计为使用，因此模块合法。
    let mut builder = test_builder();
    let f = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(f).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let header = fb.new_block(None, vec![TypeId::I32]).unwrap();
    let body = fb.new_block(None, vec![]).unwrap();
    let cond = fb.constant(Constant::Int(1)).unwrap();
    let zero = fb.constant(Constant::Int(0)).unwrap();
    fb.set_terminator(
        entry,
        Terminator::Branch {
            cond,
            then_bb: header,
            then_args: vec![zero],
            else_bb: body,
            else_args: vec![],
        },
    )
    .unwrap();
    drop(fb);

    let parameter = builder.module().function(f).unwrap().blocks[header.index()].params[0];
    let mut fb = builder.function_builder(f).unwrap();
    fb.set_terminator(header, Terminator::Return(Some(parameter)))
        .unwrap();
    // 回边实参引用 header 自身的块参数。
    fb.set_terminator(
        body,
        Terminator::Jump {
            target: header,
            args: vec![parameter],
        },
    )
    .unwrap();
    drop(fb);

    let module = builder.into_module();
    assert_valid(&module);
}

// -- 模块级检查 ---------------------------------------------------------------

#[test]
fn invalid_data_layout_is_rejected() {
    // 指针宽度 3 不是 2 的幂。
    let module = Module::new(DataLayout::new(3, 16, true));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidDataLayout { .. })
    });
    // V1 只支持小端。
    let module = Module::new(DataLayout::new(8, 16, false));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidDataLayout { .. })
    });
    // 合法布局（RV64）的空模块通过。
    assert_valid(&Module::new(DataLayout::rv64()));
}

#[test]
fn unknown_type_ids_are_reported_without_panicking() {
    // 值 arena 里的未知类型。
    let mut module = simple_module();
    module.functions[0].values[0].ty = TypeId::new(999);
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnknownType { type_id } if *type_id == TypeId::new(999)),
    );

    // 签名里的未知返回类型。
    let mut module = simple_module();
    module.functions[0].signature.ret = TypeId::new(999);
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnknownType { type_id } if *type_id == TypeId::new(999)),
    );

    // 全局对象的未知类型。
    let mut module = simple_module();
    module.globals.push(Global {
        name: "bad".to_string(),
        ty: TypeId::new(1234),
        init: GlobalInit::Zero,
        is_const: false,
    });
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnknownType { type_id } if *type_id == TypeId::new(1234)),
    );
}

#[test]
fn malformed_type_table_entries_are_rejected() {
    // `*void`
    let mut module = Module::rv64();
    module.types.intern(Type::Pointer(TypeId::VOID));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidType { .. })
    });

    // `**i32`（V1 禁止指针的指针）
    let mut module = Module::rv64();
    let inner = module.types.pointer_type(TypeId::I32);
    module.types.intern(Type::Pointer(inner));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidType { .. })
    });

    // 指针数组（元素不是 sized object type）
    let mut module = Module::rv64();
    let pointer = module.types.pointer_type(TypeId::I32);
    module.types.intern(Type::Array(pointer, 4));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidType { .. })
    });

    // 函数参数不能是 void
    let mut module = Module::rv64();
    module
        .types
        .intern(Type::Function(vec![TypeId::VOID], TypeId::I32));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidType { .. })
    });

    // 函数返回不能是指针
    let mut module = Module::rv64();
    let pointer = module.types.pointer_type(TypeId::I32);
    module
        .types
        .intern(Type::Function(vec![TypeId::I32], pointer));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidType { .. })
    });

    // 指针的 pointee 无法解析
    let mut module = Module::rv64();
    module.types.intern(Type::Pointer(TypeId::new(555)));
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnknownType { type_id } if *type_id == TypeId::new(555)),
    );
}

#[test]
fn empty_type_table_is_rejected() {
    let mut module = Module::rv64();
    // `TypeTable::default()` 不包含预驻留的 void/i32/f32，是非法模块。
    module.types = TypeTable::default();
    let errors = assert_verify_error(&module, |error| {
        matches!(error, IrError::UnknownType { .. })
    });
    assert!(
        errors.len() >= 3,
        "expected all three built-in types to be reported, got {errors:#?}"
    );
}

#[test]
fn global_namespace_must_be_unique() {
    // 重复的全局对象名。
    let mut module = Module::rv64();
    for _ in 0..2 {
        module.globals.push(Global {
            name: "x".to_string(),
            ty: TypeId::I32,
            init: GlobalInit::Zero,
            is_const: false,
        });
    }
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::DuplicateName { name } if name == "x"),
    );

    // 全局对象与函数共用命名空间。
    let mut builder = test_builder();
    builder
        .add_function("y".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    builder.module_mut().globals.push(Global {
        name: "y".to_string(),
        ty: TypeId::I32,
        init: GlobalInit::Zero,
        is_const: false,
    });
    let module = builder.into_module();
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::DuplicateName { name } if name == "y"),
    );
}

#[test]
fn global_types_must_be_sized_objects() {
    let mut builder = test_builder();
    let pointer = builder.pointer_type(TypeId::I32).unwrap();
    builder.module_mut().globals.push(Global {
        name: "p".to_string(),
        ty: pointer,
        init: GlobalInit::Zero,
        is_const: false,
    });
    let module = builder.into_module();
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::TypeNotSized { type_id } if *type_id == pointer),
    );
}

#[test]
fn global_initializer_length_must_match() {
    let mut builder = test_builder();
    let array = builder.array_type(TypeId::I32, 3).unwrap();
    builder.module_mut().globals.push(Global {
        name: "g".to_string(),
        ty: array,
        init: GlobalInit::Leaves(vec![Constant::Int(1)]),
        is_const: false,
    });
    let module = builder.into_module();
    assert_verify_error(&module, |error| {
        matches!(
            error,
            IrError::GlobalInitLength {
                expected: 3,
                found: 1,
                ..
            }
        )
    });
}

#[test]
fn global_initializer_leaf_types_must_match() {
    let mut builder = test_builder();
    let array = builder.array_type(TypeId::F32, 2).unwrap();
    builder.module_mut().globals.push(Global {
        name: "g".to_string(),
        ty: array,
        init: GlobalInit::Leaves(vec![Constant::Int(1), Constant::Int(2)]),
        is_const: false,
    });
    let module = builder.into_module();
    assert_verify_error(&module, |error| {
        matches!(error, IrError::GlobalInitType { index: 0, .. })
    });
}

#[test]
fn zero_sized_globals_are_rejected() {
    let mut builder = test_builder();
    // builder 允许驻留零长数组类型，但 V1 拒绝零尺寸对象。
    let empty_array = builder.array_type(TypeId::I32, 0).unwrap();
    builder.module_mut().globals.push(Global {
        name: "z".to_string(),
        ty: empty_array,
        init: GlobalInit::Zero,
        is_const: false,
    });
    let module = builder.into_module();
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::ZeroSizedObject { type_id } if *type_id == empty_array),
    );
}

// -- 函数形态检查 -------------------------------------------------------------

#[test]
fn declarations_must_not_have_blocks() {
    let mut builder = test_builder();
    let declaration = builder
        .add_declaration("d".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    builder
        .function_mut(declaration)
        .unwrap()
        .blocks
        .push(BasicBlock {
            name: "entry".to_string(),
            params: vec![],
            instructions: vec![],
            terminator: None,
        });
    let module = builder.into_module();
    assert_verify_error(&module, |error| {
        matches!(error, IrError::DeclarationHasBlocks { .. })
    });
}

#[test]
fn definitions_must_have_blocks() {
    let mut builder = test_builder();
    builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let module = builder.into_module();
    assert_verify_error(&module, |error| {
        matches!(error, IrError::DefinitionHasNoBlocks { .. })
    });
}

#[test]
fn invalid_function_signatures_are_rejected() {
    let mut builder = test_builder();
    let pointer = builder.pointer_type(TypeId::I32).unwrap();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);
    let mut module = builder.into_module();
    assert_valid(&module);

    // 返回类型非法（V1 不允许返回指针）。
    module.functions[0].signature.ret = pointer;
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidFunction { .. })
    });
}

#[test]
fn function_param_types_must_match_signature() {
    let mut builder = test_builder();
    let function = builder
        .add_function(
            "f".to_string(),
            FunctionType::new(vec![TypeId::I32], TypeId::I32),
        )
        .unwrap();
    let parameter = builder.module().function(function).unwrap().params[0];
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(parameter)))
        .unwrap();
    drop(fb);
    let mut module = builder.into_module();
    assert_valid(&module);

    // 签名说参数是 f32，但形参 SSA 值是 i32。
    module.functions[0].signature.params[0] = TypeId::F32;
    assert_verify_error(&module, |error| {
        matches!(
            error,
            IrError::TypeMismatch {
                expected,
                found,
                ..
            } if *expected == TypeId::F32 && *found == TypeId::I32
        )
    });
}

#[test]
fn function_params_must_reference_function_param_values() {
    // 形参列表指向一个常量值：不是 FunctionParam(i)。
    let mut module = module_with_function_param();
    assert_valid(&module);
    module.functions[0].values.push(ValueData {
        ty: TypeId::I32,
        kind: ValueKind::Constant(Constant::Int(0)),
    });
    let constant = ValueId::new(1);
    module.functions[0].params[0] = constant;
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidFunction { .. })
    });

    // 形参列表指向越界的 ValueId。
    let mut module = module_with_function_param();
    module.functions[0].params[0] = ValueId::new(99);
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::InvalidValue { value, .. } if *value == ValueId::new(99)),
    );
}

#[test]
fn entry_block_must_not_have_params() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![TypeId::I32]).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);
    let module = builder.into_module();
    assert_verify_error(&module, |error| {
        matches!(error, IrError::EntryBlockHasParams { .. })
    });
}

#[test]
fn block_param_types_must_be_scalar() {
    let mut module = module_with_block_param();
    assert_valid(&module);
    let body = BlockId::new(1);
    let parameter = module.functions[0].blocks[body.index()].params[0];
    // 把块参数类型改成指针（V1 块参数只允许 i32/f32）。
    let pointer = module.types.pointer_type(TypeId::I32);
    module.functions[0].values[parameter.index()].ty = pointer;
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidBlockParam { .. })
    });
}

#[test]
fn alloca_is_only_allowed_in_entry_block() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let then_block = fb.new_block(None, vec![]).unwrap();
    let else_block = fb.new_block(None, vec![]).unwrap();
    let cond = fb.constant(Constant::Int(1)).unwrap();
    let result = fb.constant(Constant::Int(0)).unwrap();
    fb.set_terminator(
        entry,
        Terminator::Branch {
            cond,
            then_bb: then_block,
            then_args: vec![],
            else_bb: else_block,
            else_args: vec![],
        },
    )
    .unwrap();
    fb.set_terminator(
        then_block,
        Terminator::Jump {
            target: else_block,
            args: vec![],
        },
    )
    .unwrap();
    fb.set_terminator(else_block, Terminator::Return(Some(result)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    module.functions[function.index()].blocks[then_block.index()]
        .instructions
        .push(Instruction::Alloca(TypeId::I32));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::AllocaNotInEntry { .. })
    });
}

#[test]
fn zero_sized_alloca_is_rejected() {
    let mut builder = test_builder();
    let empty_array = builder.array_type(TypeId::I32, 0).unwrap();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    fb.push_inst(entry, Instruction::Alloca(TypeId::I32))
        .unwrap()
        .unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    module.functions[function.index()].blocks[0].instructions[0] = Instruction::Alloca(empty_array);
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::ZeroSizedObject { type_id } if *type_id == empty_array),
    );
}

#[test]
fn branch_condition_must_be_i32() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    let float = fb.constant(Constant::Float(1.0)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    module.functions[function.index()].blocks[0].terminator = Some(Terminator::Branch {
        cond: float,
        then_bb: BlockId::new(0),
        then_args: vec![],
        else_bb: BlockId::new(0),
        else_args: vec![],
    });
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidBranchCondition { .. })
    });
}

#[test]
fn return_values_must_match_function_type() {
    // 非 void 函数没有返回值。
    let mut module = simple_module();
    module.functions[0].blocks[0].terminator = Some(Terminator::Return(None));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidReturn { .. })
    });

    // void 函数返回了一个值。
    let mut builder = test_builder();
    let function = builder
        .add_function("v".to_string(), FunctionType::new(vec![], TypeId::VOID))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(None)).unwrap();
    drop(fb);
    let mut module = builder.into_module();
    assert_valid(&module);
    module.functions[0].blocks[0].terminator = Some(Terminator::Return(Some(one)));
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidReturn { .. })
    });
}

#[test]
fn missing_terminator_is_reported() {
    let mut module = simple_module();
    module.functions[0].blocks[0].terminator = None;
    assert_verify_error(&module, |error| {
        matches!(error, IrError::BlockMissingTerminator { .. })
    });
}

#[test]
fn unreachable_blocks_are_reported() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let orphan = fb.new_block(None, vec![]).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    fb.set_terminator(orphan, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);
    let module = builder.into_module();
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnreachableBlock { block, .. } if *block == orphan),
    );
}

#[test]
fn block_arguments_must_match_target_params() {
    // 实参数量不匹配。
    let mut module = module_with_block_param();
    if let Some(Terminator::Jump { args, .. }) = &mut module.functions[0].blocks[0].terminator {
        args.clear();
    }
    assert_verify_error(&module, |error| {
        matches!(error, IrError::BlockArgCountMismatch { .. })
    });

    // 实参类型不匹配（把常量的声明类型改成 f32）。
    let mut module = module_with_block_param();
    let constant = module.functions[0]
        .values
        .iter()
        .position(|data| matches!(data.kind, ValueKind::Constant(_)))
        .unwrap();
    module.functions[0].values[constant].ty = TypeId::F32;
    assert_verify_error(&module, |error| {
        matches!(error, IrError::MismatchedBlockArgs { .. })
    });
}

#[test]
fn duplicate_block_names_are_rejected() {
    let mut module = module_with_block_param();
    module.functions[0].blocks[1].name = "entry".to_string();
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidBlock { .. })
    });
}

// -- SSA / 指令结果检查 -------------------------------------------------------

#[test]
fn dominance_violations_are_reported() {
    // `left` 中定义的 f32 值被 `right` 使用，但 `left` 不支配 `right`（entry 可直接到 right）。
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::F32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let left = fb.new_block(None, vec![]).unwrap();
    let right = fb.new_block(None, vec![]).unwrap();
    let zero = fb.constant(Constant::Int(0)).unwrap();
    let cond = fb.constant(Constant::Int(1)).unwrap();
    let converted = fb
        .push_inst(left, Instruction::IntToFloat(zero))
        .unwrap()
        .unwrap();
    fb.set_terminator(
        entry,
        Terminator::Branch {
            cond,
            then_bb: left,
            then_args: vec![],
            else_bb: right,
            else_args: vec![],
        },
    )
    .unwrap();
    fb.set_terminator(
        left,
        Terminator::Jump {
            target: right,
            args: vec![],
        },
    )
    .unwrap();
    fb.set_terminator(right, Terminator::Return(Some(converted)))
        .unwrap();
    drop(fb);

    let module = builder.into_module();
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::DominanceViolation { value, .. } if *value == converted),
    );
}

#[test]
fn use_before_definition_in_the_same_block_is_reported() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let zero = fb.constant(Constant::Int(0)).unwrap();
    let float_value = fb
        .push_inst(entry, Instruction::IntToFloat(zero))
        .unwrap()
        .unwrap();
    let int_value = fb
        .push_inst(entry, Instruction::FloatToInt(float_value))
        .unwrap()
        .unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(int_value)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    // 交换两条指令：FloatToInt 现在排在被它使用的 IntToFloat 之前。
    module.functions[function.index()].blocks[0]
        .instructions
        .swap(0, 1);
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::DominanceViolation { value, .. } if *value == float_value),
    );
}

#[test]
fn every_instruction_with_a_result_must_have_a_value() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let slot = fb
        .push_inst(entry, Instruction::Alloca(TypeId::I32))
        .unwrap()
        .unwrap();
    let loaded = fb
        .push_inst(entry, Instruction::Load { ptr: slot })
        .unwrap()
        .unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(loaded)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    assert_valid(&module);
    // 删除 Load 的结果值：指令仍在，但没有任何 ValueKind::Instruction 指向它。
    module.functions[0].values.pop();
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidInstruction { .. })
    });
}

#[test]
fn instruction_result_types_must_match_declared_value_types() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let slot = fb
        .push_inst(entry, Instruction::Alloca(TypeId::I32))
        .unwrap()
        .unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    assert_valid(&module);
    // alloca 的结果类型应为 *i32，这里篡改成 f32。
    module.functions[0].values[slot.index()].ty = TypeId::F32;
    assert_verify_error(&module, |error| {
        matches!(error, IrError::TypeMismatch { .. })
    });
}

#[test]
fn instructions_without_results_must_not_have_values() {
    let mut builder = test_builder();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let slot = fb
        .push_inst(entry, Instruction::Alloca(TypeId::I32))
        .unwrap()
        .unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.push_inst(
        entry,
        Instruction::Store {
            value: one,
            ptr: slot,
        },
    )
    .unwrap();
    let two = fb.constant(Constant::Int(2)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(two)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    assert_valid(&module);
    // store（index 1）没有结果；伪造一个 Instruction(store) 的值。
    let store_id = InstructionId::new(BlockId::new(0), 1);
    module.functions[0].values.push(ValueData {
        ty: TypeId::I32,
        kind: ValueKind::Instruction(store_id),
    });
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidInstruction { .. })
    });
}

#[test]
fn call_callee_must_be_a_function_value() {
    let mut builder = test_builder();
    let getint = builder
        .add_declaration("getint".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(function).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let callee = fb.function_value(getint).unwrap();
    let called = fb
        .push_inst(
            entry,
            Instruction::Call {
                callee,
                args: vec![],
            },
        )
        .unwrap()
        .unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(called)))
        .unwrap();
    drop(fb);

    let mut module = builder.into_module();
    assert_valid(&module);
    // 伪装成函数类型的常量值：类型检查能过，但 value kind 不是 Function。
    let function_ty = module.functions[function.index()].values[callee.index()].ty;
    assert!(matches!(
        module.types.try_get(function_ty),
        Some(Type::Function(..))
    ));
    module.functions[function.index()].values[callee.index()] = ValueData {
        ty: function_ty,
        kind: ValueKind::Constant(Constant::Int(0)),
    };
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidCall { .. })
    });
}

// -- 坏 ID 绝不 panic ---------------------------------------------------------

#[test]
fn invalid_ids_are_reported_without_panicking() {
    // 坏 ValueId 作为指令操作数。
    let mut module = simple_module();
    module.functions[0].blocks[0].instructions.clear();
    module.functions[0].blocks[0]
        .instructions
        .push(Instruction::Load {
            ptr: ValueId::new(999),
        });
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::InvalidValue { value, .. } if *value == ValueId::new(999)),
    );

    // 坏 BlockId 作为跳转目标。
    let mut module = module_with_block_param();
    if let Some(Terminator::Jump { target, .. }) = &mut module.functions[0].blocks[0].terminator {
        *target = BlockId::new(99);
    }
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnknownBlock { block, .. } if block.index() == 99),
    );

    // 坏 InstructionId 作为指令结果值的定义。
    let mut module = simple_module();
    module.functions[0].values.push(ValueData {
        ty: TypeId::I32,
        kind: ValueKind::Instruction(InstructionId::new(BlockId::new(0), 99)),
    });
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidInstructionId { .. })
    });

    // 坏 TypeId（类型表索引）在类型表内部的引用。
    let mut module = Module::rv64();
    module.types.intern(Type::Array(TypeId::new(777), 2));
    assert_verify_error(
        &module,
        |error| matches!(error, IrError::UnknownType { type_id } if *type_id == TypeId::new(777)),
    );
}

#[test]
fn invalid_global_references_are_reported() {
    let mut module = simple_module();
    module.functions[0].values.push(ValueData {
        ty: TypeId::I32,
        kind: ValueKind::Global(sysyust_ir::GlobalId::new(42)),
    });
    assert_verify_error(&module, |error| {
        matches!(error, IrError::InvalidValue { .. })
    });
}

// -- 作用域与错误收集 ---------------------------------------------------------

#[test]
fn verify_function_only_checks_that_function() {
    let mut builder = test_builder();
    // 非法全局对象：初始化器长度错误。
    builder.module_mut().globals.push(Global {
        name: "g".to_string(),
        ty: TypeId::I32,
        init: GlobalInit::Leaves(vec![]),
        is_const: false,
    });

    let good = builder
        .add_function("good".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(good).unwrap();
    let entry = fb.new_block(None, vec![]).unwrap();
    let one = fb.constant(Constant::Int(1)).unwrap();
    fb.set_terminator(entry, Terminator::Return(Some(one)))
        .unwrap();
    drop(fb);

    let bad = builder
        .add_function("bad".to_string(), FunctionType::new(vec![], TypeId::I32))
        .unwrap();
    let mut fb = builder.function_builder(bad).unwrap();
    fb.new_block(None, vec![]).unwrap();
    drop(fb);

    let module = builder.into_module();

    // 模块级检查失败（全局初始化器长度）。
    assert_verify_error(&module, |error| {
        matches!(error, IrError::GlobalInitLength { .. })
    });
    // 单个函数验证不看全局对象。
    assert!(
        verifier().verify_function(&module, good).is_ok(),
        "verify_function must not repeat module-level global checks"
    );
    match verifier().verify_function(&module, bad) {
        Ok(()) => panic!("expected the function with a missing terminator to be rejected"),
        Err(errors) => assert!(
            errors
                .iter()
                .all(|error| matches!(error, IrError::BlockMissingTerminator { function, .. } if *function == bad)),
            "verify_function must only report that function's errors, got {errors:#?}"
        ),
    }
    // 未知函数 id。
    assert!(verifier()
        .verify_function(&module, FunctionId::new(99))
        .is_err());
}

#[test]
fn all_errors_are_collected() {
    let mut builder = test_builder();
    for name in ["a", "b"] {
        let function = builder
            .add_function(name.to_string(), FunctionType::new(vec![], TypeId::I32))
            .unwrap();
        let mut fb = builder.function_builder(function).unwrap();
        // 有意不设置 terminator。
        fb.new_block(None, vec![]).unwrap();
    }
    // 重复的全局名。
    for _ in 0..2 {
        builder.module_mut().globals.push(Global {
            name: "dup".to_string(),
            ty: TypeId::I32,
            init: GlobalInit::Zero,
            is_const: false,
        });
    }
    // 非法类型。
    builder
        .module_mut()
        .types
        .intern(Type::Pointer(TypeId::VOID));
    let module = builder.into_module();

    let errors = assert_verify_error(&module, |error| {
        matches!(error, IrError::BlockMissingTerminator { .. })
    });
    let missing_terminators = errors
        .iter()
        .filter(|error| matches!(error, IrError::BlockMissingTerminator { .. }))
        .count();
    assert_eq!(
        missing_terminators, 2,
        "verify_module must collect every function's errors, got {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| matches!(error, IrError::DuplicateName { .. })),
        "duplicate name error missing: {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| matches!(error, IrError::InvalidType { .. })),
        "invalid type error missing: {errors:#?}"
    );
}
