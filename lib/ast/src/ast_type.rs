//! SysY 值类型与编译期常量值。
//!
//! 类型由 [`TypeTable`] 驻留，AST 中只保存 [`TypeId`]（`Copy`），避免在节点里
//! 层层嵌套 `Rc<ValueType>`，也让类型比较退化为整数比较。

use std::collections::HashMap;
use std::fmt;

/// 与目标架构相关的常量。当前按 32 位架构处理。
pub const WORD_SIZE: usize = 4;

/// 驻留后的类型标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct TypeId(u32);

impl TypeId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for TypeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

/// 值类型。复合类型内部也使用 `TypeId` 引用子类型。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ValueType {
    /// 空类型，仅用于函数返回值。
    Void,
    /// 类型检查失败时的占位类型。
    ErrType,

    /// 32 位有符号整数。
    Int,
    /// 32 位单精度浮点数。
    Float,

    /// 数组：元素类型与元素个数。
    Array(TypeId, usize),
    /// 函数类型：(返回类型, 参数类型列表)。
    Func(TypeId, Vec<TypeId>),
    /// 指针类型。属于内部类型：用于数组形参与数组退化的表示。
    Pointer(TypeId),
}

/// 类型驻留表。
///
/// 所有 `ValueType` 都通过 [`TypeTable::intern`] 复用；AST 里保存 `TypeId`。
#[derive(Debug, Default, Clone)]
pub struct TypeTable {
    types: Vec<ValueType>,
    intern: HashMap<ValueType, TypeId>,
}

impl TypeTable {
    /// 创建带内建类型（void/err/int/float）的表。
    pub fn new() -> Self {
        let mut table = Self::default();
        for ty in [
            ValueType::Void,
            ValueType::ErrType,
            ValueType::Int,
            ValueType::Float,
        ] {
            table.intern(ty);
        }
        table
    }

    /// 驻留一个类型，返回其 `TypeId`。
    pub fn intern(&mut self, ty: ValueType) -> TypeId {
        if let Some(id) = self.intern.get(&ty) {
            return *id;
        }
        let id = TypeId::new(self.types.len() as u32);
        self.types.push(ty.clone());
        self.intern.insert(ty, id);
        id
    }

    pub fn get(&self, id: TypeId) -> &ValueType {
        &self.types[id.raw() as usize]
    }

    pub fn is_scalar(&self, id: TypeId) -> bool {
        matches!(self.get(id), ValueType::Int | ValueType::Float)
    }

    pub fn is_array(&self, id: TypeId) -> bool {
        matches!(self.get(id), ValueType::Array(_, _))
    }

    pub fn is_void(&self, id: TypeId) -> bool {
        matches!(self.get(id), ValueType::Void)
    }

    /// 数组类型按行优先展开后的叶子元素个数；非数组类型为 1。
    pub fn leaf_count(&self, id: TypeId) -> usize {
        match self.get(id) {
            ValueType::Array(element, length) => self.leaf_count(*element) * length,
            _ => 1,
        }
    }

    /// 数组类型最内层的标量元素类型；非数组类型返回自身。
    pub fn leaf_type(&self, id: TypeId) -> TypeId {
        match self.get(id) {
            ValueType::Array(element, _) => self.leaf_type(*element),
            _ => id,
        }
    }

    /// 数组各维长度（外层到内层）；非数组返回空列表。
    pub fn array_dims(&self, id: TypeId) -> Vec<usize> {
        let mut dims = Vec::new();
        let mut current = id;
        while let ValueType::Array(element, length) = self.get(current) {
            dims.push(*length);
            current = *element;
        }
        dims
    }

    /// 函数签名：`(返回类型, 参数类型列表)`；非函数类型返回 `None`。
    pub fn function_signature(&self, id: TypeId) -> Option<(TypeId, Vec<TypeId>)> {
        match self.get(id) {
            ValueType::Func(return_type, params) => Some((*return_type, params.clone())),
            _ => None,
        }
    }

    pub fn function_return_type(&self, id: TypeId) -> Option<TypeId> {
        self.function_signature(id)
            .map(|(return_type, _)| return_type)
    }

    /// 类型在内存中占用的字节数。`Void`/`ErrType` 按 0 处理。
    pub fn ty_size(&self, id: TypeId) -> usize {
        match self.get(id) {
            ValueType::Void | ValueType::ErrType => 0,
            ValueType::Int | ValueType::Float => WORD_SIZE,
            ValueType::Array(element, length) => self.ty_size(*element) * length,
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

/// 表达式类型 = 类型 ID + 左值/右值属性。
pub type ExprType = (TypeId, ReferenceType);

/// 编译期常量值。
///
/// 数组常量以行优先的平铺形式保存叶子元素（叶子类型只能是 `int`/`float`）。
#[derive(Debug, Clone, PartialEq)]
pub enum ConstValue {
    Int(i32),
    Float(f32),
    Array(Vec<ConstValue>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_reuses_type_ids() {
        let mut table = TypeTable::new();
        let int = table.intern(ValueType::Int);
        let int_again = table.intern(ValueType::Int);
        assert_eq!(int, int_again);

        let array = table.intern(ValueType::Array(int, 3));
        let array_again = table.intern(ValueType::Array(int, 3));
        assert_eq!(array, array_again);
        assert_eq!(table.leaf_count(array), 3);
        assert_eq!(table.leaf_type(array), int);
        assert_eq!(table.ty_size(array), 12);
    }

    #[test]
    fn function_signature_is_readable_from_the_table() {
        let mut table = TypeTable::new();
        let int = table.intern(ValueType::Int);
        let function = table.intern(ValueType::Func(int, vec![int, int]));
        assert_eq!(table.function_return_type(function), Some(int));
        assert_eq!(
            table.function_signature(function),
            Some((int, vec![int, int]))
        );
    }
}
