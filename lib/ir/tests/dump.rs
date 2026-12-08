//! `sysyust_ir::dump_module`（LLVM 语法）的集成测试。
//!
//! 覆盖：全局对象（标量/多维数组/const/zeroinitializer/float 特殊值）、
//! `declare`/`define`、alloca/load/store、GEP（局部数组与数组形参）、
//! 块参数降 phi（循环回边/多前驱）、Compare 的三种降级场景、
//! Branch 两目标同块的合成中转块、float 指令与打印规则。
//!
//! 每个用例都把 dump 文本交给本机 `llvm-as` 校验；找不到 `llvm-as` 时跳过
//! （不失败），临时文件名带进程 id + 用例名以避免并发冲突。

use std::process::Command;
use std::sync::OnceLock;

use sysyust_ir::{
    dump_module, Constant, DefaultModuleBuilder, FunctionBuilder, FunctionType, Global, GlobalInit,
    Instruction, ModuleBuilder, Pred, Terminator, TypeId,
};

// -- 通用工具 -------------------------------------------------------------

fn rv64() -> DefaultModuleBuilder {
    DefaultModuleBuilder::rv64().unwrap()
}

fn array_of_i32(builder: &mut DefaultModuleBuilder, len: usize) -> TypeId {
    builder.array_type(TypeId::I32, len).unwrap()
}

fn pointer_to(builder: &mut DefaultModuleBuilder, pointee: TypeId) -> TypeId {
    builder.pointer_type(pointee).unwrap()
}

fn add_global(
    builder: &mut DefaultModuleBuilder,
    name: &str,
    ty: TypeId,
    init: GlobalInit,
    is_const: bool,
) {
    builder
        .add_global(Global {
            name: name.to_string(),
            ty,
            init,
            is_const,
        })
        .unwrap();
}

/// 本机是否可用 `llvm-as`（结果缓存，避免每个用例都 fork）。
fn llvm_as_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        Command::new("llvm-as")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

/// 把 `dump` 写成临时 `.ll` 交给 `llvm-as` 校验；找不到 `llvm-as` 时跳过。
fn assert_llvm_as_accepts(case: &str, dump: &str) {
    if !llvm_as_available() {
        eprintln!("llvm-as not found; skipping textual IR validation for `{case}`");
        return;
    }
    let file =
        std::env::temp_dir().join(format!("sysyust_ir_dump_{}_{case}.ll", std::process::id()));
    std::fs::write(&file, dump).expect("write temporary .ll file");
    let output = Command::new("llvm-as")
        .arg(&file)
        .arg("-o")
        .arg("/dev/null")
        .output();
    let _ = std::fs::remove_file(&file);
    let output = output.expect("run llvm-as");
    assert!(
        output.status.success(),
        "llvm-as rejected the dump for `{case}`:\n--- stderr ---\n{}\n--- dump ---\n{dump}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// -- 模块构造 -------------------------------------------------------------

/// 全局对象 + 函数声明：覆盖标量/数组/多维数组/const/zeroinitializer/
/// float 特殊值与 `declare` 的打印。
fn module_globals_and_declarations() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let f32_ty = TypeId::F32;

    add_global(
        &mut builder,
        "gi",
        i32_ty,
        GlobalInit::Leaves(vec![Constant::Int(-42)]),
        false,
    );
    add_global(&mut builder, "gz", i32_ty, GlobalInit::Zero, false);
    add_global(
        &mut builder,
        "gf",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(1.5)]),
        false,
    );
    add_global(
        &mut builder,
        "ginf",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(f32::INFINITY)]),
        false,
    );
    add_global(
        &mut builder,
        "gninf",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(f32::NEG_INFINITY)]),
        false,
    );
    add_global(
        &mut builder,
        "gnan",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(f32::NAN)]),
        false,
    );
    add_global(
        &mut builder,
        "gnegzero",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(-0.0)]),
        false,
    );
    add_global(
        &mut builder,
        "gbig",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(1e20)]),
        false,
    );
    add_global(
        &mut builder,
        "gsmall",
        f32_ty,
        GlobalInit::Leaves(vec![Constant::Float(1e-5)]),
        false,
    );

    let row = array_of_i32(&mut builder, 3);
    add_global(
        &mut builder,
        "ga",
        row,
        GlobalInit::Leaves(vec![Constant::Int(1), Constant::Int(2), Constant::Int(3)]),
        false,
    );
    add_global(
        &mut builder,
        "gzeros",
        row,
        GlobalInit::Leaves(vec![Constant::Int(0), Constant::Int(0), Constant::Int(0)]),
        false,
    );

    add_global(&mut builder, "gza", row, GlobalInit::Zero, false);

    let grid = builder.array_type(row, 2).unwrap();
    add_global(
        &mut builder,
        "gc",
        grid,
        GlobalInit::Leaves(vec![
            Constant::Int(1),
            Constant::Int(2),
            Constant::Int(3),
            Constant::Int(0),
            Constant::Int(0),
            Constant::Int(0),
        ]),
        true,
    );

    let getarray_sig = FunctionType::new(vec![pointer_to(&mut builder, i32_ty)], i32_ty);
    builder
        .add_declaration("getarray".to_string(), getarray_sig)
        .unwrap();
    let putarray_sig =
        FunctionType::new(vec![i32_ty, pointer_to(&mut builder, i32_ty)], TypeId::VOID);
    builder
        .add_declaration("putarray".to_string(), putarray_sig)
        .unwrap();

    let main = builder
        .add_function("main".to_string(), FunctionType::new(vec![], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(main).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(zero)))
            .unwrap();
    }

    builder.into_module()
}

