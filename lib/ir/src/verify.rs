//! IR verifier：全量检查模块/函数是否满足 IR 不变量。
//!
//! 与 [`crate::builder`] 的即时检查互补：builder 只保证“构造路径”上的局部正确性，
//! verifier 负责检查**任意来源**（手工构造 / 反序列化 / 优化 pass 之后）的 IR：
//!
//! - 模块级：`DataLayout`、类型表良构、全局命名空间（globals ∪ functions 唯一）、
//!   全局对象类型与初始化器；
//! - 函数级：签名、声明/定义形态、形参 SSA 值、值 arena 一致性（`ValueKind` 与
//!   类型自洽、引用的 Global/Function/Block/Instruction 有效）、块参数、指令结果、
//!   terminator、CFG 可达性与 SSA 支配性。
//!
//! 错误**全部收集**进 `Vec<IrError>`（不因首个错误提前返回），并且**绝不 panic**：
//! 非法 `TypeId`/`ValueId`/`BlockId`/`InstructionId` 一律转成结构化错误。
//!
//! [`IrVerifier::verify_function`] 只检查该函数本身（含它引用的类型/全局/函数是否
//! 可解析），不重复模块级检查（`DataLayout`、类型表全表良构、全局对象、全局命名
//! 空间）；需要这些检查请用 [`IrVerifier::verify_module`]。
//!
//! SSA 支配性的定义约定（与设计文档一致）：
//!
//! - `Constant` / `Global` / `Function` 值在函数入口之前定义，支配所有块与指令；
//! - `FunctionParam(i)` 在函数入口定义，支配整个函数；
//! - `BlockParam{block, index}` 在 `block` 入口定义（因此支配该块的全部指令）；
//! - 指令结果在其所在块的指令位置定义：同块要求定义下标 < 使用下标，跨块要求
//!   定义块支配使用块；
//! - Jump/Branch 的实参是**源块 terminator 处的使用**（回边也一样：在 body 内定义的
//!   实参只需支配 body 的 terminator，不需要支配边目标块），但“实参就是目标块自身
//!   的块参数”的情形不计为使用（block 参数降级为 phi 时的自引用/合流惯用法）。

use std::collections::{HashMap, HashSet};

use crate::error::IrError;
use crate::id::{BlockId, FunctionId, GlobalId, InstructionId, ValueId};
use crate::model::{
    Function, FunctionType, GlobalInit, Instruction, Module, Terminator, ValueKind,
};
use crate::ty::{Type, TypeId};

/// 全量 IR 验证器。
pub trait IrVerifier {
    type Error;

    /// 验证整个模块。
    fn verify_module(&self, module: &Module) -> Result<(), Vec<Self::Error>>;

    /// 验证单个函数（需要 `module` 才能拿到 types/data_layout/globals/functions）。
    fn verify_function(
        &self,
        module: &Module,
        function: FunctionId,
    ) -> Result<(), Vec<Self::Error>>;
}

/// 默认 verifier。
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultVerifier;

impl DefaultVerifier {
    pub fn new() -> Self {
        Self
    }
}

impl IrVerifier for DefaultVerifier {
    type Error = IrError;

    fn verify_module(&self, module: &Module) -> Result<(), Vec<IrError>> {
        let mut errors = Vec::new();
        if let Err(error) = module.data_layout.validate() {
            errors.push(error);
        }
        check_type_table(module, &mut errors);
        check_global_namespace(module, &mut errors);
        check_globals(module, &mut errors);
        for index in 0..module.functions.len() {
            check_function(module, FunctionId::new(index as u32), &mut errors);
        }
        into_result(errors)
    }

    fn verify_function(&self, module: &Module, function: FunctionId) -> Result<(), Vec<IrError>> {
        let mut errors = Vec::new();
        check_function(module, function, &mut errors);
        into_result(errors)
    }
}

fn into_result(errors: Vec<IrError>) -> Result<(), Vec<IrError>> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

