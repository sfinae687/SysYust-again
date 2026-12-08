//! 主 IR 的数据模型：DataLayout、模块/全局/函数/基本块、SSA 值与指令。
//!
//! 这里只放纯数据结构和只读的查询/校验辅助；构造由 [`crate::builder`] 负责，
//! 全量验证由 [`crate::verify`] 负责，LLVM 文本输出由 [`crate::dump`] 负责。

use crate::error::IrError;
use crate::id::{BlockId, FunctionId, GlobalId, InstructionId, ValueId};
use crate::ty::{Type, TypeId, TypeTable};

/// 目标数据布局。
///
/// V1 固定 RV64 / LP64D；`rv32()` 只保留给单元测试。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataLayout {
    pointer_bytes: u32,
    stack_align: u32,
    little_endian: bool,
}

impl DataLayout {
    pub const fn new(pointer_bytes: u32, stack_align: u32, little_endian: bool) -> Self {
        Self {
            pointer_bytes,
            stack_align,
            little_endian,
        }
    }

    /// V1 的交付目标：RV64GC / LP64D。
    pub const fn rv64() -> Self {
        Self::new(8, 16, true)
    }

    /// 仅用于单元测试/未来 RV32 目标，不是 V1 的交付 ABI。
    pub const fn rv32() -> Self {
        Self::new(4, 16, true)
    }

    pub const fn pointer_bytes(self) -> u32 {
        self.pointer_bytes
    }

    pub const fn pointer_align(self) -> u32 {
        self.pointer_bytes
    }

    pub const fn stack_align(self) -> u32 {
        self.stack_align
    }

    pub const fn little_endian(self) -> bool {
        self.little_endian
    }

    /// dump 头部使用的 canonical RISC-V datalayout 字符串。
    pub const fn datalayout_string(self) -> &'static str {
        match (self.pointer_bytes, self.little_endian) {
            (4, true) => "e-m:e-p:32:32-i64:64-n32-S128",
            (8, true) => "e-m:e-p:64:64-i64:64-i128:128-n32:64-S128",
            // V1 只允许小端；非法组合由 verifier 拒绝。
            _ => "e-m:e-p:32:32-i64:64-n32-S128",
        }
    }

    /// 检查布局参数是否合法（V1：指针 4/8 字节、栈 16 字节对齐、小端）。
    pub fn validate(self) -> Result<(), IrError> {
        if !matches!(self.pointer_bytes, 4 | 8) || !self.pointer_bytes.is_power_of_two() {
            return Err(IrError::InvalidDataLayout {
                message: format!("invalid pointer width {}", self.pointer_bytes),
            });
        }
        if self.stack_align != 16 || !self.stack_align.is_power_of_two() {
            return Err(IrError::InvalidDataLayout {
                message: format!("invalid stack alignment {}", self.stack_align),
            });
        }
        if !self.little_endian {
            return Err(IrError::InvalidDataLayout {
                message: "only little-endian targets are supported in V1".to_string(),
            });
        }
        Ok(())
    }
}

impl Default for DataLayout {
    fn default() -> Self {
        Self::rv64()
    }
}

/// 标量常量（叶子）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Constant {
    /// `i32` 二补码。
    Int(i32),
    /// IEEE-754 binary32。
    Float(f32),
}

impl Constant {
    /// 常量对应的 IR 类型。
    pub fn ty(self) -> TypeId {
        match self {
            Constant::Int(_) => TypeId::I32,
            Constant::Float(_) => TypeId::F32,
        }
    }

    /// 是否为零（用于 `zeroinitializer` 规范化；`-0.0` 不算全零字节）。
    pub fn is_zero(self) -> bool {
        match self {
            Constant::Int(value) => value == 0,
            Constant::Float(value) => value.to_bits() == 0,
        }
    }
}

