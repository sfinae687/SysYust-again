//! 结构化 IR 错误。
//!
//! Builder 和 verifier 都返回 [`IrError`]（verifier 收集成 `Vec<IrError>`），
//! **不 panic**。

use std::fmt;

use crate::id::{BlockId, FunctionId, GlobalId, InstructionId, ValueId};
use crate::ty::TypeId;

/// 构造或验证 IR 时产生的结构化错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrError {
    /// `DataLayout` 非法（指针宽度/对齐/端序）。
    InvalidDataLayout { message: String },

    /// `TypeId` 无法在类型表中解析。
    UnknownType { type_id: TypeId },

    /// 类型形状非法（例如数组元素是指针、函数参数类型非法）。
    InvalidType { type_id: TypeId, message: String },

    /// 该类型不能作为内存对象。
    TypeNotSized { type_id: TypeId },

    /// V1 拒绝零尺寸的内存对象（`size_of(ty) == 0`）。
    ZeroSizedObject { type_id: TypeId },

    /// 全局命名空间（全局变量/函数/运行时声明）内名字重复。
    DuplicateName { name: String },

    /// 全局变量的定义非法。
    InvalidGlobal { global: GlobalId, message: String },

    /// 全局初始化器叶子数量与类型不符。
    GlobalInitLength {
        global: GlobalId,
        expected: usize,
        found: usize,
    },

    /// 全局初始化器第 `index` 个叶子的类型不匹配。
    GlobalInitType { global: GlobalId, index: usize },

    /// Builder：函数签名非法（尚未分配到 `FunctionId`）。
    InvalidSignature { message: String },

    /// Builder：全局对象定义非法（尚未分配到 `GlobalId`）。
    InvalidGlobalDef { message: String },

    /// Builder：基本块定义非法。
    InvalidBlockDef { message: String },

    /// Builder：值的引用/创建非法。
    InvalidValueDef { message: String },

    /// 函数定义/签名非法。
    InvalidFunction {
        function: FunctionId,
        message: String,
    },

    /// 基本块非法。
    InvalidBlock {
        function: FunctionId,
        block: BlockId,
        message: String,
    },

    /// 基本块缺少 terminator。
    BlockMissingTerminator {
        function: FunctionId,
        block: BlockId,
    },

    /// entry block 不允许有块参数。
    EntryBlockHasParams { function: FunctionId },

    /// 声明（`is_declaration`）不允许有基本块。
    DeclarationHasBlocks { function: FunctionId },

    /// 定义必须有基本块。
    DefinitionHasNoBlocks { function: FunctionId },

    /// `ValueId` 超出 `Function::values` 范围。
    InvalidValue {
        function: FunctionId,
        value: ValueId,
    },

    /// `InstructionId` 无法定位指令。
    InvalidInstructionId {
        function: FunctionId,
        id: InstructionId,
    },

    /// 值的类型与使用处期望的类型不一致。
    TypeMismatch {
        function: FunctionId,
        expected: TypeId,
        found: TypeId,
    },

    /// 指令非法（操作数类型错误、op 与类型不匹配等）。
    InvalidInstruction {
        function: FunctionId,
        message: String,
    },

    /// `alloca` 只允许出现在 entry block。
    AllocaNotInEntry {
        function: FunctionId,
        block: BlockId,
    },

    /// `getelementptr` 非法。
    InvalidGep {
        function: FunctionId,
        message: String,
    },

    /// `call` 非法。
    InvalidCall {
        function: FunctionId,
        message: String,
    },

    /// terminator 非法。
    InvalidTerminator {
        function: FunctionId,
        block: BlockId,
        message: String,
    },

    /// 块参数与跳转实参数量不一致。
    BlockArgCountMismatch {
        function: FunctionId,
        block: BlockId,
        expected: usize,
        found: usize,
    },

    /// 第 `index` 个块参数与对应跳转实参类型不一致。
    MismatchedBlockArgs {
        function: FunctionId,
        block: BlockId,
        index: usize,
        expected: TypeId,
        found: TypeId,
    },

    /// 块参数类型非法（V1 只允许 `i32`/`f32`）。
    InvalidBlockParam {
        function: FunctionId,
        block: BlockId,
        parameter: usize,
        type_id: TypeId,
    },

    /// 未知基本块 ID。
    UnknownBlock {
        function: FunctionId,
        block: BlockId,
    },

    /// `Branch.cond` 不是 `i32`。
    InvalidBranchCondition {
        function: FunctionId,
        block: BlockId,
    },

    /// `return` 与函数返回类型不匹配。
    InvalidReturn {
        function: FunctionId,
        block: BlockId,
        message: String,
    },

    /// 值的定义不支配它的使用（SSA 支配性检查）。
    DominanceViolation {
        function: FunctionId,
        block: BlockId,
        value: ValueId,
    },

    /// 不可达的基本块（只作为 verifier 的可选诊断）。
    UnreachableBlock {
        function: FunctionId,
        block: BlockId,
    },
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrError::InvalidDataLayout { message } => {
                write!(f, "invalid data layout: {message}")
            }
            IrError::UnknownType { type_id } => {
                write!(f, "unknown type {type_id}")
            }
            IrError::InvalidType { type_id, message } => {
                write!(f, "invalid type {type_id}: {message}")
            }
            IrError::TypeNotSized { type_id } => {
                write!(f, "type {type_id} is not a sized object type")
            }
            IrError::ZeroSizedObject { type_id } => {
                write!(f, "zero-sized object of type {type_id} is not allowed")
            }
            IrError::DuplicateName { name } => {
                write!(f, "duplicate global name `{name}`")
            }
            IrError::InvalidGlobal { global, message } => {
                write!(f, "invalid global {global}: {message}")
            }
            IrError::GlobalInitLength {
                global,
                expected,
                found,
            } => write!(
                f,
                "global {global} initializer has {found} leaves, expected {expected}"
            ),
            IrError::GlobalInitType { global, index } => write!(
                f,
                "global {global} initializer leaf {index} has the wrong type"
            ),
            IrError::InvalidSignature { message } => {
                write!(f, "invalid function signature: {message}")
            }
            IrError::InvalidGlobalDef { message } => {
                write!(f, "invalid global definition: {message}")
            }
            IrError::InvalidBlockDef { message } => {
                write!(f, "invalid block definition: {message}")
            }
            IrError::InvalidValueDef { message } => {
                write!(f, "invalid value definition: {message}")
            }
            IrError::InvalidFunction { function, message } => {
                write!(f, "invalid function {function}: {message}")
            }
            IrError::InvalidBlock {
                function,
                block,
                message,
            } => write!(f, "invalid block {block} in {function}: {message}"),
            IrError::BlockMissingTerminator { function, block } => {
                write!(f, "block {block} in {function} has no terminator")
            }
            IrError::EntryBlockHasParams { function } => {
                write!(f, "entry block of {function} must not have parameters")
            }
            IrError::DeclarationHasBlocks { function } => {
                write!(f, "declaration {function} must not have blocks")
            }
            IrError::DefinitionHasNoBlocks { function } => {
                write!(f, "definition {function} has no blocks")
            }
            IrError::InvalidValue { function, value } => {
                write!(f, "invalid value {value} in {function}")
            }
            IrError::InvalidInstructionId { function, id } => {
                write!(f, "invalid instruction id {id} in {function}")
            }
            IrError::TypeMismatch {
                function,
                expected,
                found,
            } => write!(
                f,
                "type mismatch in {function}: expected {expected}, found {found}"
            ),
            IrError::InvalidInstruction { function, message } => {
                write!(f, "invalid instruction in {function}: {message}")
            }
            IrError::AllocaNotInEntry { function, block } => write!(
                f,
                "alloca in block {block} of {function} is not in the entry block"
            ),
            IrError::InvalidGep { function, message } => {
                write!(f, "invalid getelementptr in {function}: {message}")
            }
            IrError::InvalidCall { function, message } => {
                write!(f, "invalid call in {function}: {message}")
            }
            IrError::InvalidTerminator {
                function,
                block,
                message,
            } => write!(f, "invalid terminator in {block} of {function}: {message}"),
            IrError::BlockArgCountMismatch {
                function,
                block,
                expected,
                found,
            } => write!(
                f,
                "block {block} of {function} expects {expected} arguments, got {found}"
            ),
            IrError::MismatchedBlockArgs {
                function,
                block,
                index,
                expected,
                found,
            } => write!(
                f,
                "block {block} of {function} argument {index}: expected {expected}, found {found}"
            ),
            IrError::InvalidBlockParam {
                function,
                block,
                parameter,
                type_id,
            } => write!(
                f,
                "block {block} of {function} parameter {parameter} has invalid type {type_id}"
            ),
            IrError::UnknownBlock { function, block } => {
                write!(f, "unknown block {block} in {function}")
            }
            IrError::InvalidBranchCondition { function, block } => {
                write!(f, "branch condition in {block} of {function} is not i32")
            }
            IrError::InvalidReturn {
                function,
                block,
                message,
            } => write!(f, "invalid return in {block} of {function}: {message}"),
            IrError::DominanceViolation {
                function,
                block,
                value,
            } => write!(
                f,
                "value {value} does not dominate its use in {block} of {function}"
            ),
            IrError::UnreachableBlock { function, block } => {
                write!(f, "block {block} in {function} is unreachable from entry")
            }
        }
    }
}

impl std::error::Error for IrError {}

/// 便捷别名：Builder 返回的错误。
pub type BuildResult<T> = Result<T, IrError>;
