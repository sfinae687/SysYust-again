//! 解析/语义上下文：类型驻留、作用域栈、节点 ID 分配、引用链接。
//!
//! 本阶段采用"解析时建符号表"的融合方案，因此 `Context` 由 parser 持有，
//! 提供声明登记、名称解析与节点 ID 分配接口。后续若改为两阶段方案，
//! 只需把名称解析/类型检查移入独立 pass，对外接口可以保持不变。

use std::cell::RefCell;
use std::collections::HashMap;

use sysyust_ast::ast_type::{TypeId, TypeTable, ValueType};
use sysyust_ast::ast_util::{Ident, Loc, Span, P};
use sysyust_ast::id::{DeclId, NodeId};
use sysyust_ast::node::{Decl, DeclKind, Function, TranslateUnit};
use sysyust_ast::program::Program;

use crate::scope::{Binding, Scope};

/// 内建函数签名：(名字, 返回类型, 参数类型列表)。
type BuiltinSpec = (&'static str, TypeId, Vec<TypeId>);

/// 解析期诊断（语法/语义错误）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub message: String,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}: {}",
            self.span.start.line, self.span.start.column, self.message
        )
    }
}

/// 当前正在解析的函数。
struct CurrentFunction {
    name: Ident,
    ty: TypeId,
    return_type: TypeId,
}

/// 编译上下文。
pub(crate) struct Context {
    /// 所有类型（含复合类型）的驻留表，用 `Rc` 指针复用。
    type_table: RefCell<TypeTable>,

    /// 全局作用域。
    global_scope: P<Scope>,
    /// 当前解析的作用域。
    top_scope: P<Scope>,
    /// 活跃作用域栈（`scopes[0]` 为全局作用域）。
    ///
    /// `Scope` 的父指针是 `Weak`，因此必须由这里保持强引用来避免正在使用的
    /// 外层作用域被提前回收。
    scope_stack: Vec<P<Scope>>,

    /// 引用链接：记录每个引用表达式对应的声明。
    ref_linked: HashMap<NodeId, P<Decl>>,

    /// 已解析的顶层声明。
    unit: TranslateUnit,

    /// 下一个可用的节点 ID。
    next_node_id: u32,

    /// 源码每行起始字节偏移，用于把 peg 的 byte position 转成 `Loc`。
    source_line_starts: Vec<usize>,

    /// 当前正在解析的函数（用于递归引用与返回值检查）。
    current_function: Option<CurrentFunction>,

    /// 指向当前函数自身的待链接引用节点。
    pending_self_refs: Vec<NodeId>,

    /// 解析过程中收集的诊断。
    diagnostics: Vec<Diagnostic>,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    pub fn new() -> Self {
        let global = P::new(Scope::new(None));
        let mut ctx = Context {
            type_table: RefCell::new(TypeTable::new()),
            global_scope: global.clone(),
            top_scope: global.clone(),
            scope_stack: vec![global],
            ref_linked: HashMap::new(),
            unit: Vec::new(),
            next_node_id: 0,
            source_line_starts: Vec::new(),
            current_function: None,
            pending_self_refs: Vec::new(),
            diagnostics: Vec::new(),
        };

        ctx.declare_builtins();
        ctx
    }

    // -- 类型构造与驻留 ------------------------------------------------------

    fn intern(&self, ty: ValueType) -> TypeId {
        self.type_table.borrow_mut().intern(ty)
    }

    pub fn void_type(&self) -> TypeId {
        self.intern(ValueType::Void)
    }

    pub fn int_type(&self) -> TypeId {
        self.intern(ValueType::Int)
    }

    pub fn float_type(&self) -> TypeId {
        self.intern(ValueType::Float)
    }

    pub fn err_type(&self) -> TypeId {
        self.intern(ValueType::ErrType)
    }

    pub fn array_type(&self, elem_ty: TypeId, len: usize) -> TypeId {
        self.intern(ValueType::Array(elem_ty, len))
    }

    pub fn func_type(&self, ret_ty: TypeId, param_tys: Vec<TypeId>) -> TypeId {
        self.intern(ValueType::Func(ret_ty, param_tys))
    }

    pub fn pointer_type(&self, base_ty: TypeId) -> TypeId {
        self.intern(ValueType::Pointer(base_ty))
    }

