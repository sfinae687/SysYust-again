//! IR 类型、类型驻留表与类型的尺寸/对齐计算。
//!
//! 与 AST 的 `TypeTable` 完全独立：这里只描述 lowering 之后的机器类型
//! （`i32`/`f32`/数组/指针/函数）。尺寸与对齐规则见 `docs/ir-architecture.md`
//! 的“内存模型与内存格式”一节。

use std::collections::HashMap;
use std::fmt;

/// 驻留后的 IR 类型标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct TypeId(u32);

impl TypeId {
    /// 内建类型 `void` 的保留 ID（由 [`TypeTable::new`] 预驻留）。
    pub const VOID: TypeId = TypeId(0);
    /// 内建类型 `i32` 的保留 ID（由 [`TypeTable::new`] 预驻留）。
    pub const I32: TypeId = TypeId(1);
    /// 内建类型 `f32` 的保留 ID（由 [`TypeTable::new`] 预驻留）。
    pub const F32: TypeId = TypeId(2);

    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for TypeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

/// IR 类型。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// 空类型，仅用于函数返回值。
    Void,
    /// SysY `int`：32 位二补码。
    I32,
    /// SysY `float`：IEEE-754 binary32。
    F32,
    /// 数组：元素类型 + 元素个数（行优先、连续、无 padding）。
    Array(TypeId, usize),
    /// 指针：指向一个有尺寸类型。
    Pointer(TypeId),
    /// 函数类型：参数类型列表 + 返回类型。
    Function(Vec<TypeId>, TypeId),
}

/// IR 类型驻留表。
///
/// `TypeId` 是 `types` 的下标；`new` 会预驻留 `void`/`i32`/`f32`，
/// 因此 [`TypeId::VOID`]、[`TypeId::I32`]、[`TypeId::F32`] 总是有效。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeTable {
    types: Vec<Type>,
    intern: HashMap<Type, TypeId>,
}

impl TypeTable {
    /// 创建带内建类型（`void`/`i32`/`f32`）的表。
    pub fn new() -> Self {
        let mut table = Self::default();
        for ty in [Type::Void, Type::I32, Type::F32] {
            table.intern(ty);
        }
        table
    }

    /// 驻留一个类型，返回它的 `TypeId`。
    pub fn intern(&mut self, ty: Type) -> TypeId {
        if let Some(id) = self.intern.get(&ty) {
            return *id;
        }
        let id = TypeId::new(self.types.len() as u32);
        self.types.push(ty.clone());
        self.intern.insert(ty, id);
        id
    }

    /// 解析 `TypeId`；非法 ID 返回 `None`（verifier 用，不 panic）。
    pub fn try_get(&self, id: TypeId) -> Option<&Type> {
        self.types.get(id.index())
    }

    /// 解析 `TypeId`；调用者需保证 ID 有效。
    pub fn get(&self, id: TypeId) -> &Type {
        self.try_get(id)
            .unwrap_or_else(|| panic!("invalid TypeId {id}"))
    }

    /// 类型表大小。
    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    /// 所有类型（按驻留顺序）。
    pub fn types(&self) -> &[Type] {
        &self.types
    }

    // -- 便捷驻留 ---------------------------------------------------------

    pub fn void_type(&self) -> TypeId {
        TypeId::VOID
    }

    pub fn i32_type(&self) -> TypeId {
        TypeId::I32
    }

    pub fn f32_type(&self) -> TypeId {
        TypeId::F32
    }

    pub fn array_type(&mut self, element: TypeId, len: usize) -> TypeId {
        self.intern(Type::Array(element, len))
    }

    pub fn pointer_type(&mut self, pointee: TypeId) -> TypeId {
        self.intern(Type::Pointer(pointee))
    }

    pub fn function_type(&mut self, params: Vec<TypeId>, ret: TypeId) -> TypeId {
        self.intern(Type::Function(params, ret))
    }

    // -- 查询 -------------------------------------------------------------

    pub fn is_void(&self, id: TypeId) -> bool {
        matches!(self.try_get(id), Some(Type::Void))
    }

    pub fn is_i32(&self, id: TypeId) -> bool {
        matches!(self.try_get(id), Some(Type::I32))
    }