/// `i32 @f(i32 %n)`：栈对象 + load/store + 局部数组 GEP。
fn module_memory_ops() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let array = array_of_i32(&mut builder, 10);
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let n = sysyust_ir::ValueId::new(0);
        let x = fb
            .push_inst(entry, Instruction::Alloca(i32_ty))
            .unwrap()
            .unwrap();
        let arr = fb
            .push_inst(entry, Instruction::Alloca(array))
            .unwrap()
            .unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
        let element = fb
            .push_inst(
                entry,
                Instruction::GetElementPtr {
                    base: arr,
                    indices: vec![zero, n],
                },
            )
            .unwrap()
            .unwrap();
        let forty_two = fb.constant(Constant::Int(42)).unwrap();
        fb.push_inst(
            entry,
            Instruction::Store {
                value: forty_two,
                ptr: element,
            },
        )
        .unwrap();
        let loaded = fb
            .push_inst(entry, Instruction::Load { ptr: element })
            .unwrap()
            .unwrap();
        fb.push_inst(entry, Instruction::Store { value: n, ptr: x })
            .unwrap();
        let loaded_n = fb
            .push_inst(entry, Instruction::Load { ptr: x })
            .unwrap()
            .unwrap();
        let sum = fb
            .push_inst(
                entry,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Add,
                    lhs: loaded,
                    rhs: loaded_n,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(sum)))
            .unwrap();
    }
    builder.into_module()
}

/// `i32 @g(ptr %a, i32 %i, i32 %j)`：数组形参的 GEP（`[i, j]`）。
fn module_array_param_gep() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let array = array_of_i32(&mut builder, 10);
    let pointer = pointer_to(&mut builder, array);
    let function = builder
        .add_function(
            "g".to_string(),
            FunctionType::new(vec![pointer, i32_ty, i32_ty], i32_ty),
        )
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let base = sysyust_ir::ValueId::new(0);
        let i = sysyust_ir::ValueId::new(1);
        let j = sysyust_ir::ValueId::new(2);
        let element = fb
            .push_inst(
                entry,
                Instruction::GetElementPtr {
                    base,
                    indices: vec![i, j],
                },
            )
            .unwrap()
            .unwrap();
        let loaded = fb
            .push_inst(entry, Instruction::Load { ptr: element })
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(loaded)))
            .unwrap();
    }
    builder.into_module()
}

