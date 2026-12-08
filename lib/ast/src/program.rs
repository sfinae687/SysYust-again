//! 解析产物：编译单元 + 语义 side table。
//!
//! `Program` 是 parser 与后端（interpreter / ir_emitter / codegen）之间的公共接口，
//! 后端只依赖 `sysyust_ast`，不需要依赖 parser。

use std::collections::HashMap;

use crate::ast_type::{ConstValue, TypeId, TypeTable, ValueType};
use crate::ast_util::{Span, P};
use crate::const_eval;
use crate::id::{DeclId, NodeId};
use crate::node::{Block, Decl, DeclKind, Expr, ExprKind, Stmt, StmtKind, TranslateUnit};

/// 语义检查问题（带源码位置）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIssue {
    pub span: Span,
    pub message: String,
}

/// 一个已解析完成的 SysY 程序。
#[derive(Debug)]
pub struct Program {
    pub unit: TranslateUnit,
    /// 引用表达式（`ExprKind::Ref`，包括函数调用被调用者）到声明的链接。
    pub ref_links: HashMap<NodeId, DeclId>,
    /// 所有声明（顶层、形参、局部变量）的索引。
    pub decls: HashMap<DeclId, P<Decl>>,
    /// 所有声明/表达式用到的类型。
    pub types: TypeTable,
}

impl Program {
    pub fn new(unit: TranslateUnit, ref_links: HashMap<NodeId, DeclId>, types: TypeTable) -> Self {
        let mut decls = HashMap::new();
        for decl in &unit {
            collect_decl(decl, &mut decls);
        }
        Self {
            unit,
            ref_links,
            decls,
            types,
        }
    }

    pub fn type_of(&self, id: TypeId) -> &ValueType {
        self.types.get(id)
    }

    pub fn decl(&self, id: DeclId) -> Option<&P<Decl>> {
        self.decls.get(&id)
    }

    /// 把引用表达式的 `NodeId` 解析到声明。
    pub fn decl_of(&self, node: NodeId) -> Option<&P<Decl>> {
        self.ref_links
            .get(&node)
            .and_then(|decl_id| self.decl(*decl_id))
    }

    pub fn eval_const(&self, expr: &Expr) -> Result<ConstValue, String> {
        const_eval::eval_const(expr, self, &self.types)
    }

    pub fn eval_const_int(&self, expr: &Expr) -> Result<i32, String> {
        const_eval::eval_const_int(expr, self, &self.types)
    }

    pub fn const_value_of_initializer(
        &self,
        initializer: &Expr,
        ty: TypeId,
    ) -> Result<ConstValue, String> {
        const_eval::const_value_of_initializer(initializer, ty, self, &self.types)
    }
}

impl const_eval::DeclResolver for Program {
    fn resolve(&self, node: NodeId) -> Option<&Decl> {
        self.decl_of(node).map(|decl| decl.as_ref())
    }
}

fn collect_decl(decl: &P<Decl>, decls: &mut HashMap<DeclId, P<Decl>>) {
    decls.insert(DeclId::new(decl.id), decl.clone());
    if let DeclKind::FunctionDecl(function) = &decl.kind {
        for parameter in &function.params {
            decls.insert(DeclId::new(parameter.id), parameter.clone());
        }
        if let Some(body) = &function.body {
            collect_block(body, decls);
        }
    }
}

fn collect_block(block: &Block, decls: &mut HashMap<DeclId, P<Decl>>) {
    for stmt in &block.stmts {
        collect_stmt(stmt, decls);
    }
}

fn collect_stmt(stmt: &Stmt, decls: &mut HashMap<DeclId, P<Decl>>) {
    match &stmt.kind {
        StmtKind::DeclStmt(decl) => collect_decl(decl, decls),
        StmtKind::BlockStmt(block) => collect_block(block, decls),
        StmtKind::IfStmt {
            then_branch,
            else_branch,
            ..
        } => {
            collect_stmt(then_branch, decls);
            if let Some(else_branch) = else_branch {
                collect_stmt(else_branch, decls);
            }
        }
        StmtKind::WhileStmt { body, .. } => collect_stmt(body, decls),
        _ => {}
    }
}

impl Program {
    /// 对解析产物做结构性校验（debug 构建下由 parser 调用）。
    ///
    /// 检查的是 AST 内部一致性，而不是完整语义：
    /// - 节点 ID 唯一；
    /// - 所有 `Ref` 都有引用链接；
    /// - `const` 声明、全局变量初始化器都有折叠值；
    /// - 函数签名（`Decl.ty`）与形参一致；
    /// - 数组初始化列表长度等于叶子元素个数。
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut validator = Validator {
            program: self,
            ids: std::collections::HashSet::new(),
            errors: Vec::new(),
        };
        for decl in &self.unit {
            validator.decl(decl, true);
        }
        if validator.errors.is_empty() {
            Ok(())
        } else {
            Err(validator.errors)
        }
    }
}