/// 全局对象的初始化器。
#[derive(Clone, Debug, PartialEq)]
pub enum GlobalInit {
    /// `zeroinitializer`：`size_of(ty)` 字节全部为 0。
    Zero,
    /// 行优先平铺的叶子常量；长度必须等于 `leaf_count(ty)`。
    Leaves(Vec<Constant>),
}

impl GlobalInit {
    pub fn leaves(&self) -> Option<&[Constant]> {
        match self {
            GlobalInit::Zero => None,
            GlobalInit::Leaves(leaves) => Some(leaves),
        }
    }

    /// 初始化器是否等价于全零（用于 dump 规范化）。
    pub fn is_zero(&self, leaf_count: usize) -> bool {
        match self {
            GlobalInit::Zero => true,
            GlobalInit::Leaves(leaves) => {
                leaves.len() == leaf_count && leaves.iter().all(|leaf| leaf.is_zero())
            }
        }
    }
}

/// 全局对象。
#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub name: String,
    pub ty: TypeId,
    pub init: GlobalInit,
    pub is_const: bool,
}

/// 函数签名：参数类型列表 + 返回类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub ret: TypeId,
}

impl FunctionType {
    pub fn new(params: Vec<TypeId>, ret: TypeId) -> Self {
        Self { params, ret }
    }
}

/// 一个 SSA 值：类型 + 定义方式。
#[derive(Clone, Debug, PartialEq)]
pub struct ValueData {
    pub ty: TypeId,
    pub kind: ValueKind,
}

/// SSA 值的定义方式。
#[derive(Clone, Debug, PartialEq)]
pub enum ValueKind {
    /// 标量常量；类型由变体决定。
    Constant(Constant),
    /// 全局对象的地址；类型 = `*Global.ty`。
    Global(GlobalId),
    /// 被调用函数的值；类型 = 函数签名。
    Function(FunctionId),
    /// 函数形参；`u32` 是它在 `Function::params` 中的序号。
    FunctionParam(u32),
    /// 块参数；定位 `BasicBlock::params[index]`。
    BlockParam { block: BlockId, index: u32 },
    /// 指令结果。
    Instruction(InstructionId),
}

/// 二元运算。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl BinaryOp {
    /// `f32` 支持哪些运算（`%` 只对整数有效）。
    pub fn supports_float(self) -> bool {
        !matches!(self, BinaryOp::Rem)
    }

    /// LLVM 指令助记符（整数/浮点两套）。
    pub fn llvm_text(self, is_float: bool) -> &'static str {
        match (self, is_float) {
            (BinaryOp::Add, false) => "add",
            (BinaryOp::Sub, false) => "sub",
            (BinaryOp::Mul, false) => "mul",
            (BinaryOp::Div, false) => "sdiv",
            (BinaryOp::Rem, false) => "srem",
            (BinaryOp::Add, true) => "fadd",
            (BinaryOp::Sub, true) => "fsub",
            (BinaryOp::Mul, true) => "fmul",
            (BinaryOp::Div, true) => "fdiv",
            (BinaryOp::Rem, true) => "srem", // 非法组合，verifier/builder 会拒绝
        }
    }
}

/// 比较谓词。整数用有符号比较，浮点用 ordered 比较。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pred {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

impl Pred {
    /// LLVM `icmp` 谓词文本。
    pub fn llvm_int_text(self) -> &'static str {
        match self {
            Pred::Eq => "eq",
            Pred::Ne => "ne",
            Pred::Lt => "slt",
            Pred::Gt => "sgt",
            Pred::Le => "sle",
            Pred::Ge => "sge",
        }
    }

    /// LLVM `fcmp` 谓词文本（ordered：NaN 比较为 false）。
    pub fn llvm_float_text(self) -> &'static str {
        match self {
            Pred::Eq => "oeq",
            Pred::Ne => "one",
            Pred::Lt => "olt",
            Pred::Gt => "ogt",
            Pred::Le => "ole",
            Pred::Ge => "oge",
        }
    }
}