    pub fn report(&mut self, span: Span, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            span,
            message: message.into(),
        });
    }

    pub fn take_diagnostics(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.diagnostics)
    }

    pub fn type_value(&self, ty: TypeId) -> ValueType {
        self.type_table.borrow().get(ty).clone()
    }

    pub fn is_scalar_type(&self, ty: TypeId) -> bool {
        self.type_table.borrow().is_scalar(ty)
    }

    pub fn is_array_type(&self, ty: TypeId) -> bool {
        self.type_table.borrow().is_array(ty)
    }

    pub fn leaf_count_of(&self, ty: TypeId) -> usize {
        self.type_table.borrow().leaf_count(ty)
    }

    pub fn leaf_type_of(&self, ty: TypeId) -> TypeId {
        self.type_table.borrow().leaf_type(ty)
    }

    pub fn function_signature_of(&self, ty: TypeId) -> Option<(TypeId, Vec<TypeId>)> {
        self.type_table.borrow().function_signature(ty)
    }

    #[cfg(test)]
    pub fn function_return_type_of(&self, ty: TypeId) -> Option<TypeId> {
        self.type_table.borrow().function_return_type(ty)
    }

    #[cfg(test)]
    pub fn ty_size_of(&self, ty: TypeId) -> usize {
        self.type_table.borrow().ty_size(ty)
    }

    pub fn eval_const_int(&self, expr: &sysyust_ast::node::Expr) -> Result<i32, String> {
        sysyust_ast::const_eval::eval_const_int(expr, &self.ref_linked, &self.type_table.borrow())
    }

    pub fn const_value_of_initializer(
        &self,
        initializer: &sysyust_ast::node::Expr,
        ty: TypeId,
    ) -> Result<sysyust_ast::ast_type::ConstValue, String> {
        sysyust_ast::const_eval::const_value_of_initializer(
            initializer,
            ty,
            &self.ref_linked,
            &self.type_table.borrow(),
        )
    }

    // -- 节点 ID -------------------------------------------------------------

    /// 分配一个在本次编译中唯一的节点 ID。
    pub fn new_node_id(&mut self) -> NodeId {
        let id = NodeId::new(self.next_node_id);
        self.next_node_id += 1;
        id
    }

    // -- 源码位置 ------------------------------------------------------------

    /// 记录源文件内容，用于把字节偏移转换为行列号。
    pub fn set_source(&mut self, source: &str) {
        self.source_line_starts.clear();
        self.source_line_starts.push(0);
        self.source_line_starts.extend(
            source
                .bytes()
                .enumerate()
                .filter(|(_, byte)| *byte == b'\n')
                .map(|(offset, _)| offset + 1),
        );
    }

    /// 字节偏移 -> 行列号。
    pub fn loc(&self, offset: usize) -> Loc {
        let line_index = match self.source_line_starts.binary_search(&offset) {
            Ok(index) => index,
            Err(insert_at) => insert_at.saturating_sub(1),
        };
        let line_start = self
            .source_line_starts
            .get(line_index)
            .copied()
            .unwrap_or(0);
        Loc::new(
            line_index + 1,
            offset.saturating_sub(line_start) + 1,
            offset,
        )
    }

    /// 由起止字节偏移构造区间。
    pub fn span(&self, start: usize, end: usize) -> Span {
        Span::new(self.loc(start), self.loc(end))
    }

    // -- 作用域管理 ----------------------------------------------------------

    pub fn push_scope(&mut self) {
        let child = P::new(Scope::new(Some(self.top_scope.clone())));
        self.scope_stack.push(child.clone());
        self.top_scope = child;
    }

    pub fn pop_scope(&mut self) {
        assert!(self.scope_stack.len() > 1, "cannot pop the global scope");
        self.scope_stack.pop();
        self.top_scope = self
            .scope_stack
            .last()
            .expect("scope stack cannot be empty")
            .clone();
    }

    #[cfg(test)]
    pub fn global_scope(&self) -> P<Scope> {
        self.global_scope.clone()
    }

    pub fn is_global_scope(&self) -> bool {
        P::ptr_eq(&self.top_scope, &self.global_scope)
    }

    // -- 声明登记 ------------------------------------------------------------

    /// 在当前作用域（局部）声明变量/常量或函数形参。
    pub fn declare_local(&mut self, decl: P<Decl>) {
        if let Err(message) = self.top_scope.insert_var(decl.ident.clone(), decl.clone()) {
            self.report(decl.span, message);
        }
    }

    /// 登记顶层声明（全局变量/常量或函数），并加入编译单元。
    pub fn declare_global(&mut self, decl: P<Decl>) {
        let result = match &decl.kind {
            DeclKind::FunctionDecl(_) => self
                .global_scope
                .insert_fn(decl.ident.clone(), decl.clone()),
            DeclKind::VariableDecl(_) => self
                .global_scope
                .insert_var(decl.ident.clone(), decl.clone()),
        };
        if let Err(message) = result {
            self.report(decl.span, message);
        }
        self.unit.push(decl);
    }

    /// 把已在当前作用域登记的顶层声明追加到编译单元。
    pub fn add_unit_decl(&mut self, decl: P<Decl>) {
        self.unit.push(decl);
    }

    /// 从当前作用域开始解析名称。
    pub fn resolve(&self, name: &Ident) -> Option<Binding> {
        self.top_scope.lookup(name)
    }

    // -- 当前函数 ------------------------------------------------------------

    /// 开始解析函数体：登记函数签名，供递归调用与 `return` 类型检查使用。
    pub fn begin_function(&mut self, name: Ident, ty: TypeId, return_type: TypeId) {
        assert!(
            self.current_function.is_none(),
            "nested function definitions are not supported"
        );
        self.pending_self_refs.clear();
        self.current_function = Some(CurrentFunction {
            name,
            ty,
            return_type,
        });
    }

    /// 当前正在解析的函数是否名为 `name`。
    pub fn is_current_function(&self, name: &Ident) -> bool {
        self.current_function
            .as_ref()
            .is_some_and(|function| &function.name == name)
    }

    pub fn current_function_type(&self) -> Option<TypeId> {
        self.current_function.as_ref().map(|function| function.ty)
    }

    pub fn current_return_type(&self) -> Option<TypeId> {
        self.current_function
            .as_ref()
            .map(|function| function.return_type)
    }

    /// 记录一个指向当前函数自身的引用，等函数声明构造完成后再统一链接。
    pub fn record_self_ref(&mut self, node: NodeId) {
        assert!(
            self.current_function.is_some(),
            "self reference outside a function"
        );
        self.pending_self_refs.push(node);
    }

    /// 函数解析结束：链接所有指向自身的引用。
    pub fn finish_function(&mut self, decl: P<Decl>) {
        assert!(
            self.current_function.is_some(),
            "finish_function without begin_function"
        );
        for node in self.pending_self_refs.drain(..) {
            self.ref_linked.insert(node, decl.clone());
        }
        self.current_function = None;
    }

    // -- 引用链接 ------------------------------------------------------------

    /// 记录 `node` 这个引用表达式（`ExprKind::Ref`）指向的声明。
    pub fn link_ref(&mut self, node: NodeId, decl: P<Decl>) {
        self.ref_linked.insert(node, decl);
    }

    /// 查询引用表达式指向的声明。
    pub fn lookup_ref(&self, node: NodeId) -> Option<P<Decl>> {
        self.ref_linked.get(&node).cloned()
    }

    // -- 编译单元 ------------------------------------------------------------

    #[cfg(test)]
    pub fn unit(&self) -> &TranslateUnit {
        &self.unit
    }

    #[cfg(test)]
    pub fn take_unit(&mut self) -> TranslateUnit {
        std::mem::take(&mut self.unit)
    }

    /// 解析结束后转成跨 crate 的 `Program`；解析期状态（作用域栈等）被丢弃。
    pub fn into_program(self) -> Program {
        let types = self.type_table.into_inner();
        let ref_links = self
            .ref_linked
            .into_iter()
            .map(|(node, decl)| (node, DeclId::new(decl.id)))
            .collect();
        Program::new(self.unit, ref_links, types)
    }

    // -- 内建函数 ------------------------------------------------------------

    /// 预声明 SysY2022 运行时库函数（见国赛 runtime 文档 / `sylib.h`）。
    ///
    /// SysY 没有 `include` 和函数原型语法，这些函数无需声明即可调用，
    /// 因此直接放进全局作用域。
    ///
    /// 注意：
    /// - 官方 `sylib.h` 中 `starttime()/stoptime()` 是宏，实际调用
    ///   `_sysy_starttime(__LINE__)`/`_sysy_stoptime(__LINE__)`，后端生成代码时
    ///   需要把源码行号作为参数传入；
    /// - `putf` 是带格式字符串的可变参数函数，而 SysY 文法本身没有字符串字面量，
    ///   因此这里不预声明。
    fn declare_builtins(&mut self) {
        let int_ty = self.int_type();
        let float_ty = self.float_type();
        let void_ty = self.void_type();
        let int_ptr_ty = self.pointer_type(int_ty);
        let float_ptr_ty = self.pointer_type(float_ty);

        let specs: [BuiltinSpec; 12] = [
            ("getint", int_ty, Vec::new()),
            ("getch", int_ty, Vec::new()),
            ("getfloat", float_ty, Vec::new()),
            ("getarray", int_ty, vec![int_ptr_ty]),
            ("getfarray", int_ty, vec![float_ptr_ty]),
            ("putint", void_ty, vec![int_ty]),
            ("putch", void_ty, vec![int_ty]),
            ("putfloat", void_ty, vec![float_ty]),
            ("putarray", void_ty, vec![int_ty, int_ptr_ty]),
            ("putfarray", void_ty, vec![int_ty, float_ptr_ty]),
            ("starttime", void_ty, Vec::new()),
            ("stoptime", void_ty, Vec::new()),
        ];

        for (name, ret_ty, param_tys) in specs {
            let params: Vec<P<Decl>> = param_tys
                .iter()
                .map(|ty| {
                    let id = self.new_node_id();
                    P::new(Decl {
                        id,
                        ident: String::new(),
                        span: Span::default(),
                        kind: DeclKind::VariableDecl(None),
                        ty: *ty,
                        is_const: false,
                        initializer_value: None,
                    })
                })
                .collect();

            let fn_ty = self.func_type(ret_ty, param_tys);
            let id = self.new_node_id();
            let function = P::new(Function { params, body: None });
            let decl = P::new(Decl {
                id,
                ident: name.to_string(),
                span: Span::default(),
                kind: DeclKind::FunctionDecl(function),
                ty: fn_ty,
                is_const: false,
                initializer_value: None,
            });
            let _ = self.global_scope.insert_fn(name.to_string(), decl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var_decl(ctx: &Context, name: &str) -> P<Decl> {
        P::new(Decl {
            id: NodeId::new(0),
            ident: name.to_string(),
            span: Span::default(),
            kind: DeclKind::VariableDecl(None),
            ty: ctx.int_type(),
            is_const: false,
            initializer_value: None,
        })
    }

    fn fn_decl(ctx: &Context, name: &str) -> P<Decl> {
        let int_ty = ctx.int_type();
        let fn_ty = ctx.func_type(int_ty, Vec::new());
        P::new(Decl {
            id: NodeId::new(0),
            ident: name.to_string(),
            span: Span::default(),
            kind: DeclKind::FunctionDecl(P::new(Function {
                params: Vec::new(),
                body: None,
            })),
            ty: fn_ty,
            is_const: false,
            initializer_value: None,
        })
    }

    #[test]
    fn builtin_functions_are_predeclared() {
        let ctx = Context::new();
        for name in [
            "getint",
            "getch",
            "getfloat",
            "getarray",
            "getfarray",
            "putint",
            "putch",
            "putfloat",
            "putarray",
            "putfarray",
            "starttime",
            "stoptime",
        ] {
            let binding = ctx
                .global_scope()
                .lookup(&name.to_string())
                .unwrap_or_else(|| panic!("builtin `{name}` should be declared"));
            assert!(matches!(binding, Binding::Function(_)));
        }

        let binding = ctx.global_scope().lookup(&"putfarray".to_string()).unwrap();
        match binding {
            Binding::Function(decl) => match &decl.kind {
                DeclKind::FunctionDecl(function) => {
                    assert_eq!(function.params.len(), 2);
                    assert!(function.body.is_none());
                }
                DeclKind::VariableDecl(_) => panic!("putfarray should be a function"),
            },
            Binding::Variable(_) => panic!("putfarray should be a function"),
        }

        let binding = ctx.global_scope().lookup(&"getfloat".to_string()).unwrap();
        match binding {
            Binding::Function(decl) => match &decl.kind {
                DeclKind::FunctionDecl(_) => {
                    let return_type = ctx.function_return_type_of(decl.ty).expect("function type");
                    assert!(matches!(ctx.type_value(return_type), ValueType::Float));
                }
                DeclKind::VariableDecl(_) => panic!("getfloat should be a function"),
            },
            Binding::Variable(_) => panic!("getfloat should be a function"),
        }
    }

    #[test]
    fn types_are_interned() {
        let ctx = Context::new();
        assert_eq!(ctx.int_type(), ctx.int_type());
        assert_eq!(ctx.float_type(), ctx.float_type());
        assert_eq!(ctx.ty_size_of(ctx.float_type()), 4);

        let first = ctx.array_type(ctx.int_type(), 3);
        let second = ctx.array_type(ctx.int_type(), 3);
        assert_eq!(first, second);
        assert_eq!(ctx.ty_size_of(first), 12);
    }

    #[test]
    fn node_ids_are_unique() {
        let mut ctx = Context::new();
        let first = ctx.new_node_id();
        let second = ctx.new_node_id();
        assert_ne!(first, second);
    }

    #[test]
    fn references_can_be_linked_and_queried() {
        let mut ctx = Context::new();
        let decl = var_decl(&ctx, "x");
        ctx.link_ref(NodeId::new(7), decl.clone());
        assert!(P::ptr_eq(&ctx.lookup_ref(NodeId::new(7)).unwrap(), &decl));
        assert!(ctx.lookup_ref(NodeId::new(8)).is_none());
    }

    #[test]
    fn global_declarations_are_recorded_in_unit() {
        let mut ctx = Context::new();
        let decl = var_decl(&ctx, "g");
        ctx.declare_global(decl);
        assert_eq!(ctx.unit().len(), 1);
        assert!(P::ptr_eq(
            &ctx.resolve(&"g".to_string()).unwrap().decl(),
            &ctx.unit()[0]
        ));

        let unit = ctx.take_unit();
        assert_eq!(unit.len(), 1);
        assert!(ctx.unit().is_empty());
    }

    #[test]
    fn local_variable_may_shadow_a_global_function() {
        let mut ctx = Context::new();
        ctx.declare_global(fn_decl(&ctx, "f"));

        ctx.push_scope();
        let local = var_decl(&ctx, "f");
        ctx.declare_local(local.clone());

        let binding = ctx.resolve(&"f".to_string()).unwrap();
        assert!(binding.is_variable());
        assert!(P::ptr_eq(&binding.decl(), &local));

        ctx.pop_scope();
        let binding = ctx.resolve(&"f".to_string()).unwrap();
        assert!(matches!(binding, Binding::Function(_)));
    }

    #[test]
    fn top_level_variable_and_function_cannot_share_name() {
        let mut ctx = Context::new();
        let var = var_decl(&ctx, "x");
        ctx.declare_global(var);
        let function = fn_decl(&ctx, "x");
        ctx.declare_global(function);
        let diagnostics = ctx.take_diagnostics();
        assert!(diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("duplicate top-level name")));
    }

    #[test]
    fn duplicate_local_variable_is_rejected() {
        let mut ctx = Context::new();
        ctx.push_scope();
        let first = var_decl(&ctx, "a");
        ctx.declare_local(first);
        let second = var_decl(&ctx, "a");
        ctx.declare_local(second);
        let diagnostics = ctx.take_diagnostics();
        assert!(diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("duplicate variable")));
    }

    #[test]
    fn source_positions_become_spans() {
        let mut ctx = Context::new();
        ctx.set_source("ab\ncd\nef");
        assert_eq!(ctx.loc(0), Loc::new(1, 1, 0));
        assert_eq!(ctx.loc(3), Loc::new(2, 1, 3));
        assert_eq!(ctx.loc(4), Loc::new(2, 2, 4));
        assert_eq!(ctx.span(3, 5).end, Loc::new(2, 3, 5));
    }

    #[test]
    fn self_references_are_linked_after_function_is_built() {
        let mut ctx = Context::new();
        let int_ty = ctx.int_type();
        let fn_ty = ctx.func_type(int_ty, Vec::new());
        ctx.begin_function("f".to_string(), fn_ty, int_ty);

        ctx.record_self_ref(NodeId::new(42));
        let decl = fn_decl(&ctx, "f");
        ctx.finish_function(decl.clone());

        assert!(P::ptr_eq(&ctx.lookup_ref(NodeId::new(42)).unwrap(), &decl));
        assert!(ctx.current_function_type().is_none());
    }
}