struct Validator<'a> {
    program: &'a Program,
    ids: std::collections::HashSet<NodeId>,
    errors: Vec<String>,
}

impl Validator<'_> {
    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn id(&mut self, id: NodeId, what: &str) {
        if !self.ids.insert(id) {
            self.error(format!("duplicate node id {id} for {what}"));
        }
    }

    fn decl(&mut self, decl: &Decl, is_global: bool) {
        self.id(decl.id, "decl");
        match &decl.kind {
            DeclKind::FunctionDecl(function) => {
                let signature = self.program.types.function_signature(decl.ty);
                let Some((_, parameter_types)) = signature else {
                    self.error(format!("function `{}` has non-function type", decl.ident));
                    return;
                };
                if function.params.len() != parameter_types.len() {
                    self.error(format!(
                        "function `{}` has {} parameters but signature has {}",
                        decl.ident,
                        function.params.len(),
                        parameter_types.len()
                    ));
                }
                for (index, parameter) in function.params.iter().enumerate() {
                    self.id(parameter.id, "parameter");
                    if !matches!(parameter.kind, DeclKind::VariableDecl(None)) {
                        self.error(format!(
                            "parameter `{}` of `{}` must be a plain variable declaration",
                            parameter.ident, decl.ident
                        ));
                    }
                    if let Some(expected) = parameter_types.get(index) {
                        if parameter.ty != *expected {
                            self.error(format!(
                                "parameter `{}` of `{}` has type {:?}, signature says {:?}",
                                parameter.ident, decl.ident, parameter.ty, expected
                            ));
                        }
                    }
                }
                if let Some(body) = &function.body {
                    self.block(body);
                }
            }
            DeclKind::VariableDecl(initializer) => {
                if decl.is_const && decl.initializer_value.is_none() {
                    self.error(format!("const `{}` has no folded initializer", decl.ident));
                }
                if is_global && initializer.is_some() && decl.initializer_value.is_none() {
                    self.error(format!(
                        "global variable `{}` has no folded initializer",
                        decl.ident
                    ));
                }
                if let Some(initializer) = initializer {
                    self.expr(initializer);
                    self.check_initializer(decl, initializer);
                }
                if let Some(value) = &decl.initializer_value {
                    self.check_constant_shape(decl, value);
                }
            }
        }
    }

    fn check_initializer(&mut self, decl: &Decl, initializer: &Expr) {
        if self.program.types.is_array(decl.ty) {
            match &initializer.kind {
                ExprKind::InitList(elements) => {
                    if elements.len() != self.program.types.leaf_count(decl.ty) {
                        self.error(format!(
                            "initializer of `{}` has {} elements, expected {}",
                            decl.ident,
                            elements.len(),
                            self.program.types.leaf_count(decl.ty)
                        ));
                    }
                }
                _ => self.error(format!(
                    "array `{}` must be initialized with a brace list",
                    decl.ident
                )),
            }
        } else if matches!(initializer.kind, ExprKind::InitList(_)) {
            self.error(format!(
                "scalar `{}` must not have a brace-list initializer",
                decl.ident
            ));
        }
    }

    fn check_constant_shape(&mut self, decl: &Decl, value: &ConstValue) {
        let expected_array = self.program.types.is_array(decl.ty);
        match value {
            ConstValue::Array(values) => {
                if !expected_array {
                    self.error(format!(
                        "`{}` is scalar but has array constant value",
                        decl.ident
                    ));
                } else if values.len() != self.program.types.leaf_count(decl.ty) {
                    self.error(format!(
                        "folded initializer of `{}` has {} values, expected {}",
                        decl.ident,
                        values.len(),
                        self.program.types.leaf_count(decl.ty)
                    ));
                }
            }
            ConstValue::Int(_) | ConstValue::Float(_) => {
                if expected_array {
                    self.error(format!(
                        "`{}` is array but has scalar constant value",
                        decl.ident
                    ));
                }
            }
        }
    }

    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        self.id(stmt.id, "stmt");
        match &stmt.kind {
            StmtKind::NullStmt | StmtKind::BreakStmt | StmtKind::ContinueStmt => {}
            StmtKind::ExprStmt(expr) => self.expr(expr),
            StmtKind::Assign { target, value } => {
                self.expr(target);
                self.expr(value);
            }
            StmtKind::DeclStmt(decl) => self.decl(decl, false),
            StmtKind::ReturnStmt(value) => {
                if let Some(value) = value {
                    self.expr(value);
                }
            }
            StmtKind::IfStmt {
                cond,
                then_branch,
                else_branch,
            } => {
                self.expr(cond);
                self.stmt(then_branch);
                if let Some(else_branch) = else_branch {
                    self.stmt(else_branch);
                }
            }
            StmtKind::WhileStmt { cond, body } => {
                self.expr(cond);
                self.stmt(body);
            }
            StmtKind::BlockStmt(block) => self.block(block),
        }
    }

    fn expr(&mut self, expr: &Expr) {
        self.id(expr.id, "expr");
        match &expr.kind {
            ExprKind::IntLiteral(_) | ExprKind::FloatLiteral(_) => {}
            ExprKind::Ref(_) => {
                if !self.program.ref_links.contains_key(&expr.id) {
                    self.error(format!(
                        "reference {id} has no linked declaration",
                        id = expr.id
                    ));
                }
            }
            ExprKind::BinaryOp { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::UnaryOp { operand, .. } => self.expr(operand),
            ExprKind::Call { func, args } => {
                self.expr(func);
                for argument in args {
                    self.expr(argument);
                }
            }
            ExprKind::Index { array, index } => {
                self.expr(array);
                self.expr(index);
            }
            ExprKind::Cast { expr, .. } => self.expr(expr),
            ExprKind::InitList(elements) => {
                for element in elements {
                    self.expr(element);
                }
            }
        }
    }
}

