//! 语法分析阶段构造 AST 的辅助函数：类型推导、隐式转换、常量求值、初始化器展开。
//!
//! parser 的语法动作只负责组织规则，具体的 AST 节点构造与检查集中在这里。
//! 当前采用"解析时建符号表/类型"的融合方案：解析到声明或表达式时立即完成
//! 名称解析、类型推导与（对常量）编译期求值。

use sysyust_ast::ast_type::{ConstValue, ReferenceType, ValueType};
use sysyust_ast::ast_util::{Ident, Scope, Span, P};
use sysyust_ast::context::Context;
use sysyust_ast::node::{
    BinaryOpKind, Block, CastKind, Decl, DeclKind, Expr, ExprKind, Function, Stmt, StmtKind,
    UnaryOpKind,
};

/// 语法分析阶段的初始化器：尚未按声明类型展开。
#[derive(Debug, Clone)]
pub enum InitNode {
    /// 单个表达式（`InitVal ::= Exp`）。
    Expr(P<Expr>),
    /// 花括号初始化列表（`{ ... }`）。
    List(Vec<InitNode>, Span),
}

fn fail(span: Span, message: &str) -> ! {
    panic!("{message} at {}:{}", span.start.line, span.start.column)
}

// -- 表达式构造 --------------------------------------------------------------

pub fn int_literal(ctx: &mut Context, span: Span, value: i64) -> P<Expr> {
    let id = ctx.new_node_id();
    let ty = ctx.int_type();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::IntLiteral(value),
        ty: (ty, ReferenceType::Value),
    })
}

pub fn float_literal(ctx: &mut Context, span: Span, value: f32) -> P<Expr> {
    let id = ctx.new_node_id();
    let ty = ctx.float_type();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::FloatLiteral(value),
        ty: (ty, ReferenceType::Value),
    })
}

fn cast(
    ctx: &mut Context,
    span: Span,
    kind: CastKind,
    expr: P<Expr>,
    target: P<ValueType>,
) -> P<Expr> {
    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::Cast {
            cast_kind: kind,
            expr,
        },
        ty: (target, ReferenceType::Value),
    })
}

/// 对表达式做隐式类型转换。数组退化由 [`coerce_argument`] 处理。
pub fn coerce(ctx: &mut Context, expr: P<Expr>, target: P<ValueType>) -> P<Expr> {
    let source = expr.ty.0.clone();
    if *source == *target {
        return expr;
    }
    let span = expr.span;
    let target_clone = target.clone();
    match (&*source, &*target_clone) {
        (ValueType::Int, ValueType::Float) => cast(ctx, span, CastKind::IntToFloat, expr, target),
        (ValueType::Float, ValueType::Int) => cast(ctx, span, CastKind::FloatToInt, expr, target),
        (source, target) => fail(
            span,
            &format!("cannot implicitly convert `{source:?}` to `{target:?}`"),
        ),
    }
}

fn ensure_scalar(expr: &P<Expr>) -> P<ValueType> {
    match &*expr.ty.0 {
        ValueType::Int | ValueType::Float => expr.ty.0.clone(),
        other => fail(
            expr.span,
            &format!("expected a scalar expression, found `{other:?}`"),
        ),
    }
}

fn require_int(expr: P<Expr>) -> P<Expr> {
    match &*expr.ty.0 {
        ValueType::Int => expr,
        other => fail(
            expr.span,
            &format!("expected an `int` expression, found `{other:?}`"),
        ),
    }
}

fn unify_numeric(
    ctx: &mut Context,
    lhs: P<Expr>,
    rhs: P<Expr>,
) -> (P<Expr>, P<Expr>, P<ValueType>) {
    ensure_scalar(&lhs);
    ensure_scalar(&rhs);
    let lhs_ty = lhs.ty.0.clone();
    let rhs_ty = rhs.ty.0.clone();
    match (&*lhs_ty, &*rhs_ty) {
        (ValueType::Int, ValueType::Int) => (lhs, rhs, lhs_ty),
        (ValueType::Float, ValueType::Float) => (lhs, rhs, lhs_ty),
        (ValueType::Int, ValueType::Float) => {
            let lhs = coerce(ctx, lhs, rhs_ty.clone());
            (lhs, rhs, rhs_ty)
        }
        (ValueType::Float, ValueType::Int) => {
            let rhs = coerce(ctx, rhs, lhs_ty.clone());
            (lhs, rhs, lhs_ty)
        }
        _ => unreachable!("ensure_scalar checked both operands"),
    }
}