/// 循环：块参数降 phi（循环回边 + 两个前驱）。
fn module_loop_phi() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let main = builder
        .add_function("main".to_string(), FunctionType::new(vec![], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(main).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let loop_block = fb.new_block(None, vec![i32_ty, i32_ty]).unwrap();
        let body = fb.new_block(None, vec![]).unwrap();
        let exit = fb.new_block(None, vec![]).unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
        let ten = fb.constant(Constant::Int(10)).unwrap();
        let one = fb.constant(Constant::Int(1)).unwrap();
        // phi: (i, acc)，初始都从 entry 收到 0。
        fb.set_terminator(
            entry,
            Terminator::Jump {
                target: loop_block,
                args: vec![zero, zero],
            },
        )
        .unwrap();
        let i = sysyust_ir::ValueId::new(0);
        let acc = sysyust_ir::ValueId::new(1);
        let cond = fb
            .push_inst(
                loop_block,
                Instruction::Compare {
                    pred: Pred::Lt,
                    lhs: i,
                    rhs: ten,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(
            loop_block,
            Terminator::Branch {
                cond,
                then_bb: body,
                then_args: vec![],
                else_bb: exit,
                else_args: vec![],
            },
        )
        .unwrap();
        let acc_next = fb
            .push_inst(
                body,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Add,
                    lhs: acc,
                    rhs: i,
                },
            )
            .unwrap()
            .unwrap();
        let i_next = fb
            .push_inst(
                body,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Add,
                    lhs: i,
                    rhs: one,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(
            body,
            Terminator::Jump {
                target: loop_block,
                args: vec![i_next, acc_next],
            },
        )
        .unwrap();
        fb.set_terminator(exit, Terminator::Return(Some(acc)))
            .unwrap();
    }
    builder.into_module()
}

/// Compare 的三种降级：i32 使用插 `zext`、直接作分支条件是 i1、
/// 普通 i32 条件插 `icmp ne`。
fn module_compare_kinds() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let function = builder
        .add_function(
            "f".to_string(),
            FunctionType::new(vec![i32_ty, i32_ty], i32_ty),
        )
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let a = sysyust_ir::ValueId::new(0);
        let b = sysyust_ir::ValueId::new(1);
        let entry = fb.new_block(None, vec![]).unwrap();
        let second = fb.new_block(None, vec![]).unwrap();
        let then_bb = fb.new_block(None, vec![]).unwrap();
        let else_bb = fb.new_block(None, vec![]).unwrap();
        let fourth = fb.new_block(None, vec![]).unwrap();
        let fifth = fb.new_block(None, vec![]).unwrap();

        let slot = fb
            .push_inst(entry, Instruction::Alloca(i32_ty))
            .unwrap()
            .unwrap();
        // 结果作为普通 i32 使用（store 的值）-> 需要 zext。
        let lt = fb
            .push_inst(
                entry,
                Instruction::Compare {
                    pred: Pred::Lt,
                    lhs: a,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        fb.push_inst(
            entry,
            Instruction::Store {
                value: lt,
                ptr: slot,
            },
        )
        .unwrap();
        fb.set_terminator(
            entry,
            Terminator::Jump {
                target: second,
                args: vec![],
            },
        )
        .unwrap();

        // 结果只作为分支条件 -> 直接用 i1。
        let eq = fb
            .push_inst(
                second,
                Instruction::Compare {
                    pred: Pred::Eq,
                    lhs: a,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(
            second,
            Terminator::Branch {
                cond: eq,
                then_bb,
                then_args: vec![],
                else_bb,
                else_args: vec![],
            },
        )
        .unwrap();

        fb.set_terminator(then_bb, Terminator::Return(Some(lt)))
            .unwrap();

        // 普通 i32 值作为分支条件 -> 需要 icmp ne。
        fb.set_terminator(
            else_bb,
            Terminator::Branch {
                cond: a,
                then_bb: fourth,
                then_args: vec![],
                else_bb: fifth,
                else_args: vec![],
            },
        )
        .unwrap();
        fb.set_terminator(fourth, Terminator::Return(Some(a)))
            .unwrap();
        fb.set_terminator(fifth, Terminator::Return(Some(b)))
            .unwrap();
    }
    builder.into_module()
}

/// Branch 的 then/else 指向同一带参块：必须插入合成中转块。
fn module_branch_same_target() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let cond = sysyust_ir::ValueId::new(0);
        let entry = fb.new_block(None, vec![]).unwrap();
        let target = fb.new_block(None, vec![i32_ty]).unwrap();
        let one = fb.constant(Constant::Int(1)).unwrap();
        let two = fb.constant(Constant::Int(2)).unwrap();
        fb.set_terminator(
            entry,
            Terminator::Branch {
                cond,
                then_bb: target,
                then_args: vec![one],
                else_bb: target,
                else_args: vec![two],
            },
        )
        .unwrap();
        let param = sysyust_ir::ValueId::new(1);
        fb.set_terminator(target, Terminator::Return(Some(param)))
            .unwrap();
    }
    builder.into_module()
}

/// Branch 的 then/else 指向同一无参块：不需要 phi，也就不需要合成块。
fn module_branch_same_target_without_params() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let cond = sysyust_ir::ValueId::new(0);
        let entry = fb.new_block(None, vec![]).unwrap();
        let target = fb.new_block(None, vec![]).unwrap();
        let seven = fb.constant(Constant::Int(7)).unwrap();
        fb.set_terminator(
            entry,
            Terminator::Branch {
                cond,
                then_bb: target,
                then_args: vec![],
                else_bb: target,
                else_args: vec![],
            },
        )
        .unwrap();
        fb.set_terminator(target, Terminator::Return(Some(seven)))
            .unwrap();
    }
    builder.into_module()
}