/// 指令（不含 terminator）。
#[derive(Clone, Debug, PartialEq)]
pub enum Instruction {
    /// 在栈帧中分配 `ty` 类型对象，结果类型 `*ty`。
    Alloca(TypeId),
    /// 读标量：`ptr: *T`，结果类型 `T`。
    Load {
        ptr: ValueId,
    },
    /// 写标量：`value: T`，`ptr: *T`。
    Store {
        value: ValueId,
        ptr: ValueId,
    },
    /// 类型化地址计算。
    GetElementPtr {
        base: ValueId,
        indices: Vec<ValueId>,
    },
    Binary {
        op: BinaryOp,
        lhs: ValueId,
        rhs: ValueId,
    },
    Compare {
        pred: Pred,
        lhs: ValueId,
        rhs: ValueId,
    },
    IntToFloat(ValueId),
    FloatToInt(ValueId),
    Call {
        callee: ValueId,
        args: Vec<ValueId>,
    },
}

/// 一条 CFG 边：目标块 + 传给目标块参数的实参。
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub target: BlockId,
    pub args: Vec<ValueId>,
}

/// 终结指令。
#[derive(Clone, Debug, PartialEq)]
pub enum Terminator {
    Jump {
        target: BlockId,
        args: Vec<ValueId>,
    },
    Branch {
        cond: ValueId,
        then_bb: BlockId,
        then_args: Vec<ValueId>,
        else_bb: BlockId,
        else_args: Vec<ValueId>,
    },
    Return(Option<ValueId>),
}

impl Terminator {
    /// 该 terminator 的所有出边（`Jump` 1 条、`Branch` 2 条、`Return` 0 条）。
    pub fn edges(&self) -> Vec<Edge> {
        match self {
            Terminator::Jump { target, args } => vec![Edge {
                target: *target,
                args: args.clone(),
            }],
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } => vec![
                Edge {
                    target: *then_bb,
                    args: then_args.clone(),
                },
                Edge {
                    target: *else_bb,
                    args: else_args.clone(),
                },
            ],
            Terminator::Return(_) => Vec::new(),
        }
    }
}

/// 基本块。
#[derive(Clone, Debug, PartialEq)]
pub struct BasicBlock {
    pub name: String,
    /// 块参数；类型从 `Function::values` 取。
    pub params: Vec<ValueId>,
    pub instructions: Vec<Instruction>,
    /// 构造期可为 `None`；verifier 要求定义中的每个块最终都有 terminator。
    pub terminator: Option<Terminator>,
}

impl BasicBlock {
    /// 是否已经设置 terminator。
    pub fn is_terminated(&self) -> bool {
        self.terminator.is_some()
    }
}

/// 函数。
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub signature: FunctionType,
    /// 函数形参的 SSA 值；与 `values` 中的 `FunctionParam(i)` 一一对应。
    pub params: Vec<ValueId>,
    /// `true`：只有声明（`blocks` 必须为空，dump 为 `declare`）；
    /// `false`：有函数体（必须有 entry block）。
    pub is_declaration: bool,
    pub blocks: Vec<BasicBlock>,
    /// 函数级 SSA 值 arena。
    pub values: Vec<ValueData>,
}

impl Function {
    /// entry block（非空时）。
    pub fn entry_block(&self) -> Option<BlockId> {
        (!self.blocks.is_empty()).then(|| BlockId::new(0))
    }

    /// 第 `block` 个块（非空时）。
    pub fn block(&self, block: BlockId) -> Option<&BasicBlock> {
        self.blocks.get(block.index())
    }

    /// 形参类型列表（来自签名）。
    pub fn param_types(&self) -> &[TypeId] {
        &self.signature.params
    }
}

/// 模块：类型表 + 全局对象 + 函数，以及目标数据布局。
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub data_layout: DataLayout,
    pub types: TypeTable,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
}

