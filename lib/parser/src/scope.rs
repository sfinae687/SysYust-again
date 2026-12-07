//! 解析期作用域与名称绑定。
//!
//! 这些结构只服务于"解析时建符号表"的融合方案，解析结束后不会出现在 AST 里。

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use sysyust_ast::ast_util::{Ident, P};
use sysyust_ast::node::{Decl, DeclKind};

/// 名称解析结果。
#[derive(Debug, Clone)]
pub enum Binding {
    Variable(P<Decl>),
    Function(P<Decl>),
}

impl Binding {
    #[cfg(test)]
    pub fn decl(&self) -> P<Decl> {
        match self {
            Binding::Variable(decl) | Binding::Function(decl) => decl.clone(),
        }
    }

    #[cfg(test)]
    pub fn is_variable(&self) -> bool {
        matches!(self, Binding::Variable(_))
    }
}

/// 作用域。
///
/// - 父作用域使用 `Weak` 保存，避免 `Scope -> Decl -> Function/Block -> Scope`
///   形成 `Rc` 环造成内存泄漏；
/// - 内部用 `RefCell` 提供可变性，便于解析阶段在持有 `P<Scope>` 时插入声明。
///
/// 名称规则（SysY 规范）：
/// - 同一作用域内不允许同名变量（含常量）；
/// - 顶层作用域内变量/常量与函数共享名字空间，不允许同名；
/// - 局部变量可以遮蔽外层变量，也允许与函数同名（调用时以变量为准）。
pub struct Scope {
    parent: Option<Weak<Scope>>,
    variables: RefCell<HashMap<Ident, P<Decl>>>,
    functions: RefCell<HashMap<Ident, P<Decl>>>,
}

impl fmt::Debug for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scope")
            .field("global", &self.is_global())
            .field(
                "variables",
                &self.variables.borrow().keys().collect::<Vec<_>>(),
            )
            .field(
                "functions",
                &self.functions.borrow().keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Scope {
    pub fn new(parent: Option<P<Scope>>) -> Self {
        Scope {
            parent: parent.map(|parent| Rc::downgrade(&parent)),
            variables: RefCell::new(HashMap::new()),
            functions: RefCell::new(HashMap::new()),
        }
    }

    pub fn parent(&self) -> Option<P<Scope>> {
        self.parent.as_ref().and_then(Weak::upgrade)
    }

    pub fn is_global(&self) -> bool {
        self.parent.is_none()
    }

    /// 在当前作用域声明变量（或常量）。`decl` 必须是变量声明。
    pub fn insert_var(&self, name: Ident, decl: P<Decl>) -> Result<(), String> {
        if !matches!(decl.kind, DeclKind::VariableDecl(_)) {
            return Err(format!("expected a variable declaration for `{name}`"));
        }
        if self.variables.borrow().contains_key(&name) {
            return Err(format!("duplicate variable `{name}` in the current scope"));
        }
        if self.is_global() && self.functions.borrow().contains_key(&name) {
            return Err(format!("duplicate top-level name `{name}`"));
        }
        self.variables.borrow_mut().insert(name, decl);
        Ok(())
    }

    /// 在全局作用域声明函数。`decl` 必须是函数声明。
    pub fn insert_fn(&self, name: Ident, decl: P<Decl>) -> Result<(), String> {
        if !self.is_global() {
            return Err(format!(
                "function `{name}` must be declared in the global scope"
            ));
        }
        if !matches!(decl.kind, DeclKind::FunctionDecl(_)) {
            return Err(format!("expected a function declaration for `{name}`"));
        }
        if self.functions.borrow().contains_key(&name) {
            return Err(format!("duplicate function `{name}`"));
        }
        if self.variables.borrow().contains_key(&name) {
            return Err(format!("duplicate top-level name `{name}`"));
        }
        self.functions.borrow_mut().insert(name, decl);
        Ok(())
    }

    /// 从当前作用域开始向上查找名称。
    ///
    /// 变量与函数分开存放；在同一层作用域内变量优先，
    /// 因此局部变量会遮蔽同名的全局函数。
    pub fn lookup(&self, name: &Ident) -> Option<Binding> {
        if let Some(decl) = self.variables.borrow().get(name).cloned() {
            return Some(Binding::Variable(decl));
        }
        if let Some(decl) = self.functions.borrow().get(name).cloned() {
            return Some(Binding::Function(decl));
        }
        self.parent().and_then(|parent| parent.lookup(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_parent_is_a_weak_reference() {
        let global = P::new(Scope::new(None));
        let child = P::new(Scope::new(Some(global.clone())));
        assert!(global.is_global());
        assert!(global.parent().is_none());
        assert!(P::ptr_eq(&child.parent().unwrap(), &global));
    }
}
