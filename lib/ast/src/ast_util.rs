//! AST 公共工具：位置信息、标识符、作用域。

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use crate::node::{Decl, DeclKind};

/// 在 AST 中唯一标识一个节点。
pub type NodeId = usize;

/// 标识符。
pub type Ident = String;

/// 共享指针别名。
pub type P<T> = Rc<T>;

/// 源码位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Loc {
    /// 行号，从 1 开始。
    pub line: usize,
    /// 列号，从 1 开始。
    pub column: usize,
    /// 从文件开头开始的字节偏移。
    pub offset: usize,
}

impl Loc {
    pub const fn new(line: usize, column: usize, offset: usize) -> Self {
        Self {
            line,
            column,
            offset,
        }
    }
}

/// 源码区间 `[start, end)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: Loc,
    pub end: Loc,
}

impl Span {
    pub const fn new(start: Loc, end: Loc) -> Self {
        Self { start, end }
    }

    /// 合并两个区间（第一个在前）。
    pub fn join(self, other: Span) -> Span {
        Span {
            start: self.start,
            end: other.end,
        }
    }
}

/// 名称解析结果。
#[derive(Debug, Clone)]
pub enum Binding {
    Variable(P<Decl>),
    Function(P<Decl>),
}

impl Binding {
    pub fn decl(&self) -> P<Decl> {
        match self {
            Binding::Variable(decl) | Binding::Function(decl) => decl.clone(),
        }
    }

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
    pub fn insert_var(&self, name: Ident, decl: P<Decl>) {
        assert!(
            matches!(decl.kind, DeclKind::VariableDecl(_)),
            "expected a variable declaration for `{name}`"
        );
        assert!(
            !self.variables.borrow().contains_key(&name),
            "duplicate variable `{name}` in the current scope"
        );
        if self.is_global() {
            assert!(
                !self.functions.borrow().contains_key(&name),
                "duplicate top-level name `{name}`"
            );
        }
        self.variables.borrow_mut().insert(name, decl);
    }

    /// 在全局作用域声明函数。`decl` 必须是函数声明。
    pub fn insert_fn(&self, name: Ident, decl: P<Decl>) {
        assert!(
            self.is_global(),
            "function `{name}` must be declared in the global scope"
        );
        assert!(
            matches!(decl.kind, DeclKind::FunctionDecl(_)),
            "expected a function declaration for `{name}`"
        );
        assert!(
            !self.functions.borrow().contains_key(&name),
            "duplicate function `{name}`"
        );
        assert!(
            !self.variables.borrow().contains_key(&name),
            "duplicate top-level name `{name}`"
        );
        self.functions.borrow_mut().insert(name, decl);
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
    fn span_join_covers_both_spans() {
        let first = Span::new(Loc::new(1, 1, 0), Loc::new(1, 5, 4));
        let second = Span::new(Loc::new(1, 6, 5), Loc::new(1, 8, 7));
        let span = first.join(second);
        assert_eq!(span.start, Loc::new(1, 1, 0));
        assert_eq!(span.end, Loc::new(1, 8, 7));
    }

    #[test]
    fn scope_parent_is_a_weak_reference() {
        let global = P::new(Scope::new(None));
        let child = P::new(Scope::new(Some(global.clone())));
        assert!(global.is_global());
        assert!(global.parent().is_none());
        assert!(P::ptr_eq(&child.parent().unwrap(), &global));
    }
}
