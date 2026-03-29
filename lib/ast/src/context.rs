use std::collections::{HashMap, HashSet};

use crate::ast_type::{ExprType, ValueType};
use crate::ast_util::{Ident, P, NodeId, Scope};
use crate::node::{Decl, Stmt, Expr, TranslateUnit};

struct Context {
    type_table: HashSet<P<ValueType>>, // 存储所有类型的集合，使用Rc来实现单例模式

    pub global_scope: P<Scope>, // 全局作用域
    pub top_scope: P<Scope>, // 当前解析的作用域

    ref_linked: HashMap<NodeId, P<Decl>>, // 引用链接，记录每个引用表达式对应的声明

    unit: TranslateUnit,
}

impl Context {
    pub fn new() -> Self {
        let s = P::new(Scope::new(None));
        let mut ctx = Context {
            type_table: HashSet::new(),
            global_scope: s.clone(),
            top_scope: s.clone(),
            ref_linked: HashMap::new(),
            unit: Vec::new(),
        };

        // 添加内建类型
        ctx.type_table.insert(P::new(ValueType::Void));
        ctx.type_table.insert(P::new(ValueType::Int));
        ctx.type_table.insert(P::new(ValueType::Float));
        ctx.type_table.insert(P::new(ValueType::Bool));
        ctx.type_table.insert(P::new(ValueType::ErrType));

        // TODO 添加内建函数声明

        return ctx
    }

    // 类型构造

    pub fn void_type(&mut self) -> P<ValueType> {
        self.type_table.get(&P::new(ValueType::Void)).unwrap().clone()
    }
    
    pub fn int_type(&mut self) -> P<ValueType> {
        self.type_table.get(&P::new(ValueType::Int)).unwrap().clone()
    }

    pub fn float_type(&mut self) -> P<ValueType> {
        self.type_table.get(&P::new(ValueType::Float)).unwrap().clone()
    }

    pub fn bool_type(&mut self) -> P<ValueType> {
        self.type_table.get(&P::new(ValueType::Bool)).unwrap().clone()
    }

    pub fn err_type(&mut self) -> P<ValueType> {
        self.type_table.get(&P::new(ValueType::ErrType)).unwrap().clone()
    }

    pub fn array_type(&mut self, elem_ty: P<ValueType>, len: usize) -> P<ValueType> {
        let array_ty = ValueType::Array(elem_ty, len);
        let array_ty = P::new(array_ty);
        if let Some(existing_ty) = self.type_table.get(&array_ty) {
            existing_ty.clone()
        } else {
            self.type_table.insert(array_ty.clone());
            array_ty
        }
    }

    pub fn func_type(&mut self, ret_ty: P<ValueType>, param_tys: Vec<P<ValueType>>) -> P<ValueType> {
        let func_ty = ValueType::Func(ret_ty, param_tys);
        let func_ty = P::new(func_ty);
        if let Some(existing_ty) = self.type_table.get(&func_ty) {
            existing_ty.clone()
        } else {
            self.type_table.insert(func_ty.clone());
            func_ty
        }
    }

    pub fn pointer_type(&mut self, base_ty: P<ValueType>) -> P<ValueType> {

        let pointer_ty = ValueType::Pointer(base_ty);
        let pointer_ty = P::new(pointer_ty);
        if let Some(existing_ty) = self.type_table.get(&pointer_ty) {
            existing_ty.clone()
        } else {
            self.type_table.insert(pointer_ty.clone());
            pointer_ty
        }
    }

    // 声明管理

    pub fn push_scope(&mut self) {
        let new_scope = P::new(Scope::new(Some(self.top_scope.clone())));
        self.top_scope = new_scope;
    }

    pub fn pop_scope(&mut self) {
        if let Some(parent) = self.top_scope.parent() {
            self.top_scope = parent;
        } else {
            panic!("Cannot pop global scope");
        }
    }

    pub fn current_scope(&self) -> P<Scope> {
        self.top_scope.clone()
    }

}