/// 菱形 CFG：join 块有两个不同前驱，phi 有两条 incoming。
fn module_diamond_phi() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let cond = sysyust_ir::ValueId::new(0);
        let entry = fb.new_block(None, vec![]).unwrap();
        let left = fb.new_block(None, vec![]).unwrap();
        let right = fb.new_block(None, vec![]).unwrap();
        let join = fb.new_block(None, vec![i32_ty]).unwrap();
        let ten = fb.constant(Constant::Int(10)).unwrap();
        let twenty = fb.constant(Constant::Int(20)).unwrap();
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
                target: join,
                args: vec![ten],
            },
        )
        .unwrap();
        fb.set_terminator(
            right,
            Terminator::Jump {
                target: join,
                args: vec![twenty],
            },
        )
        .unwrap();
        let param = sysyust_ir::ValueId::new(1);
        fb.set_terminator(join, Terminator::Return(Some(param)))
            .unwrap();
    }
    builder.into_module()
}

/// float 指令（fadd/fsub/fmul/fdiv）、fcmp + zext、sitofp/fptosi 与 call。
fn module_floats_and_calls() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let f32_ty = TypeId::F32;

    let getint = builder
        .add_declaration("getint".to_string(), FunctionType::new(vec![], i32_ty))
        .unwrap();
    let putarray_sig =
        FunctionType::new(vec![i32_ty, pointer_to(&mut builder, i32_ty)], TypeId::VOID);
    let putarray = builder
        .add_declaration("putarray".to_string(), putarray_sig)
        .unwrap();

    let float_ops = builder
        .add_function(
            "float_ops".to_string(),
            FunctionType::new(vec![f32_ty, f32_ty], f32_ty),
        )
        .unwrap();
    {
        let mut fb = builder.function_builder(float_ops).unwrap();
        let a = sysyust_ir::ValueId::new(0);
        let b = sysyust_ir::ValueId::new(1);
        let entry = fb.new_block(None, vec![]).unwrap();
        let slot = fb
            .push_inst(entry, Instruction::Alloca(f32_ty))
            .unwrap()
            .unwrap();
        fb.push_inst(
            entry,
            Instruction::Store {
                value: a,
                ptr: slot,
            },
        )
        .unwrap();
        let loaded = fb
            .push_inst(entry, Instruction::Load { ptr: slot })
            .unwrap()
            .unwrap();
        let added = fb
            .push_inst(
                entry,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Add,
                    lhs: loaded,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        let subbed = fb
            .push_inst(
                entry,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Sub,
                    lhs: added,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        let mulled = fb
            .push_inst(
                entry,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Mul,
                    lhs: subbed,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        let divided = fb
            .push_inst(
                entry,
                Instruction::Binary {
                    op: sysyust_ir::BinaryOp::Div,
                    lhs: mulled,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(divided)))
            .unwrap();
    }

    let fcmp = builder
        .add_function(
            "fcmp_and_conv".to_string(),
            FunctionType::new(vec![f32_ty, f32_ty], i32_ty),
        )
        .unwrap();
    {
        let mut fb = builder.function_builder(fcmp).unwrap();
        let a = sysyust_ir::ValueId::new(0);
        let b = sysyust_ir::ValueId::new(1);
        let entry = fb.new_block(None, vec![]).unwrap();
        let yes = fb.new_block(None, vec![]).unwrap();
        let no = fb.new_block(None, vec![]).unwrap();
        let eq = fb
            .push_inst(
                entry,
                Instruction::Compare {
                    pred: Pred::Eq,
                    lhs: a,
                    rhs: b,
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(
            entry,
            Terminator::Branch {
                cond: eq,
                then_bb: yes,
                then_args: vec![],
                else_bb: no,
                else_args: vec![],
            },
        )
        .unwrap();
        // 同时作为 i32 使用（return 值）：既走 i1 分支又需要 zext。
        fb.set_terminator(yes, Terminator::Return(Some(eq)))
            .unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
        fb.set_terminator(no, Terminator::Return(Some(zero)))
            .unwrap();
    }

    let conv = builder
        .add_function("conv".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(conv).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let value = sysyust_ir::ValueId::new(0);
        let as_float = fb
            .push_inst(entry, Instruction::IntToFloat(value))
            .unwrap()
            .unwrap();
        let back = fb
            .push_inst(entry, Instruction::FloatToInt(as_float))
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(back)))
            .unwrap();
    }

    let array = array_of_i32(&mut builder, 3);
    let caller = builder
        .add_function(
            "caller".to_string(),
            FunctionType::new(vec![i32_ty], i32_ty),
        )
        .unwrap();
    {
        let mut fb = builder.function_builder(caller).unwrap();
        let n = sysyust_ir::ValueId::new(0);
        let entry = fb.new_block(None, vec![]).unwrap();
        let slot = fb
            .push_inst(entry, Instruction::Alloca(array))
            .unwrap()
            .unwrap();
        // 数组实参先按 `1 + (DA - DT)` 个 0 索引退化成 `*i32`。
        let zero = fb.constant(Constant::Int(0)).unwrap();
        let decayed = fb
            .push_inst(
                entry,
                Instruction::GetElementPtr {
                    base: slot,
                    indices: vec![zero, zero],
                },
            )
            .unwrap()
            .unwrap();
        let putarray_value = fb.function_value(putarray).unwrap();
        fb.push_inst(
            entry,
            Instruction::Call {
                callee: putarray_value,
                args: vec![n, decayed],
            },
        )
        .unwrap();
        let getint_value = fb.function_value(getint).unwrap();
        let read = fb
            .push_inst(
                entry,
                Instruction::Call {
                    callee: getint_value,
                    args: vec![],
                },
            )
            .unwrap()
            .unwrap();
        fb.set_terminator(entry, Terminator::Return(Some(read)))
            .unwrap();
    }

    builder.into_module()
}

/// 只有声明、没有定义的模块（`declare` 打印参数类型而非参数名）。
fn module_declarations_only() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    builder
        .add_declaration("getint".to_string(), FunctionType::new(vec![], i32_ty))
        .unwrap();
    let getarray_sig = FunctionType::new(vec![pointer_to(&mut builder, i32_ty)], i32_ty);
    builder
        .add_declaration("getarray".to_string(), getarray_sig)
        .unwrap();
    let starttime_sig = FunctionType::new(vec![i32_ty], TypeId::VOID);
    builder
        .add_declaration("_sysy_starttime".to_string(), starttime_sig)
        .unwrap();
    builder
        .add_declaration(
            "voidfn".to_string(),
            FunctionType::new(vec![], TypeId::VOID),
        )
        .unwrap();
    builder.into_module()
}

/// 同一个普通 i32 值在不同块里被用作分支条件：`%nz` 名字必须互不冲突。
fn module_nz_reused_condition() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let cond = sysyust_ir::ValueId::new(0);
        let entry = fb.new_block(None, vec![]).unwrap();
        let left = fb.new_block(None, vec![]).unwrap();
        let right = fb.new_block(None, vec![]).unwrap();
        let left_then = fb.new_block(None, vec![]).unwrap();
        let left_else = fb.new_block(None, vec![]).unwrap();
        let right_then = fb.new_block(None, vec![]).unwrap();
        let right_else = fb.new_block(None, vec![]).unwrap();
        let one = fb.constant(Constant::Int(1)).unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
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
            Terminator::Branch {
                cond,
                then_bb: left_then,
                then_args: vec![],
                else_bb: left_else,
                else_args: vec![],
            },
        )
        .unwrap();
        fb.set_terminator(
            right,
            Terminator::Branch {
                cond,
                then_bb: right_then,
                then_args: vec![],
                else_bb: right_else,
                else_args: vec![],
            },
        )
        .unwrap();
        fb.set_terminator(left_then, Terminator::Return(Some(cond)))
            .unwrap();
        fb.set_terminator(left_else, Terminator::Return(Some(one)))
            .unwrap();
        fb.set_terminator(right_then, Terminator::Return(Some(zero)))
            .unwrap();
        fb.set_terminator(right_else, Terminator::Return(Some(cond)))
            .unwrap();
    }
    builder.into_module()
}

