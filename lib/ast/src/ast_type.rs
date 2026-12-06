//! SysY 值类型与表达式类型。
//!
//! 语言规范以国赛 SysY2022 为准：基本类型为 `int`/`float`，
//! 另外 `void` 仅可作为函数返回类型出现。数组、函数、指针等复合类型
//! 由 [`crate::context::Context`] 统一驻留（interning）。

use crate::ast_util::P;

/// 与目标架构相关的常量。当前按 32 位架构处理。
pub const WORD_SIZE: usize = 4;

/// 值类型。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ValueType {
    /// 空类型，仅用于函数返回值。
    Void,
    /// 类型检查失败时的占位类型，便于错误恢复。
    ErrType,

    /// 32 位有符号整数。
    Int,
    /// 32 位单精度浮点数。
    Float,

    /// 数组：元素类型与元素个数。
    Array(P<ValueType>, usize),
    /// 函数类型：(返回类型, 参数类型列表)。
    Func(P<ValueType>, Vec<P<ValueType>>),
    /// 指针类型。属于内部类型：用于数组形参与数组退化的表示，
    /// 不应出现在源代码声明的变量类型中。
    Pointer(P<ValueType>),
}

impl ValueType {
    pub fn is_scalar(&self) -> bool {
        matches!(self, ValueType::Int | ValueType::Float)
    }

    /// 类型在内存中占用的字节数。`Void`/`ErrType` 按 0 处理。
    pub fn ty_size(&self) -> usize {
        match self {
            ValueType::Void | ValueType::ErrType => 0,
            ValueType::Int | ValueType::Float => WORD_SIZE,
            ValueType::Array(elem_ty, len) => elem_ty.ty_size() * len,
            ValueType::Func(_, _) | ValueType::Pointer(_) => WORD_SIZE,
        }
    }
}

/// 表达式是左值还是右值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceType {
    /// 右值。
    Value,
    /// 左值。
    Reference,
}

/// 表达式类型 = 值类型 + 左值/右值属性。
pub type ExprType = (P<ValueType>, ReferenceType);

/// 编译期常量值。
///
/// 数组常量以行优先的平铺形式保存叶子元素（叶子类型只能是 `int`/`float`）。
#[derive(Debug, Clone, PartialEq)]
pub enum ConstValue {
    Int(i32),
    Float(f32),
    Array(Vec<ConstValue>),
}