impl Module {
    /// 创建空模块（默认 `DataLayout::rv64()`）。
    pub fn new(data_layout: DataLayout) -> Self {
        Self {
            data_layout,
            types: TypeTable::new(),
            globals: Vec::new(),
            functions: Vec::new(),
        }
    }

    /// 创建 RV64/LP64D 空模块。
    pub fn rv64() -> Self {
        Self::new(DataLayout::rv64())
    }

    // -- 实体访问 ---------------------------------------------------------

    pub fn global(&self, global: GlobalId) -> Option<&Global> {
        self.globals.get(global.index())
    }

    pub fn function(&self, function: FunctionId) -> Option<&Function> {
        self.functions.get(function.index())
    }

    pub fn block(&self, function: FunctionId, block: BlockId) -> Result<&BasicBlock, IrError> {
        let function_ref = self.function_ref(function)?;
        function_ref
            .block(block)
            .ok_or(IrError::UnknownBlock { function, block })
    }

    /// 便捷方法：`TypeTable::size_of`。
    pub fn size_of(&self, ty: TypeId) -> Option<usize> {
        self.types.size_of(ty)
    }

    /// 便捷方法：`TypeTable::align_of`。
    pub fn align_of(&self, ty: TypeId) -> Option<usize> {
        self.types.align_of(ty)
    }

    /// 解析 SSA 值；`ValueId` 非法时返回结构化错误。
    pub fn value_data(&self, function: FunctionId, value: ValueId) -> Result<&ValueData, IrError> {
        let function_ref = self.function_ref(function)?;
        function_ref
            .values
            .get(value.index())
            .ok_or(IrError::InvalidValue { function, value })
    }

    /// 解析 SSA 值的类型。
    pub fn type_of(&self, function: FunctionId, value: ValueId) -> Result<TypeId, IrError> {
        Ok(self.value_data(function, value)?.ty)
    }

    /// 通过 `InstructionId` 定位指令。
    pub fn instruction(
        &self,
        function: FunctionId,
        id: InstructionId,
    ) -> Result<&Instruction, IrError> {
        let block = self.block(function, id.block)?;
        block
            .instructions
            .get(id.index as usize)
            .ok_or(IrError::InvalidInstructionId { function, id })
    }

    /// 找到定义某个指令结果的值。
    pub fn value_for_instruction(
        &self,
        function: FunctionId,
        id: InstructionId,
    ) -> Option<ValueId> {
        let function_ref = self.function(function)?;
        function_ref
            .values
            .iter()
            .position(|value| value.kind == ValueKind::Instruction(id))
            .map(|index| ValueId::new(index as u32))
    }

    /// 函数 `block` 的所有出边。
    pub fn edges(&self, function: FunctionId, block: BlockId) -> Vec<Edge> {
        self.block(function, block)
            .ok()
            .and_then(|block| block.terminator.as_ref())
            .map(Terminator::edges)
            .unwrap_or_default()
    }

    fn function_ref(&self, function: FunctionId) -> Result<&Function, IrError> {
        self.function(function)
            .ok_or_else(|| IrError::InvalidFunction {
                function,
                message: "unknown function id".to_string(),
            })
    }

    // -- 类型/值检查辅助 --------------------------------------------------

    /// 是否是标量 (`i32`/`f32`)。
    pub fn is_scalar(&self, ty: TypeId) -> bool {
        self.types.is_i32(ty) || self.types.is_f32(ty)
    }

    fn check_scalar(&self, function: FunctionId, value: ValueId) -> Result<TypeId, IrError> {
        let ty = self.type_of(function, value)?;
        if !self.is_scalar(ty) {
            return Err(IrError::InvalidInstruction {
                function,
                message: format!("operand {value} has non-scalar type {ty}"),
            });
        }
        Ok(ty)
    }