/// 重复边指向源块自身（自环）：合成中转块里的 phi incoming 引用目标块自己的
/// 块参数，这是最容易出错的情形。
fn module_self_loop_duplicate_edges() -> sysyust_ir::Module {
    let mut builder = rv64();
    let i32_ty = TypeId::I32;
    let function = builder
        .add_function("f".to_string(), FunctionType::new(vec![i32_ty], i32_ty))
        .unwrap();
    {
        let mut fb = builder.function_builder(function).unwrap();
        let entry = fb.new_block(None, vec![]).unwrap();
        let loop_block = fb.new_block(None, vec![i32_ty]).unwrap();
        let zero = fb.constant(Constant::Int(0)).unwrap();
        let one = fb.constant(Constant::Int(1)).unwrap();
        let two = fb.constant(Constant::Int(2)).unwrap();
        let state = sysyust_ir::ValueId::new(1);
        fb.set_terminator(
            entry,
            Terminator::Jump {
                target: loop_block,
                args: vec![zero],
            },
        )
        .unwrap();
        fb.set_terminator(
            loop_block,
            Terminator::Branch {
                cond: state,
                then_bb: loop_block,
                then_args: vec![one],
                else_bb: loop_block,
                else_args: vec![two],
            },
        )
        .unwrap();
    }
    builder.into_module()
}