pub fn binary(ctx: &mut Context, op: BinaryOpKind, lhs: P<Expr>, rhs: P<Expr>) -> P<Expr> {
    let span = ctx.span(lhs.span.start.offset, rhs.span.end.offset);
    let (lhs, rhs, ty) = match op {
        BinaryOpKind::Add | BinaryOpKind::Sub | BinaryOpKind::Mul | BinaryOpKind::Div => {
            let (lhs, rhs, ty) = unify_numeric(ctx, lhs, rhs);
            (lhs, rhs, ty)
        }
        BinaryOpKind::Mod => {
            let lhs = require_int(lhs);
            let rhs = require_int(rhs);
            (lhs, rhs, ctx.int_type())
        }
        BinaryOpKind::Eq
        | BinaryOpKind::Neq
        | BinaryOpKind::Lt
        | BinaryOpKind::Gt
        | BinaryOpKind::Leq
        | BinaryOpKind::Geq => {
            let (lhs, rhs, _) = unify_numeric(ctx, lhs, rhs);
            (lhs, rhs, ctx.int_type())
        }
        BinaryOpKind::And | BinaryOpKind::Or => {
            ensure_scalar(&lhs);
            ensure_scalar(&rhs);
            (lhs, rhs, ctx.int_type())
        }
    };

    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::BinaryOp { op, lhs, rhs },
        ty: (ty, ReferenceType::Value),
    })
}

pub fn unary(ctx: &mut Context, op: UnaryOpKind, operand: P<Expr>, span: Span) -> P<Expr> {
    let ty = match op {
        UnaryOpKind::Plus | UnaryOpKind::Neg => {
            ensure_scalar(&operand);
            operand.ty.0.clone()
        }
        UnaryOpKind::Not => {
            ensure_scalar(&operand);
            ctx.int_type()
        }
    };
    let ty = (ty, ReferenceType::Value);
    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::UnaryOp { op, operand },
        ty,
    })
}

/// 构造数组下标表达式。SysY 的数组/指针下标结果是左值。
pub fn index(ctx: &mut Context, span: Span, array: P<Expr>, index: P<Expr>) -> P<Expr> {
    let index = require_int(index);
    let element_ty = match &*array.ty.0 {
        ValueType::Array(element, _) => element.clone(),
        ValueType::Pointer(element) => element.clone(),
        other => fail(
            array.span,
            &format!("cannot index a value of type `{other:?}`"),
        ),
    };
    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::Index { array, index },
        ty: (element_ty, ReferenceType::Reference),
    })
}

/// 解析左值表达式（标识符 + 下标链），并登记引用链接。
pub fn lval(ctx: &mut Context, name: (Ident, Span), indices: Vec<P<Expr>>) -> P<Expr> {
    let (ident, span) = name;
    let binding = ctx
        .resolve(&ident)
        .unwrap_or_else(|| fail(span, &format!("undefined identifier `{ident}`")));
    let decl = match binding {
        sysyust_ast::ast_util::Binding::Variable(decl) => decl,
        sysyust_ast::ast_util::Binding::Function(_) => fail(
            span,
            &format!("`{ident}` is a function and cannot be used as a value"),
        ),
    };

    let id = ctx.new_node_id();
    let mut expr = P::new(Expr {
        id,
        span,
        kind: ExprKind::Ref(ident),
        ty: (decl.ty.clone(), ReferenceType::Reference),
    });
    ctx.link_ref(id, decl);

    for index_expr in indices {
        let end = index_expr.span.end.offset;
        let span = ctx.span(expr.span.start.offset, end);
        expr = index(ctx, span, expr, index_expr);
    }
    expr
}