// -- 模块级检查 ---------------------------------------------------------------

/// 类型表良构：内建类型驻留在保留 ID 上；每个类型形状合法。
///
/// - `Pointer(T)`：`T` 可解析且是有尺寸类型（V1 没有 `**T` / `*void` / `*fn`）；
/// - `Array(E, n)`：`E` 可解析且是有尺寸类型；
/// - `Function(params, ret)`：参数 ∈ {`i32`,`f32`,`*T`}，返回 ∈ {`void`,`i32`,`f32`}。
///
/// 零长数组类型本身在类型表里只是一段零字节布局；是否可以作为对象由全局/`alloca`
/// 的检查（`ZeroSizedObject`）拒绝。
fn check_type_table(module: &Module, errors: &mut Vec<IrError>) {
    for (type_id, expected) in [
        (TypeId::VOID, Type::Void),
        (TypeId::I32, Type::I32),
        (TypeId::F32, Type::F32),
    ] {
        match module.types.try_get(type_id) {
            None => errors.push(IrError::UnknownType { type_id }),
            Some(found) if *found != expected => errors.push(IrError::InvalidType {
                type_id,
                message: format!("reserved built-in type must be {expected:?}, found {found:?}"),
            }),
            Some(_) => {}
        }
    }

    for (index, ty) in module.types.types().iter().enumerate() {
        let type_id = TypeId::new(index as u32);
        match ty {
            Type::Void | Type::I32 | Type::F32 => {}
            Type::Array(element, _len) => {
                if module.types.try_get(*element).is_none() {
                    errors.push(IrError::UnknownType { type_id: *element });
                } else if !module.types.is_sized(*element) {
                    errors.push(IrError::InvalidType {
                        type_id,
                        message: format!("array element type {element} is not a sized object type"),
                    });
                }
            }
            Type::Pointer(pointee) => {
                if module.types.try_get(*pointee).is_none() {
                    errors.push(IrError::UnknownType { type_id: *pointee });
                } else if !module.types.is_sized(*pointee) {
                    errors.push(IrError::InvalidType {
                        type_id,
                        message: format!(
                            "pointer pointee {pointee} must be a sized object type \
                             (V1 has no **T / *void / *fn)"
                        ),
                    });
                }
            }
            Type::Function(params, ret) => {
                match module.types.try_get(*ret) {
                    None => errors.push(IrError::UnknownType { type_id: *ret }),
                    Some(resolved) => {
                        if !matches!(resolved, Type::Void | Type::I32 | Type::F32) {
                            errors.push(IrError::InvalidType {
                                type_id,
                                message: format!("function return type {ret} must be void/i32/f32"),
                            });
                        }
                    }
                }
                for (position, parameter) in params.iter().enumerate() {
                    if module.types.try_get(*parameter).is_none() {
                        errors.push(IrError::UnknownType {
                            type_id: *parameter,
                        });
                    } else if !is_valid_parameter_type(module, *parameter) {
                        errors.push(IrError::InvalidType {
                            type_id,
                            message: format!(
                                "function parameter {position} has type {parameter}, \
                                 expected i32/f32/*T"
                            ),
                        });
                    }
                }
            }
        }
    }
}

/// 函数参数允许的类型：`i32`、`f32` 或指向有尺寸对象的指针（V1 无 `**T`）。
fn is_valid_parameter_type(module: &Module, ty: TypeId) -> bool {
    module.is_scalar(ty)
        || module
            .types
            .pointee(ty)
            .is_some_and(|pointee| module.types.is_sized(pointee))
}

/// 全局命名空间：globals ∪ functions 的名字唯一。
fn check_global_namespace(module: &Module, errors: &mut Vec<IrError>) {
    let mut names: HashSet<&str> =
        HashSet::with_capacity(module.globals.len() + module.functions.len());
    for global in &module.globals {
        if !names.insert(global.name.as_str()) {
            errors.push(IrError::DuplicateName {
                name: global.name.clone(),
            });
        }
    }
    for function in &module.functions {
        if !names.insert(function.name.as_str()) {
            errors.push(IrError::DuplicateName {
                name: function.name.clone(),
            });
        }
    }
}