// -- 断言辅助 -------------------------------------------------------------

const DATALAYOUT: &str = "target datalayout = \"e-m:e-p:64:64-i64:64-i128:128-n32:64-S128\"\n";

/// 模块正文（`target datalayout` 行 + 一个空行之后的部分）拼上标准头部。
fn expected_body(body: &str) -> String {
    format!("{DATALAYOUT}\n{body}")
}

/// 断言整个模块的 dump 文本，并交给 `llvm-as` 复核。
fn assert_dump(case: &str, module: &sysyust_ir::Module, body: &str) {
    let dump = dump_module(module);
    assert_eq!(dump, expected_body(body), "unexpected dump for `{case}`");
    assert_llvm_as_accepts(case, &dump);
}

// -- 测试 -----------------------------------------------------------------

#[test]
fn dumps_empty_module() {
    let module = rv64().into_module();
    let dump = dump_module(&module);
    assert_eq!(dump, DATALAYOUT);
    assert_llvm_as_accepts("empty", &dump);
}

#[test]
fn dumps_globals_and_declarations() {
    assert_dump(
        "globals",
        &module_globals_and_declarations(),
        r#"@gi = global i32 -42, align 4
@gz = global i32 zeroinitializer, align 4
@gf = global float 1.5, align 4
@ginf = global float 0x7FF0000000000000, align 4
@gninf = global float 0xFFF0000000000000, align 4
@gnan = global float 0x7FF8000000000000, align 4
@gnegzero = global float -0.0, align 4
@gbig = global float 1.0e20, align 4
@gsmall = global float 1.0e-5, align 4
@ga = global [3 x i32] [i32 1, i32 2, i32 3], align 4
@gzeros = global [3 x i32] zeroinitializer, align 4
@gza = global [3 x i32] zeroinitializer, align 4
@gc = constant [2 x [3 x i32]] [[3 x i32] [i32 1, i32 2, i32 3], [3 x i32] [i32 0, i32 0, i32 0]], align 4

declare i32 @getarray(ptr)

declare void @putarray(i32, ptr)

define i32 @main() {
entry:
  ret i32 0
}
"#,
    );
}