/// 函数调用实参的隐式转换：标量做 int/float 转换，数组退化为指针。
fn coerce_argument(ctx: &mut Context, argument: P<Expr>, parameter: P<ValueType>) -> P<Expr> {
    let parameter_base = match &*parameter {
        ValueType::Pointer(base) => Some(base.clone()),
        _ => None,
    };
    if let Some(base) = parameter_base {
        if let ValueType::Array(element, _) = &*argument.ty.0 {
            let element_matches = **element == *base;
            let leaf_matches = *leaf_of_value(&argument.ty.0) == *base;
            if element_matches || leaf_matches {
                return cast(
                    ctx,
                    argument.span,
                    CastKind::ArrayToPointer,
                    argument,
                    parameter,
                );
            }
        }
        if *argument.ty.0 == *parameter {
            return argument;
        }
        fail(
            argument.span,
            &format!(
                "array argument of type `{:?}` does not match parameter type `{:?}`",
                argument.ty.0, parameter
            ),
        );
    }
    coerce(ctx, argument, parameter)
}

/// 构造函数调用。
pub fn call(ctx: &mut Context, name: (Ident, Span), args: Vec<P<Expr>>, span: Span) -> P<Expr> {
    let (ident, name_span) = name;

    let (function_ty, linked_decl) = match ctx.resolve(&ident) {
        Some(sysyust_ast::ast_util::Binding::Function(decl)) => (decl.ty.clone(), Some(decl)),
        Some(sysyust_ast::ast_util::Binding::Variable(_)) => fail(
            name_span,
            &format!("`{ident}` is a variable and cannot be called"),
        ),
        None if ctx.is_current_function(&ident) => (
            ctx.current_function_type()
                .expect("current function type must be known"),
            None,
        ),
        None => fail(name_span, &format!("undefined function `{ident}`")),
    };

    let (return_ty, param_tys) = match &*function_ty {
        ValueType::Func(return_ty, param_tys) => (return_ty.clone(), param_tys.clone()),
        _ => fail(name_span, &format!("`{ident}` is not a function")),
    };

    if args.len() != param_tys.len() {
        fail(
            span,
            &format!(
                "function `{ident}` expects {} argument(s), found {}",
                param_tys.len(),
                args.len()
            ),
        );
    }

    // 被调用者本身也用一个 Ref 表达式表示，便于以后统一处理。
    let callee_id = ctx.new_node_id();
    let callee = P::new(Expr {
        id: callee_id,
        span: name_span,
        kind: ExprKind::Ref(ident),
        ty: (function_ty, ReferenceType::Value),
    });
    match linked_decl {
        Some(decl) => ctx.link_ref(callee_id, decl),
        None => ctx.record_self_ref(callee_id),
    }

    let args: Vec<P<Expr>> = args
        .into_iter()
        .zip(param_tys)
        .map(|(argument, parameter)| coerce_argument(ctx, argument, parameter))
        .collect();

    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::Call { func: callee, args },
        ty: (return_ty, ReferenceType::Value),
    })
}

// -- 声明构造 ----------------------------------------------------------------

fn declared_type(ctx: &mut Context, base: P<ValueType>, dims: &[P<Expr>]) -> P<ValueType> {
    let mut ty = base;
    for dimension in dims.iter().rev() {
        let length =
            eval_const_int(ctx, dimension).unwrap_or_else(|error| fail(dimension.span, &error));
        if length < 0 {
            fail(dimension.span, "array length must be non-negative");
        }
        ty = ctx.array_type(ty, length as usize);
    }
    ty
}

fn make_decl(
    ctx: &mut Context,
    span: Span,
    ident: Ident,
    ty: P<ValueType>,
    initializer: Option<P<Expr>>,
    is_const: bool,
    const_value: Option<ConstValue>,
) -> P<Decl> {
    let id = ctx.new_node_id();
    P::new(Decl {
        id,
        ident,
        span,
        kind: DeclKind::VariableDecl(initializer),
        ty,
        is_const,
        const_value,
    })
}