    pub fn is_f32(&self, id: TypeId) -> bool {
        matches!(self.try_get(id), Some(Type::F32))
    }

    pub fn is_array(&self, id: TypeId) -> bool {
        matches!(self.try_get(id), Some(Type::Array(_, _)))
    }

    pub fn is_pointer(&self, id: TypeId) -> bool {
        matches!(self.try_get(id), Some(Type::Pointer(_)))
    }

    pub fn is_function(&self, id: TypeId) -> bool {
        matches!(self.try_get(id), Some(Type::Function(_, _)))
    }

    /// 是否可以作为内存对象：`i32`、`f32` 或由它们组成的数组。
    ///
    /// 指针/void/函数不是 sized object type（见设计文档）。
    pub fn is_sized(&self, id: TypeId) -> bool {
        match self.try_get(id) {
            Some(Type::I32 | Type::F32) => true,
            Some(Type::Array(element, _)) => self.is_sized(*element),
            _ => false,
        }
    }

    /// 类型作为内存对象的字节数；不可作为对象/尺寸溢出时返回 `None`。
    pub fn size_of(&self, id: TypeId) -> Option<usize> {
        match self.try_get(id)? {
            Type::I32 | Type::F32 => Some(4),
            Type::Array(element, len) => self.size_of(*element)?.checked_mul(*len),
            Type::Void | Type::Pointer(_) | Type::Function(_, _) => None,
        }
    }

    /// 类型的自然对齐（字节）；不可作为对象时返回 `None`。
    pub fn align_of(&self, id: TypeId) -> Option<usize> {
        match self.try_get(id)? {
            Type::I32 | Type::F32 => Some(4),
            Type::Array(element, _) => self.align_of(*element),
            Type::Void | Type::Pointer(_) | Type::Function(_, _) => None,
        }
    }

    /// 数组按行优先展开后的叶子元素个数；非数组类型为 1。
    ///
    /// 溢出时饱和到 `usize::MAX`（verifier 会用 `size_of` 另行拒绝溢出对象）。
    pub fn leaf_count(&self, id: TypeId) -> usize {
        match self.try_get(id) {
            Some(Type::Array(element, len)) => self.leaf_count(*element).saturating_mul(*len),
            _ => 1,
        }
    }

    /// 数组最内层的标量元素类型；非数组返回自身。
    pub fn leaf_type(&self, id: TypeId) -> TypeId {
        let mut current = id;
        while let Some(Type::Array(element, _)) = self.try_get(current) {
            current = *element;
        }
        current
    }

    /// 数组各维长度（外层到内层）；非数组返回空列表。
    pub fn array_dims(&self, id: TypeId) -> Vec<usize> {
        let mut dims = Vec::new();
        let mut current = id;
        while let Some(Type::Array(element, len)) = self.try_get(current) {
            dims.push(*len);
            current = *element;
        }
        dims
    }

    /// 指针指向的类型；非指针返回 `None`。
    pub fn pointee(&self, id: TypeId) -> Option<TypeId> {
        match self.try_get(id) {
            Some(Type::Pointer(pointee)) => Some(*pointee),
            _ => None,
        }
    }

    /// 函数签名 `(参数类型列表, 返回类型)`；非函数返回 `None`。
    pub fn function_signature(&self, id: TypeId) -> Option<(Vec<TypeId>, TypeId)> {
        match self.try_get(id) {
            Some(Type::Function(params, ret)) => Some((params.clone(), *ret)),
            _ => None,
        }
    }

    // -- LLVM 文本 --------------------------------------------------------

    /// 类型在 LLVM 文本中的写法（opaque pointer：`*T` 打印为 `ptr`）。
    pub fn llvm_type(&self, id: TypeId) -> String {
        match self.try_get(id) {
            Some(Type::Void) => "void".to_string(),
            Some(Type::I32) => "i32".to_string(),
            Some(Type::F32) => "float".to_string(),
            Some(Type::Array(element, len)) => {
                format!("[{len} x {}]", self.llvm_type(*element))
            }
            Some(Type::Pointer(_)) => "ptr".to_string(),
            Some(Type::Function(params, ret)) => self.llvm_function_type(params, *ret),
            None => "void".to_string(),
        }
    }