#[test]
fn dumps_declarations_only() {
    assert_dump(
        "declarations",
        &module_declarations_only(),
        r#"declare i32 @getint()

declare i32 @getarray(ptr)

declare void @_sysy_starttime(i32)

declare void @voidfn()
"#,
    );
}

#[test]
fn dumps_alloca_load_store_and_local_array_gep() {
    assert_dump(
        "memory",
        &module_memory_ops(),
        r#"define i32 @f(i32 %0) {
entry:
  %1 = alloca i32, align 4
  %2 = alloca [10 x i32], align 4
  %4 = getelementptr inbounds [10 x i32], ptr %2, i32 0, i32 %0
  store i32 42, ptr %4, align 4
  %6 = load i32, ptr %4, align 4
  store i32 %0, ptr %1, align 4
  %7 = load i32, ptr %1, align 4
  %8 = add i32 %6, %7
  ret i32 %8
}
"#,
    );
}

#[test]
fn dumps_gep_on_array_parameter() {
    assert_dump(
        "array-param",
        &module_array_param_gep(),
        r#"define i32 @g(ptr %0, i32 %1, i32 %2) {
entry:
  %3 = getelementptr inbounds [10 x i32], ptr %0, i32 %1, i32 %2
  %4 = load i32, ptr %3, align 4
  ret i32 %4
}
"#,
    );
}

#[test]
fn dumps_block_params_as_phi_for_loop() {
    assert_dump(
        "loop-phi",
        &module_loop_phi(),
        r#"define i32 @main() {
entry:
  br label %bb1

bb1:
  %0 = phi i32 [ 0, %entry ], [ %7, %bb2 ]
  %1 = phi i32 [ 0, %entry ], [ %6, %bb2 ]
  %5 = icmp slt i32 %0, 10
  br i1 %5, label %bb2, label %bb3

bb2:
  %6 = add i32 %1, %0
  %7 = add i32 %0, 1
  br label %bb1

bb3:
  ret i32 %1
}
"#,
    );
}

#[test]
fn dumps_phi_with_multiple_distinct_predecessors() {
    assert_dump(
        "diamond",
        &module_diamond_phi(),
        r#"define i32 @f(i32 %0) {
entry:
  %nz0 = icmp ne i32 %0, 0
  br i1 %nz0, label %bb1, label %bb2

bb1:
  br label %bb3

bb2:
  br label %bb3

bb3:
  %1 = phi i32 [ 10, %bb1 ], [ 20, %bb2 ]
  ret i32 %1
}
"#,
    );
}

#[test]
fn dumps_compare_i1_zext_and_icmp_ne_lowering() {
    assert_dump(
        "compare",
        &module_compare_kinds(),
        r#"define i32 @f(i32 %0, i32 %1) {
entry:
  %2 = alloca i32, align 4
  %3 = icmp slt i32 %0, %1
  %z3 = zext i1 %3 to i32
  store i32 %z3, ptr %2, align 4
  br label %bb1

bb1:
  %4 = icmp eq i32 %0, %1
  br i1 %4, label %bb2, label %bb3

bb2:
  ret i32 %z3

bb3:
  %nz0 = icmp ne i32 %0, 0
  br i1 %nz0, label %bb4, label %bb5

bb4:
  ret i32 %0

bb5:
  ret i32 %1
}
"#,
    );
}