    fn check_value_type(
        &self,
        function: FunctionId,
        value: ValueId,
        expected: TypeId,
    ) -> Result<(), IrError> {
        let found = self.type_of(function, value)?;
        if found == expected {
            Ok(())
        } else {
            Err(IrError::TypeMismatch {
                function,
                expected,
                found,
            })
        }
    }

    fn check_pointer_to_scalar(
        &self,
        function: FunctionId,
        pointer: ValueId,
    ) -> Result<TypeId, IrError> {
        let pointer_ty = self.type_of(function, pointer)?;
        let Some(pointee) = self.types.pointee(pointer_ty) else {
            return Err(IrError::InvalidInstruction {
                function,
                message: format!("value {pointer} is not a pointer"),
            });
        };
        if !self.is_scalar(pointee) {
            return Err(IrError::InvalidInstruction {
                function,
                message: format!(
                    "pointer {pointer} points to non-scalar type {pointee}; \
                     V1 only loads/stores i32/f32"
                ),
            });
        }
        Ok(pointee)
    }

    /// 推导并检查一条非 terminator 指令；返回结果类型（`None` 表示无结果）。
    ///
    /// 这个函数是 builder 和 verifier 共用的指令语义检查入口。
    pub fn instruction_result_type(
        &self,
        function: FunctionId,
        inst: &Instruction,
    ) -> Result<Option<Type>, IrError> {
        match inst {
            Instruction::Alloca(ty) => {
                if !self.types.is_sized(*ty) {
                    return Err(IrError::TypeNotSized { type_id: *ty });
                }
                if self.size_of(*ty) == Some(0) {
                    return Err(IrError::ZeroSizedObject { type_id: *ty });
                }
                Ok(Some(Type::Pointer(*ty)))
            }
            Instruction::Load { ptr } => {
                let pointee = self.check_pointer_to_scalar(function, *ptr)?;
                Ok(Some(self.types.get(pointee).clone()))
            }
            Instruction::Store { value, ptr } => {
                let pointee = self.check_pointer_to_scalar(function, *ptr)?;
                self.check_value_type(function, *value, pointee)?;
                Ok(None)
            }
            Instruction::GetElementPtr { base, indices } => {
                let base_ty = self.type_of(function, *base)?;
                let Some(mut current) = self.types.pointee(base_ty) else {
                    return Err(IrError::InvalidGep {
                        function,
                        message: format!("base {base} is not a pointer"),
                    });
                };
                if !self.types.is_sized(current) {
                    return Err(IrError::InvalidGep {
                        function,
                        message: format!("base {base} points to non-sized type {current}"),
                    });
                }
                if indices.is_empty() {
                    return Err(IrError::InvalidGep {
                        function,
                        message: "getelementptr needs at least one index".to_string(),
                    });
                }
                for (position, index) in indices.iter().enumerate() {
                    self.check_value_type(function, *index, TypeId::I32)?;
                    if position == 0 {
                        // 第一个索引是“指针索引”，不改变 current 类型。
                        continue;
                    }
                    match self.types.try_get(current) {
                        Some(Type::Array(element, _)) => current = *element,
                        _ => {
                            return Err(IrError::InvalidGep {
                                function,
                                message: format!(
                                    "index {position} steps into non-array type {current}"
                                ),
                            });
                        }
                    }
                }
                Ok(Some(Type::Pointer(current)))
            }
            Instruction::Binary { op, lhs, rhs } => {
                let lhs_ty = self.check_scalar(function, *lhs)?;
                let rhs_ty = self.check_scalar(function, *rhs)?;
                if lhs_ty != rhs_ty {
                    return Err(IrError::TypeMismatch {
                        function,
                        expected: lhs_ty,
                        found: rhs_ty,
                    });
                }
                if self.types.is_f32(lhs_ty) && !op.supports_float() {
                    return Err(IrError::InvalidInstruction {
                        function,
                        message: format!("{op:?} is not supported for f32"),
                    });
                }
                Ok(Some(self.types.get(lhs_ty).clone()))
            }
            Instruction::Compare { lhs, rhs, .. } => {
                let lhs_ty = self.check_scalar(function, *lhs)?;
                let rhs_ty = self.check_scalar(function, *rhs)?;
                if lhs_ty != rhs_ty {
                    return Err(IrError::TypeMismatch {
                        function,
                        expected: lhs_ty,
                        found: rhs_ty,
                    });
                }
                Ok(Some(Type::I32))
            }
            Instruction::IntToFloat(value) => {
                self.check_value_type(function, *value, TypeId::I32)?;
                Ok(Some(Type::F32))
            }
            Instruction::FloatToInt(value) => {
                self.check_value_type(function, *value, TypeId::F32)?;
                Ok(Some(Type::I32))
            }
            Instruction::Call { callee, args } => {
                let callee_ty = self.type_of(function, *callee)?;
                let Some((params, ret)) = self.types.function_signature(callee_ty) else {
                    return Err(IrError::InvalidCall {
                        function,
                        message: format!("callee {callee} is not a function value"),
                    });
                };
                if params.len() != args.len() {
                    return Err(IrError::InvalidCall {
                        function,
                        message: format!(
                            "callee expects {} arguments, got {}",
                            params.len(),
                            args.len()
                        ),
                    });
                }
                for (position, (arg, param_ty)) in args.iter().zip(params.iter()).enumerate() {
                    if let Err(error) = self.check_value_type(function, *arg, *param_ty) {
                        return Err(IrError::InvalidCall {
                            function,
                            message: format!("argument {position}: {error}"),
                        });
                    }
                }
                if self.types.is_void(ret) {
                    Ok(None)
                } else {
                    Ok(Some(self.types.get(ret).clone()))
                }
            }
        }
    }