/// 构造变量/常量声明，并登记到当前作用域。
pub fn variable_decl(
    ctx: &mut Context,
    span: Span,
    base: P<ValueType>,
    name: (Ident, Span),
    dims: Vec<P<Expr>>,
    initializer: Option<InitNode>,
    is_const: bool,
) -> P<Decl> {
    let ty = declared_type(ctx, base, &dims);
    let initializer = initializer.map(|node| build_initializer(ctx, node, ty.clone()));

    if is_const && initializer.is_none() {
        fail(span, "a `const` declaration must have an initializer");
    }

    // 全局变量的初始化表达式必须是常量表达式。
    if !is_const && ctx.is_global_scope() {
        if let Some(initializer) = &initializer {
            let _ = const_value_of_initializer(ctx, initializer, &ty);
        }
    }

    let const_value = if is_const {
        let initializer = initializer
            .as_ref()
            .expect("const declaration is checked to have an initializer");
        Some(const_value_of_initializer(ctx, initializer, &ty))
    } else {
        None
    };

    let decl = make_decl(ctx, span, name.0, ty, initializer, is_const, const_value);
    ctx.declare_local(decl.clone());
    decl
}

/// 标量形参。
pub fn scalar_parameter(
    ctx: &mut Context,
    span: Span,
    base: P<ValueType>,
    name: (Ident, Span),
) -> P<Decl> {
    make_decl(ctx, span, name.0, base, None, false, None)
}

/// 数组形参：第一维省略，类型为 `Pointer(元素类型)`。
pub fn array_parameter(
    ctx: &mut Context,
    span: Span,
    base: P<ValueType>,
    name: (Ident, Span),
    dims: Vec<P<Expr>>,
) -> P<Decl> {
    let element_ty = declared_type(ctx, base, &dims);
    let ty = ctx.pointer_type(element_ty);
    make_decl(ctx, span, name.0, ty, None, false, None)
}

/// 构造函数声明所需的信息（语法动作已经准备好的部分）。
pub struct FunctionParts {
    pub span: Span,
    pub ident: Ident,
    pub return_type: P<ValueType>,
    pub params: Vec<P<Decl>>,
    pub body: P<Block>,
    pub scope: P<Scope>,
    pub ty: P<ValueType>,
}

/// 构造函数声明节点。
pub fn function_decl(ctx: &mut Context, parts: FunctionParts) -> P<Decl> {
    let FunctionParts {
        span,
        ident,
        return_type,
        params,
        body,
        scope,
        ty,
    } = parts;
    let id = ctx.new_node_id();
    let function = P::new(Function {
        return_type,
        params,
        body: Some(body),
        scope: Some(scope),
    });
    P::new(Decl {
        id,
        ident,
        span,
        kind: DeclKind::FunctionDecl(function),
        ty,
        is_const: false,
        const_value: None,
    })
}

// -- 语句构造 ----------------------------------------------------------------

fn stmt(ctx: &mut Context, span: Span, kind: StmtKind) -> P<Stmt> {
    let id = ctx.new_node_id();
    P::new(Stmt { id, span, kind })
}

pub fn block_stmt(ctx: &mut Context, span: Span, block: P<Block>) -> P<Stmt> {
    stmt(ctx, span, StmtKind::BlockStmt(block))
}

pub fn decl_stmt(ctx: &mut Context, decl: P<Decl>) -> P<Stmt> {
    let span = decl.span;
    stmt(ctx, span, StmtKind::DeclStmt(decl))
}

pub fn simple_stmt(
    ctx: &mut Context,
    span: Span,
    value: Option<P<Expr>>,
    assignment: Option<P<Expr>>,
) -> P<Stmt> {
    match (value, assignment) {
        (Some(target), Some(value)) => {
            if target.ty.1 != ReferenceType::Reference {
                fail(target.span, "assignment target is not an lvalue");
            }
            if let Some(decl) = root_decl(ctx, &target) {
                if decl.is_const {
                    fail(
                        target.span,
                        &format!("cannot assign to constant `{}`", decl.ident),
                    );
                }
            }
            let target_ty = target.ty.0.clone();
            let value = coerce(ctx, value, target_ty);
            stmt(ctx, span, StmtKind::Assign { target, value })
        }
        (Some(value), None) => stmt(ctx, span, StmtKind::ExprStmt(value)),
        (None, None) => stmt(ctx, span, StmtKind::NullStmt),
        (None, Some(_)) => fail(span, "assignment statement without a left-hand side"),
    }
}

fn check_condition(condition: &P<Expr>, span: Span) {
    if !matches!(&*condition.ty.0, ValueType::Int | ValueType::Float) {
        fail(span, "condition must be an `int` or `float` expression");
    }
}

