//! 语法分析阶段构造 AST 的辅助函数：类型推导、隐式转换、常量求值、初始化器展开。
//!
//! parser 的语法动作只负责组织规则，具体的 AST 节点构造与检查集中在这里。
//! 语义错误通过 [`Context::report`] 收集，不再 panic；`parse` 会把这些诊断和
//! 语法错误一起返回给调用方。

use crate::context::Context;
use crate::scope::Binding;
use sysyust_ast::ast_type::{ConstValue, ReferenceType, TypeId, ValueType};
use sysyust_ast::ast_util::{Ident, Span, P};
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

fn report(ctx: &mut Context, span: Span, message: impl Into<String>) {
    ctx.report(span, message);
}

/// 构造一个 `ErrType` 的占位表达式，用于错误恢复。
fn error_expr(ctx: &mut Context, span: Span, message: impl Into<String>) -> P<Expr> {
    report(ctx, span, message);
    error_expr_silent(ctx, span)
}

fn error_expr_silent(ctx: &mut Context, span: Span) -> P<Expr> {
    let ty = ctx.err_type();
    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::IntLiteral(0),
        ty: (ty, ReferenceType::Value),
    })
}

fn error_stmt(ctx: &mut Context, span: Span, message: impl Into<String>) -> P<Stmt> {
    report(ctx, span, message);
    let id = ctx.new_node_id();
    P::new(Stmt {
        id,
        span,
        kind: StmtKind::NullStmt,
    })
}