#[test]
fn dumps_synthesized_block_for_duplicate_branch_edges() {
    // then/else 指向同一个带参块：phi 的 pred label 必须唯一，所以插入合成中转块。
    assert_dump(
        "same-target",
        &module_branch_same_target(),
        r#"define i32 @f(i32 %0) {
entry:
  %nz0 = icmp ne i32 %0, 0
  br i1 %nz0, label %bb1, label %bb2

bb2:
  br label %bb1

bb1:
  %1 = phi i32 [ 1, %entry ], [ 2, %bb2 ]
  ret i32 %1
}
"#,
    );
}

#[test]
fn dumps_duplicate_branch_edges_without_params_directly() {
    assert_dump(
        "same-target-no-params",
        &module_branch_same_target_without_params(),
        r#"define i32 @f(i32 %0) {
entry:
  %nz0 = icmp ne i32 %0, 0
  br i1 %nz0, label %bb1, label %bb1

bb1:
  ret i32 7
}
"#,
    );
}

#[test]
fn dumps_nz_names_are_unique_when_condition_is_reused() {
    assert_dump(
        "nz-reused",
        &module_nz_reused_condition(),
        r#"define i32 @f(i32 %0) {
entry:
  %nz0_0 = icmp ne i32 %0, 0
  br i1 %nz0_0, label %bb1, label %bb2

bb1:
  %nz0_1 = icmp ne i32 %0, 0
  br i1 %nz0_1, label %bb3, label %bb4

bb2:
  %nz0_2 = icmp ne i32 %0, 0
  br i1 %nz0_2, label %bb5, label %bb6

bb3:
  ret i32 %0

bb4:
  ret i32 1

bb5:
  ret i32 0

bb6:
  ret i32 %0
}
"#,
    );
}

#[test]
fn dumps_float_instructions_and_calls() {
    assert_dump(
        "floats",
        &module_floats_and_calls(),
        r#"declare i32 @getint()

declare void @putarray(i32, ptr)

define float @float_ops(float %0, float %1) {
entry:
  %2 = alloca float, align 4
  store float %0, ptr %2, align 4
  %3 = load float, ptr %2, align 4
  %4 = fadd float %3, %1
  %5 = fsub float %4, %1
  %6 = fmul float %5, %1
  %7 = fdiv float %6, %1
  ret float %7
}

define i32 @fcmp_and_conv(float %0, float %1) {
entry:
  %2 = fcmp oeq float %0, %1
  %z2 = zext i1 %2 to i32
  br i1 %2, label %bb1, label %bb2

bb1:
  ret i32 %z2

bb2:
  ret i32 0
}

define i32 @conv(i32 %0) {
entry:
  %1 = sitofp i32 %0 to float
  %2 = fptosi float %1 to i32
  ret i32 %2
}

define i32 @caller(i32 %0) {
entry:
  %1 = alloca [3 x i32], align 4
  %3 = getelementptr inbounds [3 x i32], ptr %1, i32 0, i32 0
  call void @putarray(i32 %0, ptr %3)
  %6 = call i32 @getint()
  ret i32 %6
}
"#,
    );
}

#[test]
fn dump_is_deterministic_and_well_formed() {
    let module = module_floats_and_calls();
    let first = dump_module(&module);
    let second = dump_module(&module);
    assert_eq!(first, second, "dump must be deterministic");
    assert!(first.ends_with('\n'), "dump must end with a newline");
    assert!(!first.contains('\r'), "dump must use LF line endings");
    for line in first.lines() {
        assert_eq!(line.trim_end(), line, "trailing whitespace in {line:?}");
    }
    assert_llvm_as_accepts("deterministic", &first);
}

#[test]
fn dumps_self_loop_with_duplicate_edges() {
    assert_dump(
        "self-loop-duplicate",
        &module_self_loop_duplicate_edges(),
        r#"define i32 @f(i32 %0) {
entry:
  br label %bb1

bb1:
  %1 = phi i32 [ 0, %entry ], [ 1, %bb1 ], [ 2, %bb2 ]
  %nz1 = icmp ne i32 %1, 0
  br i1 %nz1, label %bb1, label %bb2

bb2:
  br label %bb1
}
"#,
    );
}