pub fn if_stmt(
    ctx: &mut Context,
    span: Span,
    condition: P<Expr>,
    then_branch: P<Stmt>,
    else_branch: Option<P<Stmt>>,
) -> P<Stmt> {
    check_condition(&condition, span);
    stmt(
        ctx,
        span,
        StmtKind::IfStmt {
            cond: condition,
            then_branch,
            else_branch,
        },
    )
}

pub fn while_stmt(ctx: &mut Context, span: Span, condition: P<Expr>, body: P<Stmt>) -> P<Stmt> {
    check_condition(&condition, span);
    stmt(
        ctx,
        span,
        StmtKind::WhileStmt {
            cond: condition,
            body,
        },
    )
}

pub fn return_stmt(ctx: &mut Context, span: Span, value: Option<P<Expr>>) -> P<Stmt> {
    let return_ty = ctx
        .current_return_type()
        .expect("return statement outside a function");
    let value = match (value, &*return_ty) {
        (Some(_), ValueType::Void) => fail(span, "a `void` function cannot return a value"),
        (Some(value), _) => Some(coerce(ctx, value, return_ty)),
        (None, ValueType::Void) => None,
        (None, _) => fail(span, "a non-void function must return a value"),
    };
    stmt(ctx, span, StmtKind::ReturnStmt(value))
}

pub fn break_stmt(ctx: &mut Context, span: Span) -> P<Stmt> {
    stmt(ctx, span, StmtKind::BreakStmt)
}

pub fn continue_stmt(ctx: &mut Context, span: Span) -> P<Stmt> {
    stmt(ctx, span, StmtKind::ContinueStmt)
}

// -- 初始化器展开 ------------------------------------------------------------

fn leaf_count(ty: &ValueType) -> usize {
    match ty {
        ValueType::Array(element, length) => leaf_count(element) * length,
        _ => 1,
    }
}

fn leaf_type(ty: &P<ValueType>) -> P<ValueType> {
    let mut ty = ty.clone();
    loop {
        let next = match &*ty {
            ValueType::Array(element, _) => Some(element.clone()),
            _ => None,
        };
        match next {
            Some(element) => ty = element,
            None => return ty,
        }
    }
}

fn zero_expr(ctx: &mut Context, span: Span, ty: P<ValueType>) -> P<Expr> {
    match &*ty {
        ValueType::Int => int_literal(ctx, span, 0),
        ValueType::Float => float_literal(ctx, span, 0.0),
        other => fail(span, &format!("cannot zero-initialize `{other:?}`")),
    }
}

fn build_scalar_initializer(ctx: &mut Context, node: InitNode, ty: P<ValueType>) -> P<Expr> {
    match node {
        InitNode::Expr(expr) => coerce(ctx, expr, ty),
        InitNode::List(mut items, span) => {
            if items.len() == 1 {
                build_scalar_initializer(ctx, items.remove(0), ty)
            } else {
                fail(span, "invalid brace initializer for a scalar")
            }
        }
    }
}

fn leaf_of_value(ty: &ValueType) -> &ValueType {
    match ty {
        ValueType::Array(element, _) => leaf_of_value(element),
        _ => ty,
    }
}

fn fill_element(
    ctx: &mut Context,
    ty: &P<ValueType>,
    items: &[InitNode],
    flat: &mut [Option<P<Expr>>],
    offset: usize,
) {
    match &**ty {
        ValueType::Array(_, _) => {
            let mut index = 0;
            fill_aggregate(ctx, ty, items, &mut index, flat, offset);
            if index < items.len() {
                fail(items[index].span(), "too many elements in initializer");
            }
        }
        _ => {
            // C 允许标量元素外面套花括号；取第一个初始化值，其余忽略。
            if let Some(first) = items.first() {
                let value = build_scalar_initializer(ctx, first.clone(), ty.clone());
                flat[offset] = Some(value);
            }
        }
    }
}