/// 全局对象：类型是有尺寸非零对象；`Leaves` 长度/叶子类型与对象类型匹配。
fn check_globals(module: &Module, errors: &mut Vec<IrError>) {
    for (index, global) in module.globals.iter().enumerate() {
        let global_id = GlobalId::new(index as u32);
        if module.types.try_get(global.ty).is_none() {
            errors.push(IrError::UnknownType { type_id: global.ty });
            continue;
        }
        if !module.types.is_sized(global.ty) {
            errors.push(IrError::TypeNotSized { type_id: global.ty });
            continue;
        }
        let Some(size) = module.size_of(global.ty) else {
            errors.push(IrError::InvalidGlobal {
                global: global_id,
                message: format!(
                    "type {} has no computable size (layout overflow)",
                    global.ty
                ),
            });
            continue;
        };
        if size == 0 {
            errors.push(IrError::ZeroSizedObject { type_id: global.ty });
            continue;
        }
        if let GlobalInit::Leaves(leaves) = &global.init {
            let expected = module.types.leaf_count(global.ty);
            if leaves.len() != expected {
                errors.push(IrError::GlobalInitLength {
                    global: global_id,
                    expected,
                    found: leaves.len(),
                });
            }
            let leaf_type = module.types.leaf_type(global.ty);
            for (leaf_index, leaf) in leaves.iter().enumerate() {
                if leaf.ty() != leaf_type {
                    errors.push(IrError::GlobalInitType {
                        global: global_id,
                        index: leaf_index,
                    });
                }
            }
        }
    }
}

// -- 函数级检查 ---------------------------------------------------------------

fn check_function(module: &Module, function_id: FunctionId, errors: &mut Vec<IrError>) {
    let Some(function) = module.function(function_id) else {
        errors.push(IrError::InvalidFunction {
            function: function_id,
            message: "unknown function id".to_string(),
        });
        return;
    };

    check_function_signature(module, function_id, &function.signature, errors);

    if function.is_declaration {
        if !function.blocks.is_empty() {
            errors.push(IrError::DeclarationHasBlocks {
                function: function_id,
            });
        }
    } else if function.blocks.is_empty() {
        // 定义必须有函数体；entry block 就是 `blocks[0]`（数据模型没有独立的 entry 字段）。
        errors.push(IrError::DefinitionHasNoBlocks {
            function: function_id,
        });
    }

    check_function_params(function_id, function, errors);
    check_values(module, function_id, function, errors);

    let instruction_results = collect_instruction_results(function);
    check_blocks(module, function_id, function, &instruction_results, errors);
    check_cfg_and_dominance(module, function_id, function, errors);
}

/// 函数签名：返回 `{void,i32,f32}`，参数 `{i32,f32,*T}`。
fn check_function_signature(
    module: &Module,
    function_id: FunctionId,
    signature: &FunctionType,
    errors: &mut Vec<IrError>,
) {
    match module.types.try_get(signature.ret) {
        None => errors.push(IrError::UnknownType {
            type_id: signature.ret,
        }),
        Some(resolved) => {
            if !matches!(resolved, Type::Void | Type::I32 | Type::F32) {
                errors.push(IrError::InvalidFunction {
                    function: function_id,
                    message: format!(
                        "invalid return type {}: V1 only allows void/i32/f32",
                        signature.ret
                    ),
                });
            }
        }
    }

    for (position, parameter) in signature.params.iter().enumerate() {
        if module.types.try_get(*parameter).is_none() {
            errors.push(IrError::UnknownType {
                type_id: *parameter,
            });
        } else if !is_valid_parameter_type(module, *parameter) {
            errors.push(IrError::InvalidFunction {
                function: function_id,
                message: format!(
                    "invalid type {} for parameter {position}: V1 only allows i32/f32/*T",
                    parameter
                ),
            });
        }
    }
}

