use std::rc::Rc;
use std::collections::HashMap;

use crate::node::{Decl, DeclKind};

// 用于在树中唯一标识节点
pub type NodeId = usize;

// 标识符类型
pub type Ident = String;

pub struct Loc {
    line: usize,
    column: usize,
    offset: usize,
}

pub struct Span {
    start: Loc,
    end: Loc,
}

pub type P<T> = Rc<T>;

pub struct Scope {
    parent: Option<P<Scope>>,
    variables: HashMap<Ident, P<Decl>>,
    functions: HashMap<Ident, P<Decl>>,
}

impl Scope {
    pub fn new(parent: Option<P<Scope>>) -> Self {
        Scope {
            parent,
            variables: HashMap::new(),
            functions: HashMap::new(),
        }
    }

    pub fn parent(&self) -> Option<P<Scope>> {
        self.parent.clone()
    }

    pub fn insert_var(&mut self, name: Ident, decl: P<Decl>) {
        self.name_check(&name);
        if let DeclKind::VariableDecl(_) = decl.kind {
            self.variables.insert(name, decl);
        } else {
            panic!("Expected a variable declaration for '{}'", name);
        }
    }

    pub fn insert_fn(&mut self, name: Ident, decl: P<Decl>) {
        self.name_check(&name);
        if let DeclKind::FunctionDecl(_) = decl.kind {
            self.functions.insert(name, decl);
        } else {
            panic!("Expected a function declaration for '{}'", name);
        }
    }

    pub fn lookup_var(&self, name: &Ident) -> Option<P<Decl>> {
        if let Some(decl) = self.variables.get(name) {
            Some(decl.clone())
        } else if let Some(parent) = &self.parent {
            parent.lookup_var(name)
        } else {
            None
        }
    }

    pub fn lookup_fn(&self, name: &Ident) -> Option<P<Decl>> {
        if let Some(decl) = self.functions.get(name) {
            Some(decl.clone())
        } else if let Some(parent) = &self.parent {
            parent.lookup_fn(name)
        } else {
            None
        }
    }

    // 对新建的名字进行检查，返回是否冲突
    fn name_check(&self, name: &Ident) -> ()  {
        assert!(!self.variables.contains_key(name), "Variable name '{}' already exists in this scope", name);
        assert!(!self.functions.contains_key(name), "Function name '{}' already exists in this scope", name);
    }
}