/// 按 C 的花括号省略规则，把初始化器递归展开到行优先的叶子数组里。
fn fill_aggregate(
    ctx: &mut Context,
    ty: &P<ValueType>,
    items: &[InitNode],
    index: &mut usize,
    flat: &mut [Option<P<Expr>>],
    offset: usize,
) {
    let (element_ty, length) = match &**ty {
        ValueType::Array(element, length) => (element.clone(), *length),
        _ => unreachable!("fill_aggregate is only called on array types"),
    };
    let element_size = leaf_count(&element_ty);

    for slot in 0..length {
        if *index >= items.len() {
            break;
        }
        let slot_offset = offset + slot * element_size;
        match &items[*index] {
            InitNode::List(sub_items, _) => {
                fill_element(ctx, &element_ty, sub_items, flat, slot_offset);
                *index += 1;
            }
            InitNode::Expr(expr) => {
                if matches!(&*element_ty, ValueType::Array(_, _)) {
                    // 花括号省略：用后续的初始化项把这个子聚合填满。
                    fill_aggregate(ctx, &element_ty, items, index, flat, slot_offset);
                } else {
                    let leaf = leaf_type(&element_ty);
                    flat[slot_offset] = Some(coerce(ctx, expr.clone(), leaf));
                    *index += 1;
                }
            }
        }
    }
}

impl InitNode {
    fn span(&self) -> Span {
        match self {
            InitNode::Expr(expr) => expr.span,
            InitNode::List(_, span) => *span,
        }
    }
}

fn build_array_initializer(
    ctx: &mut Context,
    items: Vec<InitNode>,
    span: Span,
    ty: P<ValueType>,
) -> P<Expr> {
    let total = leaf_count(&ty);
    let mut flat: Vec<Option<P<Expr>>> = vec![None; total];
    let mut index = 0;
    fill_aggregate(ctx, &ty, &items, &mut index, &mut flat, 0);
    if index < items.len() {
        fail(items[index].span(), "too many elements in initializer");
    }

    let leaf = leaf_type(&ty);
    let elements = flat
        .into_iter()
        .map(|element| element.unwrap_or_else(|| zero_expr(ctx, span, leaf.clone())))
        .collect();

    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::InitList(elements),
        ty: (ty, ReferenceType::Value),
    })
}

fn build_initializer(ctx: &mut Context, node: InitNode, ty: P<ValueType>) -> P<Expr> {
    match &*ty {
        ValueType::Array(_, _) => match node {
            InitNode::List(items, span) => build_array_initializer(ctx, items, span, ty),
            InitNode::Expr(expr) => fail(expr.span, "array initializer must be brace-enclosed"),
        },
        _ => build_scalar_initializer(ctx, node, ty),
    }
}

// -- 常量求值 ----------------------------------------------------------------

fn flatten_index(expr: &Expr) -> Option<(&Expr, Vec<&Expr>)> {
    let mut indices = Vec::new();
    let mut current = expr;
    while let ExprKind::Index { array, index } = &current.kind {
        indices.push(index.as_ref());
        current = array.as_ref();
    }
    indices.reverse();
    matches!(current.kind, ExprKind::Ref(_)).then_some((current, indices))
}

fn array_dims(ty: &ValueType) -> Option<Vec<usize>> {
    let mut dims = Vec::new();
    let mut current = ty;
    while let ValueType::Array(element, length) = current {
        dims.push(*length);
        current = element;
    }
    if matches!(current, ValueType::Int | ValueType::Float) {
        Some(dims)
    } else {
        None
    }
}

fn eval_const_index(ctx: &Context, expr: &Expr) -> Result<ConstValue, String> {
    let (base, indices) = flatten_index(expr).ok_or("invalid constant array access")?;
    let decl = ctx
        .lookup_ref(base.id)
        .ok_or("unresolved reference in constant expression")?;
    let values = match &decl.const_value {
        Some(ConstValue::Array(values)) => values,
        _ => return Err(format!("`{}` is not a constant array", decl.ident)),
    };
    let dims = array_dims(&decl.ty).ok_or("invalid constant array type")?;
    if indices.len() != dims.len() {
        return Err("constant array must be fully indexed".to_string());
    }

    let mut offset = 0usize;
    for (index, dimension) in indices.iter().zip(dims.iter()) {
        let value = eval_const_int(ctx, index)?;
        if value < 0 || value as usize >= *dimension {
            return Err("constant array index out of bounds".to_string());
        }
        offset = offset * dimension + value as usize;
    }

    values
        .get(offset)
        .cloned()
        .ok_or_else(|| "constant array index out of bounds".to_string())
}