    /// 检查 terminator：目标块、实参类型、分支条件、返回类型。
    pub fn check_terminator(
        &self,
        function: FunctionId,
        block: BlockId,
        term: &Terminator,
    ) -> Result<(), IrError> {
        let function_ref = self.function_ref(function)?;
        match term {
            Terminator::Jump { target, args } => self.check_block_args(function, *target, args),
            Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
            } => {
                self.check_value_type(function, *cond, TypeId::I32)
                    .map_err(|_| IrError::InvalidBranchCondition { function, block })?;
                self.check_block_args(function, *then_bb, then_args)?;
                self.check_block_args(function, *else_bb, else_args)
            }
            Terminator::Return(value) => {
                let ret = function_ref.signature.ret;
                match (self.types.is_void(ret), value) {
                    (true, None) => Ok(()),
                    (true, Some(_)) => Err(IrError::InvalidReturn {
                        function,
                        block,
                        message: "void function must not return a value".to_string(),
                    }),
                    (false, None) => Err(IrError::InvalidReturn {
                        function,
                        block,
                        message: "non-void function must return a value".to_string(),
                    }),
                    (false, Some(value)) => {
                        self.check_value_type(function, *value, ret)
                            .map_err(|error| IrError::InvalidReturn {
                                function,
                                block,
                                message: error.to_string(),
                            })
                    }
                }
            }
        }
    }

    fn check_block_args(
        &self,
        function: FunctionId,
        target: BlockId,
        args: &[ValueId],
    ) -> Result<(), IrError> {
        let target_block = self.block(function, target)?;
        if target_block.params.len() != args.len() {
            return Err(IrError::BlockArgCountMismatch {
                function,
                block: target,
                expected: target_block.params.len(),
                found: args.len(),
            });
        }
        for (index, (param, arg)) in target_block.params.iter().zip(args).enumerate() {
            let expected = self.type_of(function, *param)?;
            let found = self.type_of(function, *arg)?;
            if expected != found {
                return Err(IrError::MismatchedBlockArgs {
                    function,
                    block: target,
                    index,
                    expected,
                    found,
                });
            }
        }
        Ok(())
    }
}