impl Program {
    /// 检查 SysY 规范要求的语义约束：
    /// - 必须存在 `int main()`；
    /// - `break`/`continue` 只能出现在循环内。
    ///
    /// 说明：不强制检查"非 void 函数所有路径都 return"。SysY 官方公开用例中
    /// 存在依赖 C 未定义行为、只在部分分支 return 的函数，过严的检查会拒绝
    /// 本应通过的测试程序；缺失 return 可作为后续可选 lint。
    pub fn validate_semantics(&self) -> Result<(), Vec<SemanticIssue>> {
        let mut issues = Vec::new();

        let mut main_count = 0;
        for decl in &self.unit {
            let DeclKind::FunctionDecl(function) = &decl.kind else {
                continue;
            };
            let signature = self.types.function_signature(decl.ty);
            let return_type = signature.as_ref().map(|(return_type, _)| *return_type);
            let parameter_count = signature
                .as_ref()
                .map(|(_, parameters)| parameters.len())
                .unwrap_or(0);

            if decl.ident == "main" {
                main_count += 1;
                if parameter_count != 0 || !function.params.is_empty() {
                    issues.push(SemanticIssue {
                        span: decl.span,
                        message: "`main` must not take parameters".to_string(),
                    });
                }
                if !matches!(return_type.map(|ty| self.type_of(ty)), Some(ValueType::Int)) {
                    issues.push(SemanticIssue {
                        span: decl.span,
                        message: "`main` must return `int`".to_string(),
                    });
                }
            }

            if let Some(body) = &function.body {
                collect_loop_diagnostics(body, 0, &mut issues);
            }
        }
        if main_count == 0 {
            issues.push(SemanticIssue {
                span: Span::default(),
                message: "missing `int main()` function".to_string(),
            });
        }

        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }
}

fn collect_loop_diagnostics(block: &Block, loop_depth: usize, issues: &mut Vec<SemanticIssue>) {
    for stmt in &block.stmts {
        collect_stmt_loop_diagnostics(stmt, loop_depth, issues);
    }
}

fn collect_stmt_loop_diagnostics(stmt: &Stmt, loop_depth: usize, issues: &mut Vec<SemanticIssue>) {
    match &stmt.kind {
        StmtKind::BreakStmt if loop_depth == 0 => issues.push(SemanticIssue {
            span: stmt.span,
            message: "`break` is only allowed inside a loop".to_string(),
        }),
        StmtKind::ContinueStmt if loop_depth == 0 => issues.push(SemanticIssue {
            span: stmt.span,
            message: "`continue` is only allowed inside a loop".to_string(),
        }),
        StmtKind::BlockStmt(block) => collect_loop_diagnostics(block, loop_depth, issues),
        StmtKind::WhileStmt { body, .. } => {
            collect_stmt_loop_diagnostics(body, loop_depth + 1, issues);
        }
        StmtKind::IfStmt {
            then_branch,
            else_branch,
            ..
        } => {
            collect_stmt_loop_diagnostics(then_branch, loop_depth, issues);
            if let Some(else_branch) = else_branch {
                collect_stmt_loop_diagnostics(else_branch, loop_depth, issues);
            }
        }
        _ => {}
    }
}