fn truthy(value: &ConstValue) -> Result<bool, String> {
    match value {
        ConstValue::Int(value) => Ok(*value != 0),
        ConstValue::Float(value) => Ok(*value != 0.0),
        ConstValue::Array(_) => Err("array is not a scalar constant".to_string()),
    }
}

fn eval_cast(kind: CastKind, value: ConstValue) -> Result<ConstValue, String> {
    match kind {
        CastKind::IntToFloat => match value {
            ConstValue::Int(value) => Ok(ConstValue::Float(value as f32)),
            other => Ok(other),
        },
        CastKind::FloatToInt => match value {
            ConstValue::Float(value) => Ok(ConstValue::Int(value as i32)),
            other => Ok(other),
        },
        CastKind::LValueToRValue | CastKind::Dependant => Ok(value),
        CastKind::ArrayToPointer => Err("array-to-pointer conversion is not constant".to_string()),
    }
}

fn eval_unary(op: UnaryOpKind, value: ConstValue) -> Result<ConstValue, String> {
    match op {
        UnaryOpKind::Plus => Ok(value),
        UnaryOpKind::Neg => match value {
            ConstValue::Int(value) => Ok(ConstValue::Int(value.wrapping_neg())),
            ConstValue::Float(value) => Ok(ConstValue::Float(-value)),
            ConstValue::Array(_) => Err("cannot negate an array".to_string()),
        },
        UnaryOpKind::Not => Ok(ConstValue::Int(i32::from(!truthy(&value)?))),
    }
}

fn int_binary(op: BinaryOpKind, lhs: i32, rhs: i32) -> Result<ConstValue, String> {
    let value = match op {
        BinaryOpKind::Add => lhs.wrapping_add(rhs),
        BinaryOpKind::Sub => lhs.wrapping_sub(rhs),
        BinaryOpKind::Mul => lhs.wrapping_mul(rhs),
        BinaryOpKind::Div => {
            if rhs == 0 {
                return Err("division by zero in constant expression".to_string());
            }
            lhs.wrapping_div(rhs)
        }
        BinaryOpKind::Mod => {
            if rhs == 0 {
                return Err("remainder by zero in constant expression".to_string());
            }
            lhs.wrapping_rem(rhs)
        }
        BinaryOpKind::Eq => i32::from(lhs == rhs),
        BinaryOpKind::Neq => i32::from(lhs != rhs),
        BinaryOpKind::Lt => i32::from(lhs < rhs),
        BinaryOpKind::Gt => i32::from(lhs > rhs),
        BinaryOpKind::Leq => i32::from(lhs <= rhs),
        BinaryOpKind::Geq => i32::from(lhs >= rhs),
        BinaryOpKind::And | BinaryOpKind::Or => {
            unreachable!("logical operators evaluated separately")
        }
    };
    Ok(ConstValue::Int(value))
}

fn float_binary(op: BinaryOpKind, lhs: f32, rhs: f32) -> Result<ConstValue, String> {
    let value = match op {
        BinaryOpKind::Add => lhs + rhs,
        BinaryOpKind::Sub => lhs - rhs,
        BinaryOpKind::Mul => lhs * rhs,
        BinaryOpKind::Div => lhs / rhs,
        BinaryOpKind::Mod => {
            return Err("remainder requires integer operands".to_string());
        }
        BinaryOpKind::Eq => return Ok(ConstValue::Int(i32::from(lhs == rhs))),
        BinaryOpKind::Neq => return Ok(ConstValue::Int(i32::from(lhs != rhs))),
        BinaryOpKind::Lt => return Ok(ConstValue::Int(i32::from(lhs < rhs))),
        BinaryOpKind::Gt => return Ok(ConstValue::Int(i32::from(lhs > rhs))),
        BinaryOpKind::Leq => return Ok(ConstValue::Int(i32::from(lhs <= rhs))),
        BinaryOpKind::Geq => return Ok(ConstValue::Int(i32::from(lhs >= rhs))),
        BinaryOpKind::And | BinaryOpKind::Or => {
            unreachable!("logical operators evaluated separately")
        }
    };
    Ok(ConstValue::Float(value))
}

