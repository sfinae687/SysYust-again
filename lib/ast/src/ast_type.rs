use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::ast_util::P;

// 与架构相关的常量

pub const WORD_SIZE: usize = 4; // 32位架构，指针和整数的大小为4字节

// 表示表达式或声明的类型，例如整数、数组、函数等
// 由上下文维护一个单例模式
// TODO 应该提供一个比较地址的接口以提高性能，但是这不影响正确性
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ValueType {
    Void,
    ErrType,

    Int,
    Float,
    Bool,

    Array(P<ValueType>, usize), // 元素类型和长度
    Func(P<ValueType>, Vec<P<ValueType>>), // 参数类型列表和返回值类型
    Pointer(P<ValueType>), // 指针类型，指向某个值类型, 内部类型，在函数传递间使用。
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReferenceType {
    Value, // RValue
    Reference, // LValue
}

pub type ExprType = (P<ValueType>, ReferenceType);

impl ValueType {
    pub fn is_scalar(&self) -> bool {
        matches!(self, ValueType::Int | ValueType::Float | ValueType::Bool)
    }

    pub fn ty_size(&self) -> usize {
        match self {
            ValueType::Void => 0,
            ValueType::ErrType => 0,
            ValueType::Int => 4,
            ValueType::Float => 4,
            ValueType::Bool => 1,
            ValueType::Array(elem_ty, len) => elem_ty.ty_size() * len,
            ValueType::Func(_, _) => WORD_SIZE, // 函数指针大小
            ValueType::Pointer(_) => WORD_SIZE, // 指针大小
        }
    }
}