fn is_err_type(ctx: &Context, ty: TypeId) -> bool {
    matches!(ctx.type_value(ty), ValueType::ErrType)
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

fn cast(ctx: &mut Context, span: Span, kind: CastKind, expr: P<Expr>, target: TypeId) -> P<Expr> {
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
pub fn coerce(ctx: &mut Context, expr: P<Expr>, target: TypeId) -> P<Expr> {
    let source = expr.ty.0;
    if source == target {
        return expr;
    }
    let span = expr.span;
    let source_value = ctx.type_value(source);
    let target_value = ctx.type_value(target);
    match (&source_value, &target_value) {
        (ValueType::Int, ValueType::Float) => cast(ctx, span, CastKind::IntToFloat, expr, target),
        (ValueType::Float, ValueType::Int) => cast(ctx, span, CastKind::FloatToInt, expr, target),
        (ValueType::ErrType, _) | (_, ValueType::ErrType) => expr,
        (source, target) => error_expr(
            ctx,
            span,
            format!("cannot implicitly convert `{source:?}` to `{target:?}`"),
        ),
    }
}

fn ensure_scalar(ctx: &mut Context, expr: &P<Expr>) -> TypeId {
    let ty = expr.ty.0;
    if ctx.is_scalar_type(ty) || is_err_type(ctx, ty) {
        ty
    } else {
        report(
            ctx,
            expr.span,
            format!(
                "expected a scalar expression, found `{:?}`",
                ctx.type_value(ty)
            ),
        );
        ctx.err_type()
    }
}

fn require_int(ctx: &mut Context, expr: P<Expr>) -> P<Expr> {
    let ty = expr.ty.0;
    if matches!(ctx.type_value(ty), ValueType::Int | ValueType::ErrType) {
        expr
    } else {
        error_expr(
            ctx,
            expr.span,
            format!(
                "expected an `int` expression, found `{:?}`",
                ctx.type_value(ty)
            ),
        )
    }
}

fn unify_numeric(ctx: &mut Context, lhs: P<Expr>, rhs: P<Expr>) -> (P<Expr>, P<Expr>, TypeId) {
    let lhs_ty = ensure_scalar(ctx, &lhs);
    let rhs_ty = ensure_scalar(ctx, &rhs);
    if lhs_ty == rhs_ty {
        return (lhs, rhs, lhs_ty);
    }
    if is_err_type(ctx, lhs_ty) || is_err_type(ctx, rhs_ty) {
        return (lhs, rhs, ctx.err_type());
    }
    let lhs_value = ctx.type_value(lhs_ty);
    let rhs_value = ctx.type_value(rhs_ty);
    match (&lhs_value, &rhs_value) {
        (ValueType::Int, ValueType::Float) => {
            let lhs = coerce(ctx, lhs, rhs_ty);
            (lhs, rhs, rhs_ty)
        }
        (ValueType::Float, ValueType::Int) => {
            let rhs = coerce(ctx, rhs, lhs_ty);
            (lhs, rhs, lhs_ty)
        }
        _ => {
            report(ctx, lhs.span, "unexpected non-scalar operand");
            (lhs, rhs, ctx.err_type())
        }
    }
}

pub fn binary(ctx: &mut Context, op: BinaryOpKind, lhs: P<Expr>, rhs: P<Expr>) -> P<Expr> {
    let span = ctx.span(lhs.span.start.offset, rhs.span.end.offset);
    let (lhs, rhs, ty) = match op {
        BinaryOpKind::Add | BinaryOpKind::Sub | BinaryOpKind::Mul | BinaryOpKind::Div => {
            unify_numeric(ctx, lhs, rhs)
        }
        BinaryOpKind::Mod => {
            let lhs = require_int(ctx, lhs);
            let rhs = require_int(ctx, rhs);
            let ty = if is_err_type(ctx, lhs.ty.0) || is_err_type(ctx, rhs.ty.0) {
                ctx.err_type()
            } else {
                ctx.int_type()
            };
            (lhs, rhs, ty)
        }
        BinaryOpKind::Eq
        | BinaryOpKind::Neq
        | BinaryOpKind::Lt
        | BinaryOpKind::Gt
        | BinaryOpKind::Leq
        | BinaryOpKind::Geq => {
            let (lhs, rhs, unified) = unify_numeric(ctx, lhs, rhs);
            let ty = if is_err_type(ctx, unified) {
                ctx.err_type()
            } else {
                ctx.int_type()
            };
            (lhs, rhs, ty)
        }
        BinaryOpKind::And | BinaryOpKind::Or => {
            let lhs_ty = ensure_scalar(ctx, &lhs);
            let rhs_ty = ensure_scalar(ctx, &rhs);
            let ty = if is_err_type(ctx, lhs_ty) || is_err_type(ctx, rhs_ty) {
                ctx.err_type()
            } else {
                ctx.int_type()
            };
            (lhs, rhs, ty)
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
    let operand_ty = ensure_scalar(ctx, &operand);
    let ty = match op {
        UnaryOpKind::Plus | UnaryOpKind::Neg => operand_ty,
        UnaryOpKind::Not => {
            if is_err_type(ctx, operand_ty) {
                ctx.err_type()
            } else {
                ctx.int_type()
            }
        }
    };
    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::UnaryOp { op, operand },
        ty: (ty, ReferenceType::Value),
    })
}

/// 构造数组下标表达式。SysY 的数组/指针下标结果是左值。
pub fn index(ctx: &mut Context, span: Span, array: P<Expr>, index: P<Expr>) -> P<Expr> {
    let index = require_int(ctx, index);
    let array_ty = array.ty.0;
    if is_err_type(ctx, array_ty) || is_err_type(ctx, index.ty.0) {
        return error_expr_silent(ctx, span);
    }
    let element_ty = match ctx.type_value(array_ty) {
        ValueType::Array(element, _) => element,
        ValueType::Pointer(element) => element,
        other => {
            return error_expr(
                ctx,
                array.span,
                format!("cannot index a value of type `{other:?}`"),
            );
        }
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
    let Some(binding) = ctx.resolve(&ident) else {
        return error_expr(ctx, span, format!("undefined identifier `{ident}`"));
    };
    let decl = match binding {
        Binding::Variable(decl) => decl,
        Binding::Function(_) => {
            return error_expr(
                ctx,
                span,
                format!("`{ident}` is a function and cannot be used as a value"),
            );
        }
    };

    let id = ctx.new_node_id();
    let mut expr = P::new(Expr {
        id,
        span,
        kind: ExprKind::Ref(ident),
        ty: (decl.ty, ReferenceType::Reference),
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
fn coerce_argument(ctx: &mut Context, argument: P<Expr>, parameter: TypeId) -> P<Expr> {
    if is_err_type(ctx, parameter) || is_err_type(ctx, argument.ty.0) {
        return argument;
    }
    let parameter_value = ctx.type_value(parameter);
    if let ValueType::Pointer(base) = parameter_value {
        let argument_value = ctx.type_value(argument.ty.0);
        if let ValueType::Array(element, _) = argument_value {
            let leaf = ctx.leaf_type_of(argument.ty.0);
            if element == base || leaf == base {
                return cast(
                    ctx,
                    argument.span,
                    CastKind::ArrayToPointer,
                    argument,
                    parameter,
                );
            }
        }
        if argument.ty.0 == parameter {
            return argument;
        }
        return error_expr(
            ctx,
            argument.span,
            format!(
                "array argument of type `{:?}` does not match parameter type `{:?}`",
                ctx.type_value(argument.ty.0),
                ctx.type_value(parameter)
            ),
        );
    }
    coerce(ctx, argument, parameter)
}

/// 构造函数调用。
pub fn call(ctx: &mut Context, name: (Ident, Span), args: Vec<P<Expr>>, span: Span) -> P<Expr> {
    let (ident, name_span) = name;

    let (function_ty, linked_decl) = match ctx.resolve(&ident) {
        Some(Binding::Function(decl)) => (decl.ty, Some(decl)),
        Some(Binding::Variable(_)) => {
            return error_expr(
                ctx,
                name_span,
                format!("`{ident}` is a variable and cannot be called"),
            );
        }
        None if ctx.is_current_function(&ident) => (
            ctx.current_function_type()
                .expect("current function type must be known"),
            None,
        ),
        None => {
            return error_expr(ctx, name_span, format!("undefined function `{ident}`"));
        }
    };

    let Some((return_ty, param_tys)) = ctx.function_signature_of(function_ty) else {
        return error_expr(ctx, name_span, format!("`{ident}` is not a function"));
    };

    if args.len() != param_tys.len() {
        return error_expr(
            ctx,
            span,
            format!(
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

fn declared_type(ctx: &mut Context, base: TypeId, dims: &[P<Expr>]) -> TypeId {
    let mut ty = base;
    for dimension in dims.iter().rev() {
        let length = match ctx.eval_const_int(dimension) {
            Ok(length) => length,
            Err(error) => {
                report(ctx, dimension.span, error);
                0
            }
        };
        if length < 0 {
            report(ctx, dimension.span, "array length must be non-negative");
            ty = ctx.array_type(ty, 0);
        } else {
            ty = ctx.array_type(ty, length as usize);
        }
    }
    ty
}

fn make_decl(
    ctx: &mut Context,
    span: Span,
    ident: Ident,
    ty: TypeId,
    initializer: Option<P<Expr>>,
    is_const: bool,
    initializer_value: Option<ConstValue>,
) -> P<Decl> {
    let id = ctx.new_node_id();
    P::new(Decl {
        id,
        ident,
        span,
        kind: DeclKind::VariableDecl(initializer),
        ty,
        is_const,
        initializer_value,
    })
}

/// 构造变量/常量声明，并登记到当前作用域。
pub fn variable_decl(
    ctx: &mut Context,
    span: Span,
    base: TypeId,
    name: (Ident, Span),
    dims: Vec<P<Expr>>,
    initializer: Option<InitNode>,
    is_const: bool,
) -> P<Decl> {
    let ty = declared_type(ctx, base, &dims);
    let initializer = initializer.map(|node| build_initializer(ctx, node, ty));

    if is_const && initializer.is_none() {
        report(ctx, span, "a `const` declaration must have an initializer");
    }

    // `const` 声明和全局变量声明都要求初始化器是编译期常量；顺便保存折叠值。
    let initializer_value = match &initializer {
        Some(initializer) if is_const || ctx.is_global_scope() => {
            match ctx.const_value_of_initializer(initializer, ty) {
                Ok(value) => Some(value),
                Err(error) => {
                    report(ctx, initializer.span, error);
                    None
                }
            }
        }
        _ => None,
    };

    let decl = make_decl(
        ctx,
        span,
        name.0,
        ty,
        initializer,
        is_const,
        initializer_value,
    );
    ctx.declare_local(decl.clone());
    decl
}

/// 标量形参。
pub fn scalar_parameter(
    ctx: &mut Context,
    span: Span,
    base: TypeId,
    name: (Ident, Span),
) -> P<Decl> {
    make_decl(ctx, span, name.0, base, None, false, None)
}

/// 数组形参：第一维省略，类型为 `Pointer(元素类型)`。
pub fn array_parameter(
    ctx: &mut Context,
    span: Span,
    base: TypeId,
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
    pub params: Vec<P<Decl>>,
    pub body: P<Block>,
    pub ty: TypeId,
}

/// 构造函数声明节点。
pub fn function_decl(ctx: &mut Context, parts: FunctionParts) -> P<Decl> {
    let FunctionParts {
        span,
        ident,
        params,
        body,
        ty,
    } = parts;
    let id = ctx.new_node_id();
    let function = P::new(Function {
        params,
        body: Some(body),
    });
    P::new(Decl {
        id,
        ident,
        span,
        kind: DeclKind::FunctionDecl(function),
        ty,
        is_const: false,
        initializer_value: None,
    })
}

// -- 语句构造 ----------------------------------------------------------------

fn stmt(ctx: &mut Context, span: Span, kind: StmtKind) -> P<Stmt> {
    let id = ctx.new_node_id();
    P::new(Stmt { id, span, kind })
}

pub fn block_stmt(ctx: &mut Context, block: P<Block>) -> P<Stmt> {
    let span = block.span;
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
                report(ctx, target.span, "assignment target is not an lvalue");
            }
            if let Some(decl) = root_decl(ctx, &target) {
                if decl.is_const {
                    report(
                        ctx,
                        target.span,
                        format!("cannot assign to constant `{}`", decl.ident),
                    );
                }
            }
            let target_ty = target.ty.0;
            let value = coerce(ctx, value, target_ty);
            stmt(ctx, span, StmtKind::Assign { target, value })
        }
        (Some(value), None) => stmt(ctx, span, StmtKind::ExprStmt(value)),
        (None, None) => stmt(ctx, span, StmtKind::NullStmt),
        (None, Some(value)) => {
            report(ctx, span, "assignment statement without a left-hand side");
            let _ = value;
            stmt(ctx, span, StmtKind::NullStmt)
        }
    }
}

fn check_condition(ctx: &mut Context, condition: &P<Expr>, span: Span) {
    if !ctx.is_scalar_type(condition.ty.0) && !is_err_type(ctx, condition.ty.0) {
        report(
            ctx,
            span,
            "condition must be an `int` or `float` expression",
        );
    }
}

pub fn if_stmt(
    ctx: &mut Context,
    span: Span,
    condition: P<Expr>,
    then_branch: P<Stmt>,
    else_branch: Option<P<Stmt>>,
) -> P<Stmt> {
    check_condition(ctx, &condition, span);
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
    check_condition(ctx, &condition, span);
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
    let Some(return_ty) = ctx.current_return_type() else {
        return error_stmt(ctx, span, "return statement outside a function");
    };
    let value = match (value, ctx.type_value(return_ty)) {
        (Some(_), ValueType::Void) => {
            report(ctx, span, "a `void` function cannot return a value");
            None
        }
        (Some(value), _) => Some(coerce(ctx, value, return_ty)),
        (None, ValueType::Void) => None,
        (None, _) => {
            report(ctx, span, "a non-void function must return a value");
            None
        }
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

fn zero_expr(ctx: &mut Context, span: Span, ty: TypeId) -> P<Expr> {
    match ctx.type_value(ty) {
        ValueType::Int => int_literal(ctx, span, 0),
        ValueType::Float => float_literal(ctx, span, 0.0),
        ValueType::ErrType => error_expr_silent(ctx, span),
        other => error_expr(ctx, span, format!("cannot zero-initialize `{other:?}`")),
    }
}

fn build_scalar_initializer(ctx: &mut Context, node: InitNode, ty: TypeId) -> P<Expr> {
    match node {
        InitNode::Expr(expr) => coerce(ctx, expr, ty),
        InitNode::List(mut items, span) => {
            if items.len() == 1 {
                build_scalar_initializer(ctx, items.remove(0), ty)
            } else {
                report(ctx, span, "invalid brace initializer for a scalar");
                if items.is_empty() {
                    error_expr_silent(ctx, span)
                } else {
                    build_scalar_initializer(ctx, items.remove(0), ty)
                }
            }
        }
    }
}

fn fill_element(
    ctx: &mut Context,
    ty: TypeId,
    items: &[InitNode],
    flat: &mut [Option<P<Expr>>],
    offset: usize,
) {
    if ctx.is_array_type(ty) {
        let mut index = 0;
        fill_aggregate(ctx, ty, items, &mut index, flat, offset);
        if index < items.len() {
            report(ctx, items[index].span(), "too many elements in initializer");
        }
    } else if let Some(first) = items.first() {
        // C 允许标量元素外面套花括号；取第一个初始化值，其余忽略。
        let value = build_scalar_initializer(ctx, first.clone(), ty);
        if let Some(slot) = flat.get_mut(offset) {
            *slot = Some(value);
        }
    }
}

/// 按 C 的花括号省略规则，把初始化器递归展开到行优先的叶子数组里。
fn fill_aggregate(
    ctx: &mut Context,
    ty: TypeId,
    items: &[InitNode],
    index: &mut usize,
    flat: &mut [Option<P<Expr>>],
    offset: usize,
) {
    let (element_ty, length) = match ctx.type_value(ty) {
        ValueType::Array(element, length) => (element, length),
        _ => {
            report(
                ctx,
                items.first().map(InitNode::span).unwrap_or_default(),
                "expected an array type",
            );
            return;
        }
    };
    let element_size = ctx.leaf_count_of(element_ty);

    for slot in 0..length {
        if *index >= items.len() {
            break;
        }
        let slot_offset = offset + slot * element_size;
        match &items[*index] {
            InitNode::List(sub_items, _) => {
                fill_element(ctx, element_ty, sub_items, flat, slot_offset);
                *index += 1;
            }
            InitNode::Expr(expr) => {
                if ctx.is_array_type(element_ty) {
                    // 花括号省略：用后续的初始化项把这个子聚合填满。
                    fill_aggregate(ctx, element_ty, items, index, flat, slot_offset);
                } else {
                    let leaf = ctx.leaf_type_of(element_ty);
                    if let Some(slot) = flat.get_mut(slot_offset) {
                        *slot = Some(coerce(ctx, expr.clone(), leaf));
                    }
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
    ty: TypeId,
) -> P<Expr> {
    let total = ctx.leaf_count_of(ty);
    let mut flat: Vec<Option<P<Expr>>> = vec![None; total];
    let mut index = 0;
    fill_aggregate(ctx, ty, &items, &mut index, &mut flat, 0);
    if index < items.len() {
        report(ctx, items[index].span(), "too many elements in initializer");
    }

    let leaf = ctx.leaf_type_of(ty);
    let elements = flat
        .into_iter()
        .map(|element| element.unwrap_or_else(|| zero_expr(ctx, span, leaf)))
        .collect();

    let id = ctx.new_node_id();
    P::new(Expr {
        id,
        span,
        kind: ExprKind::InitList(elements),
        ty: (ty, ReferenceType::Value),
    })
}

fn build_initializer(ctx: &mut Context, node: InitNode, ty: TypeId) -> P<Expr> {
    if ctx.is_array_type(ty) {
        match node {
            InitNode::List(items, span) => build_array_initializer(ctx, items, span, ty),
            InitNode::Expr(expr) => {
                error_expr(ctx, expr.span, "array initializer must be brace-enclosed")
            }
        }
    } else {
        build_scalar_initializer(ctx, node, ty)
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
