//! 编译期常量求值。
//!
//! 只依赖 AST、引用链接表与类型表，因此 parser、interpreter、IR emitter 都可以
//! 复用同一套常量语义。

use std::collections::HashMap;

use crate::ast_type::{ConstValue, TypeId, TypeTable};
use crate::ast_util::P;
use crate::id::NodeId;
use crate::node::{BinaryOpKind, CastKind, Decl, Expr, ExprKind, UnaryOpKind};

/// 把引用表达式的 `NodeId` 解析到具体声明。
///
/// parser 解析期间用 `HashMap<NodeId, P<Decl>>` 实现；
/// 解析结束后 `Program` 通过 `ref_links + decls` 实现。
pub trait DeclResolver {
    fn resolve(&self, node: NodeId) -> Option<&Decl>;
}

impl DeclResolver for HashMap<NodeId, P<Decl>> {
    fn resolve(&self, node: NodeId) -> Option<&Decl> {
        self.get(&node).map(|decl| decl.as_ref())
    }
}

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

fn eval_const_index(
    expr: &Expr,
    resolver: &dyn DeclResolver,
    types: &TypeTable,
) -> Result<ConstValue, String> {
    let (base, indices) = flatten_index(expr).ok_or("invalid constant array access")?;
    let decl = resolver
        .resolve(base.id)
        .ok_or("unresolved reference in constant expression")?;
    if !decl.is_const {
        return Err(format!("`{}` is not a constant", decl.ident));
    }
    let values = match &decl.initializer_value {
        Some(ConstValue::Array(values)) => values,
        _ => return Err(format!("`{}` is not a constant array", decl.ident)),
    };
    let dims = types.array_dims(decl.ty);
    if dims.is_empty() {
        return Err("invalid constant array type".to_string());
    }
    if indices.len() != dims.len() {
        return Err("constant array must be fully indexed".to_string());
    }

    let mut offset = 0usize;
    for (index, dimension) in indices.iter().zip(dims.iter()) {
        let value = eval_const_int(index, resolver, types)?;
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
    op: BinaryOpKind,
    lhs: &P<Expr>,
    rhs: &P<Expr>,
    resolver: &dyn DeclResolver,
    types: &TypeTable,
) -> Result<ConstValue, String> {
    if matches!(op, BinaryOpKind::And | BinaryOpKind::Or) {
        let lhs_value = eval_const(lhs, resolver, types)?;
        let lhs_truth = truthy(&lhs_value)?;
        return match op {
            BinaryOpKind::And if !lhs_truth => Ok(ConstValue::Int(0)),
            BinaryOpKind::Or if lhs_truth => Ok(ConstValue::Int(1)),
            BinaryOpKind::And | BinaryOpKind::Or => {
                let rhs_value = eval_const(rhs, resolver, types)?;
                Ok(ConstValue::Int(i32::from(truthy(&rhs_value)?)))
            }
            _ => unreachable!(),
        };
    }

    match (
        eval_const(lhs, resolver, types)?,
        eval_const(rhs, resolver, types)?,
    ) {
        (ConstValue::Int(lhs), ConstValue::Int(rhs)) => int_binary(op, lhs, rhs),
        (ConstValue::Float(lhs), ConstValue::Float(rhs)) => float_binary(op, lhs, rhs),
        _ => Err("operands of a constant expression have mismatched types".to_string()),
    }
}

/// 对表达式做编译期求值。
pub fn eval_const(
    expr: &Expr,
    resolver: &dyn DeclResolver,
    types: &TypeTable,
) -> Result<ConstValue, String> {
    match &expr.kind {
        ExprKind::IntLiteral(value) => {
            let value =
                i32::try_from(*value).map_err(|_| "integer constant out of range".to_string())?;
            Ok(ConstValue::Int(value))
        }
        ExprKind::FloatLiteral(value) => Ok(ConstValue::Float(*value)),
        ExprKind::Ref(_) => {
            let decl = resolver
                .resolve(expr.id)
                .ok_or("unresolved reference in constant expression")?;
            if !decl.is_const {
                return Err(format!("`{}` is not a constant", decl.ident));
            }
            decl.initializer_value
                .clone()
                .ok_or_else(|| format!("`{}` has no folded constant value", decl.ident))
        }
        ExprKind::Index { .. } => eval_const_index(expr, resolver, types),
        ExprKind::Cast { cast_kind, expr } => {
            let value = eval_const(expr, resolver, types)?;
            eval_cast(*cast_kind, value)
        }
        ExprKind::UnaryOp { op, operand } => {
            let value = eval_const(operand, resolver, types)?;
            eval_unary(*op, value)
        }
        ExprKind::BinaryOp { op, lhs, rhs } => eval_binary(*op, lhs, rhs, resolver, types),
        ExprKind::Call { .. } | ExprKind::InitList(_) => {
            Err("expression is not a compile-time constant".to_string())
        }
    }
}

/// 求值为 `int` 常量。
pub fn eval_const_int(
    expr: &Expr,
    resolver: &dyn DeclResolver,
    types: &TypeTable,
) -> Result<i32, String> {
    match eval_const(expr, resolver, types)? {
        ConstValue::Int(value) => Ok(value),
        ConstValue::Float(_) => Err("expected an `int` constant expression".to_string()),
        ConstValue::Array(_) => Err("expected a scalar constant expression".to_string()),
    }
}

/// 初始化器整体求值为常量值（数组按行优先平铺保存）。
pub fn const_value_of_initializer(
    initializer: &Expr,
    ty: TypeId,
    resolver: &dyn DeclResolver,
    types: &TypeTable,
) -> Result<ConstValue, String> {
    if types.is_array(ty) {
        let elements = match &initializer.kind {
            ExprKind::InitList(elements) => elements,
            _ => return Err("array constant initializer must be brace-enclosed".to_string()),
        };
        let values = elements
            .iter()
            .map(|element| eval_const(element, resolver, types))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ConstValue::Array(values))
    } else {
        eval_const(initializer, resolver, types)
    }
}