fn eval_binary(
    ctx: &Context,
    op: BinaryOpKind,
    lhs: &P<Expr>,
    rhs: &P<Expr>,
) -> Result<ConstValue, String> {
    if matches!(op, BinaryOpKind::And | BinaryOpKind::Or) {
        let lhs_value = eval_const(ctx, lhs)?;
        let lhs_truth = truthy(&lhs_value)?;
        return match op {
            BinaryOpKind::And if !lhs_truth => Ok(ConstValue::Int(0)),
            BinaryOpKind::Or if lhs_truth => Ok(ConstValue::Int(1)),
            BinaryOpKind::And | BinaryOpKind::Or => {
                let rhs_value = eval_const(ctx, rhs)?;
                Ok(ConstValue::Int(i32::from(truthy(&rhs_value)?)))
            }
            _ => unreachable!(),
        };
    }

    match (eval_const(ctx, lhs)?, eval_const(ctx, rhs)?) {
        (ConstValue::Int(lhs), ConstValue::Int(rhs)) => int_binary(op, lhs, rhs),
        (ConstValue::Float(lhs), ConstValue::Float(rhs)) => float_binary(op, lhs, rhs),
        _ => Err("operands of a constant expression have mismatched types".to_string()),
    }
}

/// 对表达式做编译期求值。
pub fn eval_const(ctx: &Context, expr: &Expr) -> Result<ConstValue, String> {
    match &expr.kind {
        ExprKind::IntLiteral(value) => {
            let value =
                i32::try_from(*value).map_err(|_| "integer constant out of range".to_string())?;
            Ok(ConstValue::Int(value))
        }
        ExprKind::FloatLiteral(value) => Ok(ConstValue::Float(*value)),
        ExprKind::Ref(_) => {
            let decl = ctx
                .lookup_ref(expr.id)
                .ok_or("unresolved reference in constant expression")?;
            decl.const_value
                .clone()
                .ok_or_else(|| format!("`{}` is not a constant", decl.ident))
        }
        ExprKind::Index { .. } => eval_const_index(ctx, expr),
        ExprKind::Cast { cast_kind, expr } => {
            let value = eval_const(ctx, expr)?;
            eval_cast(*cast_kind, value)
        }
        ExprKind::UnaryOp { op, operand } => {
            let value = eval_const(ctx, operand)?;
            eval_unary(*op, value)
        }
        ExprKind::BinaryOp { op, lhs, rhs } => eval_binary(ctx, *op, lhs, rhs),
        ExprKind::Call { .. } | ExprKind::InitList(_) => {
            Err("expression is not a compile-time constant".to_string())
        }
    }
}

/// 求值为 `int` 常量。
pub fn eval_const_int(ctx: &Context, expr: &Expr) -> Result<i32, String> {
    match eval_const(ctx, expr)? {
        ConstValue::Int(value) => Ok(value),
        ConstValue::Float(_) => Err("expected an `int` constant expression".to_string()),
        ConstValue::Array(_) => Err("expected a scalar constant expression".to_string()),
    }
}

/// 初始化器整体求值为常量值（数组按行优先平铺保存）。
pub fn const_value_of_initializer(
    ctx: &Context,
    initializer: &Expr,
    ty: &P<ValueType>,
) -> ConstValue {
    match &**ty {
        ValueType::Array(_, _) => {
            let elements = match &initializer.kind {
                ExprKind::InitList(elements) => elements,
                _ => fail(
                    initializer.span,
                    "array constant initializer must be brace-enclosed",
                ),
            };
            let values = elements
                .iter()
                .map(|element| {
                    eval_const(ctx, element).unwrap_or_else(|error| fail(element.span, &error))
                })
                .collect();
            ConstValue::Array(values)
        }
        _ => eval_const(ctx, initializer).unwrap_or_else(|error| fail(initializer.span, &error)),
    }
}

// -- 其它工具 ----------------------------------------------------------------

/// 找到左值表达式的根声明（用于检查是否给常量赋值）。
fn root_decl(ctx: &Context, expr: &Expr) -> Option<P<Decl>> {
    let mut current = expr;
    while let ExprKind::Index { array, .. } = &current.kind {
        current = array.as_ref();
    }
    if let ExprKind::Ref(_) = current.kind {
        ctx.lookup_ref(current.id)
    } else {
        None
    }
}