/// `Function::params` 必须与签名一一对应：第 `i` 个元素是 `FunctionParam(i)` 值。
fn check_function_params(function_id: FunctionId, function: &Function, errors: &mut Vec<IrError>) {
    if function.params.len() != function.signature.params.len() {
        errors.push(IrError::InvalidFunction {
            function: function_id,
            message: format!(
                "function has {} SSA parameter values but signature declares {} parameters",
                function.params.len(),
                function.signature.params.len()
            ),
        });
    }
    for (position, parameter) in function.params.iter().enumerate() {
        match function.values.get(parameter.index()) {
            None => errors.push(IrError::InvalidValue {
                function: function_id,
                value: *parameter,
            }),
            Some(data) => match data.kind {
                ValueKind::FunctionParam(index) if index as usize == position => {}
                _ => errors.push(IrError::InvalidFunction {
                    function: function_id,
                    message: format!(
                        "params[{position}] = {parameter} is not the FunctionParam({position}) \
                         SSA value"
                    ),
                }),
            },
        }
    }
}

/// 值 arena 一致性：每个 `ValueData` 的类型可解析，且 `ValueKind` 与类型自洽。
fn check_values(
    module: &Module,
    function_id: FunctionId,
    function: &Function,
    errors: &mut Vec<IrError>,
) {
    let signature_params = &function.signature.params;
    let mut seen_function_params = vec![false; signature_params.len()];

    for (index, data) in function.values.iter().enumerate() {
        let value = ValueId::new(index as u32);
        let stored_type = module.types.try_get(data.ty);
        if stored_type.is_none() {
            errors.push(IrError::UnknownType { type_id: data.ty });
        }

        match &data.kind {
            ValueKind::Constant(constant) => {
                if stored_type.is_some() && data.ty != constant.ty() {
                    errors.push(IrError::TypeMismatch {
                        function: function_id,
                        expected: constant.ty(),
                        found: data.ty,
                    });
                }
            }
            ValueKind::Global(global) => match module.global(*global) {
                None => errors.push(IrError::InvalidValue {
                    function: function_id,
                    value,
                }),
                Some(global_ref) => {
                    if stored_type.is_some() && module.types.try_get(global_ref.ty).is_some() {
                        let expected = Type::Pointer(global_ref.ty);
                        if stored_type != Some(&expected) {
                            push_structural_type_mismatch(
                                module,
                                function_id,
                                value,
                                data.ty,
                                &expected,
                                errors,
                            );
                        }
                    }
                }
            },
            ValueKind::Function(callee) => match module.function(*callee) {
                None => errors.push(IrError::InvalidValue {
                    function: function_id,
                    value,
                }),
                Some(callee_ref) => {
                    if stored_type.is_some() {
                        let expected = Type::Function(
                            callee_ref.signature.params.clone(),
                            callee_ref.signature.ret,
                        );
                        if stored_type != Some(&expected) {
                            push_structural_type_mismatch(
                                module,
                                function_id,
                                value,
                                data.ty,
                                &expected,
                                errors,
                            );
                        }
                    }
                }
            },
            ValueKind::FunctionParam(position) => {
                let position = *position as usize;
                if position >= signature_params.len() {
                    errors.push(IrError::InvalidValue {
                        function: function_id,
                        value,
                    });
                } else {
                    if seen_function_params[position] {
                        // 同一个形参位置被两个 SSA 值定义：违反“形参与 values 一一对应”。
                        errors.push(IrError::InvalidValue {
                            function: function_id,
                            value,
                        });
                    }
                    seen_function_params[position] = true;
                    if stored_type.is_some() && data.ty != signature_params[position] {
                        errors.push(IrError::TypeMismatch {
                            function: function_id,
                            expected: signature_params[position],
                            found: data.ty,
                        });
                    }
                }
            }
            ValueKind::BlockParam { block, index } => match module.block(function_id, *block) {
                Err(error) => errors.push(error),
                Ok(block_ref) => {
                    let parameter = *index as usize;
                    match block_ref.params.get(parameter) {
                        Some(defined) if *defined == value => {}
                        _ => errors.push(IrError::InvalidValue {
                            function: function_id,
                            value,
                        }),
                    }
                }
            },
            ValueKind::Instruction(instruction_id) => {
                match module.instruction(function_id, *instruction_id) {
                    Err(error) => errors.push(error),
                    Ok(instruction) => {
                        if stored_type.is_some() {
                            // 指令自身非法时由 `check_blocks` 报告，这里只做类型结构比对。
                            if let Ok(Some(expected)) =
                                module.instruction_result_type(function_id, instruction)
                            {
                                if stored_type != Some(&expected) {
                                    push_structural_type_mismatch(
                                        module,
                                        function_id,
                                        value,
                                        data.ty,
                                        &expected,
                                        errors,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 值 arena 中 `Instruction(id)` 结果的预期类型没有对应的 `TypeId` 时，退化为
/// `InvalidValue`（该 value 条目本身不自洽）；能找到时用 `TypeMismatch` 更精确。
fn push_structural_type_mismatch(
    module: &Module,
    function: FunctionId,
    value: ValueId,
    found: TypeId,
    expected: &Type,
    errors: &mut Vec<IrError>,
) {
    match module
        .types
        .types()
        .iter()
        .position(|ty| ty == expected)
        .map(|index| TypeId::new(index as u32))
    {
        Some(expected_id) => errors.push(IrError::TypeMismatch {
            function,
            expected: expected_id,
            found,
        }),
        None => errors.push(IrError::InvalidValue { function, value }),
    }
}

/// 收集每个 `InstructionId` 对应的结果 SSA 值（正常恰好 1 个；`store`/`void call` 0 个）。
fn collect_instruction_results(function: &Function) -> HashMap<InstructionId, Vec<ValueId>> {
    let mut results: HashMap<InstructionId, Vec<ValueId>> = HashMap::new();
    for (index, data) in function.values.iter().enumerate() {
        if let ValueKind::Instruction(instruction_id) = &data.kind {
            results
                .entry(*instruction_id)
                .or_default()
                .push(ValueId::new(index as u32));
        }
    }
    results
}

/// 基本块 / 块参数 / 指令 / terminator 检查。
fn check_blocks(
    module: &Module,
    function_id: FunctionId,
    function: &Function,
    instruction_results: &HashMap<InstructionId, Vec<ValueId>>,
    errors: &mut Vec<IrError>,
) {
    let mut block_names: HashSet<&str> = HashSet::with_capacity(function.blocks.len());

    for (block_index, block) in function.blocks.iter().enumerate() {
        let block_id = BlockId::new(block_index as u32);

        if !block_names.insert(block.name.as_str()) {
            errors.push(IrError::InvalidBlock {
                function: function_id,
                block: block_id,
                message: format!("duplicate block name `{}`", block.name),
            });
        }

        // 块参数：entry block 不允许有参数；类型 V1 只允许 i32/f32。
        if block_index == 0 && !block.params.is_empty() {
            errors.push(IrError::EntryBlockHasParams {
                function: function_id,
            });
        }
        for (parameter, &value) in block.params.iter().enumerate() {
            match function.values.get(value.index()) {
                None => errors.push(IrError::InvalidValue {
                    function: function_id,
                    value,
                }),
                Some(data) => {
                    if !module.is_scalar(data.ty) {
                        errors.push(IrError::InvalidBlockParam {
                            function: function_id,
                            block: block_id,
                            parameter,
                            type_id: data.ty,
                        });
                    }
                }
            }
        }

        // 指令：alloca 只允许 entry；call 的 callee 必须是 Function 值；结果值必须一致。
        for (instruction_index, instruction) in block.instructions.iter().enumerate() {
            let instruction_id = InstructionId::new(block_id, instruction_index as u32);
            if matches!(instruction, Instruction::Alloca(_)) && block_index != 0 {
                errors.push(IrError::AllocaNotInEntry {
                    function: function_id,
                    block: block_id,
                });
            }
            if let Instruction::Call { callee, .. } = instruction {
                if let Some(data) = function.values.get(callee.index()) {
                    if !matches!(data.kind, ValueKind::Function(_)) {
                        errors.push(IrError::InvalidCall {
                            function: function_id,
                            message: format!(
                                "callee {callee} is not a function value (V1 has no function \
                                 pointers)"
                            ),
                        });
                    }
                }
                // callee 越界时由 `instruction_result_type` 报告 InvalidValue。
            }
            check_instruction_result(
                module,
                function_id,
                function,
                instruction_id,
                instruction,
                instruction_results,
                errors,
            );
        }

        // terminator：定义中每块都必须有；目标块/实参/条件/返回类型由 check_terminator 检查
        // （它逐个检查所有出边的块参数数量与类型）。
        match &block.terminator {
            None => errors.push(IrError::BlockMissingTerminator {
                function: function_id,
                block: block_id,
            }),
            Some(terminator) => {
                if let Err(error) = module.check_terminator(function_id, block_id, terminator) {
                    errors.push(error);
                }
            }
        }
    }
}

fn check_instruction_result(
    module: &Module,
    function_id: FunctionId,
    function: &Function,
    instruction_id: InstructionId,
    instruction: &Instruction,
    instruction_results: &HashMap<InstructionId, Vec<ValueId>>,
    errors: &mut Vec<IrError>,
) {
    let results = instruction_results
        .get(&instruction_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    match module.instruction_result_type(function_id, instruction) {
        Ok(Some(expected)) => {
            if results.is_empty() {
                errors.push(IrError::InvalidInstruction {
                    function: function_id,
                    message: format!("instruction {instruction_id} must have a result SSA value"),
                });
            } else {
                if results.len() > 1 {
                    errors.push(IrError::InvalidInstruction {
                        function: function_id,
                        message: format!(
                            "instruction {instruction_id} has {} result SSA values (expected 1)",
                            results.len()
                        ),
                    });
                }
                for &result in results {
                    let Some(data) = function.values.get(result.index()) else {
                        continue;
                    };
                    if module.types.try_get(data.ty).is_none() {
                        // 未知类型由 `check_values` 报告，这里不重复。
                        continue;
                    }
                    if module.types.try_get(data.ty) != Some(&expected) {
                        push_structural_type_mismatch(
                            module,
                            function_id,
                            result,
                            data.ty,
                            &expected,
                            errors,
                        );
                    }
                }
            }
        }
        Ok(None) => {
            // `store` / `void call` 没有结果值。
            for &result in results {
                errors.push(IrError::InvalidInstruction {
                    function: function_id,
                    message: format!(
                        "instruction {instruction_id} has no result type but value {result} \
                         claims to be its result"
                    ),
                });
            }
        }
        Err(error) => errors.push(error),
    }
}

// -- CFG 可达性与 SSA 支配性 ---------------------------------------------------

/// 支配性分析结果。
struct Dominators {
    /// 从 entry（block 0）沿 CFG 可达的块。
    reachable: Vec<bool>,
    /// `dominates[use][def]`：块 `def` 是否支配块 `use`。
    ///
    /// 不可达块的对应行保持全 `false`（不可达块本身会报 `UnreachableBlock`）。
    dominates: Vec<Vec<bool>>,
}

fn check_cfg_and_dominance(
    module: &Module,
    function_id: FunctionId,
    function: &Function,
    errors: &mut Vec<IrError>,
) {
    let block_count = function.blocks.len();
    if block_count == 0 {
        return;
    }
    let dominators = compute_dominators(module, function_id, function);

    // 1. 可达性：定义中的所有块必须从 entry（block 0）可达。
    for (index, reachable) in dominators.reachable.iter().enumerate() {
        if !reachable {
            errors.push(IrError::UnreachableBlock {
                function: function_id,
                block: BlockId::new(index as u32),
            });
        }
    }

    // 2. 支配性：检查每条指令/terminator 操作数。
    for (block_index, block) in function.blocks.iter().enumerate() {
        if !dominators.reachable[block_index] {
            // 不可达块已经报错，跳过其支配性检查以免产生误导性的连锁错误。
            continue;
        }
        for (instruction_index, instruction) in block.instructions.iter().enumerate() {
            for operand in instruction_operands(instruction) {
                check_operand_dominance(
                    function,
                    function_id,
                    &dominators,
                    operand,
                    block_index,
                    Some(instruction_index as u32),
                    errors,
                );
            }
        }
        let Some(terminator) = &block.terminator else {
            continue;
        };
        for (operand, edge_target) in terminator_operands(terminator) {
            if let Some(target) = edge_target {
                if is_incoming_self_reference(function, operand, target) {
                    // 目标块的 incoming 实参引用目标块自身的块参数：不计为使用。
                    continue;
                }
            }
            // 回边实参同样定位在**源块**的 terminator 处：只需源块内定义点支配 terminator。
            check_operand_dominance(
                function,
                function_id,
                &dominators,
                operand,
                block_index,
                None,
                errors,
            );
        }
    }
}

/// 迭代数据流算法计算支配集（不需要支配树；块数很小）。
fn compute_dominators(module: &Module, function_id: FunctionId, function: &Function) -> Dominators {
    let block_count = function.blocks.len();
    if block_count == 0 {
        return Dominators {
            reachable: Vec::new(),
            dominates: Vec::new(),
        };
    }
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); block_count];
    let mut predecessors: Vec<Vec<usize>> = vec![Vec::new(); block_count];
    for (index, block_successors) in successors.iter_mut().enumerate() {
        let block_id = BlockId::new(index as u32);
        for edge in module.edges(function_id, block_id) {
            let target = edge.target.index();
            // 目标块非法（UnknownBlock）已由 terminator 检查报告，这里只处理有效目标。
            if target < block_count {
                block_successors.push(target);
                predecessors[target].push(index);
            }
        }
    }

    // 可达性：从 entry（block 0）做 DFS。
    let mut reachable = vec![false; block_count];
    reachable[0] = true;
    let mut worklist = vec![0usize];
    while let Some(index) = worklist.pop() {
        for &next in &successors[index] {
            if !reachable[next] {
                reachable[next] = true;
                worklist.push(next);
            }
        }
    }

    // 支配集迭代：entry 的支配集是 {entry}；其余块初始化为全 true（顶元素），
    // 反复用 preds 的交集收缩直到不动点。
    let mut dominates = vec![vec![false; block_count]; block_count];
    for index in 1..block_count {
        if reachable[index] {
            dominates[index] = vec![true; block_count];
        }
    }
    dominates[0][0] = true;
    loop {
        let mut changed = false;
        for index in 1..block_count {
            if !reachable[index] {
                continue;
            }
            let mut next: Vec<bool> = Vec::new();
            for &predecessor in &predecessors[index] {
                if !reachable[predecessor] {
                    continue;
                }
                if next.is_empty() {
                    next = dominates[predecessor].clone();
                } else {
                    for definition in 0..block_count {
                        next[definition] &= dominates[predecessor][definition];
                    }
                }
            }
            // 可达的非 entry 块至少有一个可达前驱（BFS 性质）。
            if next.is_empty() {
                continue;
            }
            next[index] = true;
            if next != dominates[index] {
                dominates[index] = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    Dominators {
        reachable,
        dominates,
    }
}

fn check_operand_dominance(
    function: &Function,
    function_id: FunctionId,
    dominators: &Dominators,
    operand: ValueId,
    use_block: usize,
    use_instruction: Option<u32>,
    errors: &mut Vec<IrError>,
) {
    let Some(data) = function.values.get(operand.index()) else {
        // 无效 ValueId 已由指令/terminator 的类型检查报告。
        return;
    };
    let block_count = function.blocks.len();

    match &data.kind {
        // 常量 / 全局地址 / 函数值在函数入口之前定义，支配一切。
        ValueKind::Constant(_) | ValueKind::Global(_) | ValueKind::Function(_) => {}
        // 函数形参支配整个函数。
        ValueKind::FunctionParam(_) => {}
        ValueKind::BlockParam { block, .. } => {
            let definition_block = block.index();
            if definition_block >= block_count || definition_block == use_block {
                // 自引用（含目标块实参场景）或非法块：非法块已由值 arena 检查报告。
                return;
            }
            if !dominators.dominates[use_block][definition_block] {
                errors.push(IrError::DominanceViolation {
                    function: function_id,
                    block: BlockId::new(use_block as u32),
                    value: operand,
                });
            }
        }
        ValueKind::Instruction(instruction_id) => {
            let definition_block = instruction_id.block.index();
            if definition_block >= block_count {
                return;
            }
            let compatible = if definition_block == use_block {
                match use_instruction {
                    // 同块：定义点必须在使用指令之前；terminator 在所有指令之后。
                    Some(use_index) => instruction_id.index < use_index,
                    None => true,
                }
            } else {
                dominators.dominates[use_block][definition_block]
            };
            if !compatible {
                errors.push(IrError::DominanceViolation {
                    function: function_id,
                    block: BlockId::new(use_block as u32),
                    value: operand,
                });
            }
        }
    }
}

/// 边实参若引用的正是**目标块自身**的块参数，则不计为使用（block 参数降级为 phi
/// 时的自引用/合流惯用法）。
fn is_incoming_self_reference(function: &Function, operand: ValueId, target: BlockId) -> bool {
    match function.values.get(operand.index()) {
        Some(data) => matches!(
            &data.kind,
            ValueKind::BlockParam { block, .. } if *block == target
        ),
        None => false,
    }
}

/// 一条指令的全部 `ValueId` 操作数（callee 也是操作数）。
fn instruction_operands(instruction: &Instruction) -> Vec<ValueId> {
    match instruction {
        Instruction::Alloca(_) => Vec::new(),
        Instruction::Load { ptr } => vec![*ptr],
        Instruction::Store { value, ptr } => vec![*value, *ptr],
        Instruction::GetElementPtr { base, indices } => {
            let mut operands = Vec::with_capacity(1 + indices.len());
            operands.push(*base);
            operands.extend(indices.iter().copied());
            operands
        }
        Instruction::Binary { lhs, rhs, .. } | Instruction::Compare { lhs, rhs, .. } => {
            vec![*lhs, *rhs]
        }
        Instruction::IntToFloat(value) | Instruction::FloatToInt(value) => vec![*value],
        Instruction::Call { callee, args } => {
            let mut operands = Vec::with_capacity(1 + args.len());
            operands.push(*callee);
            operands.extend(args.iter().copied());
            operands
        }
    }
}

/// terminator 的全部 `ValueId` 操作数；`Some(target)` 表示该操作数是到 `target` 的
/// 边实参（用于 block 参数自引用过滤），`None` 表示普通值使用（条件/返回值）。
fn terminator_operands(terminator: &Terminator) -> Vec<(ValueId, Option<BlockId>)> {
    match terminator {
        Terminator::Jump { target, args } => {
            args.iter().map(|value| (*value, Some(*target))).collect()
        }
        Terminator::Branch {
            cond,
            then_bb,
            then_args,
            else_bb,
            else_args,
        } => {
            let mut operands = Vec::with_capacity(1 + then_args.len() + else_args.len());
            operands.push((*cond, None));
            operands.extend(then_args.iter().map(|value| (*value, Some(*then_bb))));
            operands.extend(else_args.iter().map(|value| (*value, Some(*else_bb))));
            operands
        }
        Terminator::Return(value) => value.iter().map(|value| (*value, None)).collect(),
    }
}