    /// 函数签名的 LLVM 文本：`ret (params...)`。
    pub fn llvm_function_type(&self, params: &[TypeId], ret: TypeId) -> String {
        let params = params
            .iter()
            .map(|param| self.llvm_type(*param))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{} ({params})", self.llvm_type(ret))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TypeTable {
        TypeTable::new()
    }

    #[test]
    fn builtin_types_are_preinterned() {
        let table = table();
        assert_eq!(table.get(TypeId::VOID), &Type::Void);
        assert_eq!(table.get(TypeId::I32), &Type::I32);
        assert_eq!(table.get(TypeId::F32), &Type::F32);
        assert_eq!(table.void_type(), TypeId::VOID);
        assert_eq!(table.i32_type(), TypeId::I32);
        assert_eq!(table.f32_type(), TypeId::F32);
    }

    #[test]
    fn interning_reuses_ids() {
        let mut table = table();
        let array = table.array_type(TypeId::I32, 3);
        let same = table.array_type(TypeId::I32, 3);
        assert_eq!(array, same);
        assert_eq!(table.intern(Type::Array(TypeId::I32, 3)), array);
    }

    #[test]
    fn sizes_and_aligns_follow_the_memory_format() {
        let mut table = table();
        let row = table.array_type(TypeId::I32, 3);
        let grid = table.array_type(row, 2);
        let floats = table.array_type(TypeId::F32, 4);
        assert_eq!(table.size_of(TypeId::I32), Some(4));
        assert_eq!(table.size_of(TypeId::F32), Some(4));
        assert_eq!(table.size_of(row), Some(12));
        assert_eq!(table.align_of(row), Some(4));
        assert_eq!(table.size_of(grid), Some(24));
        assert_eq!(table.size_of(floats), Some(16));
        assert_eq!(table.leaf_count(grid), 6);
        assert_eq!(table.array_dims(grid), vec![2, 3]);
        assert_eq!(table.leaf_type(grid), TypeId::I32);
    }

    #[test]
    fn non_objects_have_no_layout() {
        let mut table = table();
        let ptr = table.pointer_type(TypeId::I32);
        let func = table.function_type(vec![TypeId::I32], TypeId::I32);
        assert!(!table.is_sized(TypeId::VOID));
        assert!(!table.is_sized(ptr));
        assert!(!table.is_sized(func));
        assert_eq!(table.size_of(TypeId::VOID), None);
        assert_eq!(table.size_of(ptr), None);
        assert_eq!(table.align_of(func), None);
        assert_eq!(table.pointee(ptr), Some(TypeId::I32));
        assert_eq!(
            table.function_signature(func),
            Some((vec![TypeId::I32], TypeId::I32))
        );
    }

    #[test]
    fn array_of_pointers_is_not_sized() {
        let mut table = table();
        let ptr = table.pointer_type(TypeId::I32);
        let array = table.array_type(ptr, 4);
        assert!(!table.is_sized(array));
        assert_eq!(table.size_of(array), None);
    }

    #[test]
    fn size_overflow_is_rejected() {
        let mut table = table();
        let huge = table.array_type(TypeId::I32, usize::MAX);
        assert_eq!(table.size_of(huge), None);
        assert!(table.is_sized(TypeId::I32));
    }

    #[test]
    fn llvm_type_text_uses_float_and_opaque_pointer() {
        let mut table = table();
        let row = table.array_type(TypeId::I32, 3);
        let grid = table.array_type(row, 2);
        let ptr = table.pointer_type(row);
        assert_eq!(table.llvm_type(TypeId::I32), "i32");
        assert_eq!(table.llvm_type(TypeId::F32), "float");
        assert_eq!(table.llvm_type(row), "[3 x i32]");
        assert_eq!(table.llvm_type(grid), "[2 x [3 x i32]]");
        assert_eq!(table.llvm_type(ptr), "ptr");
        assert_eq!(
            table.llvm_function_type(&[TypeId::I32, ptr], TypeId::I32),
            "i32 (i32, ptr)"
        );
    }

    #[test]
    fn invalid_type_ids_do_not_panic_in_queries() {
        let table = table();
        let bogus = TypeId::new(999);
        assert!(table.try_get(bogus).is_none());
        assert!(!table.is_sized(bogus));
        assert_eq!(table.size_of(bogus), None);
    }
}
