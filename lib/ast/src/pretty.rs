//! AST 的确定性文本输出，用于调试与 snapshot 测试。

use std::fmt::Write;

use crate::ast_type::{ConstValue, TypeId, TypeTable, ValueType};
use crate::node::{
    BinaryOpKind, Block, Decl, DeclKind, Expr, ExprKind, Function, Stmt, StmtKind, TranslateUnit,
    UnaryOpKind,
};
use crate::program::Program;

/// 输出整个程序。
pub fn program(program: &Program) -> String {
    unit(&program.unit, &program.types)
}

/// 输出编译单元。
pub fn unit(unit: &TranslateUnit, types: &TypeTable) -> String {
    let mut output = String::new();
    for decl in unit {
        write_decl(decl, types, 0, &mut output);
    }
    output
}

fn scalar_name(ty: &ValueType) -> &'static str {
    match ty {
        ValueType::Void => "void",
        ValueType::ErrType => "err",
        ValueType::Int => "int",
        ValueType::Float => "float",
        ValueType::Array(_, _) => "array",
        ValueType::Func(_, _) => "func",
        ValueType::Pointer(_) => "ptr",
    }
}

fn type_name(types: &TypeTable, id: TypeId) -> String {
    let dims = types.array_dims(id);
    let mut current = id;
    while let ValueType::Array(element, _) = types.get(current) {
        current = *element;
    }
    let mut output = scalar_name(types.get(current)).to_string();
    for dimension in dims {
        let _ = write!(output, "[{dimension}]");
    }
    output
}

/// 变量声明中的 `类型 名字[维度]`。
fn declarator(types: &TypeTable, ty: TypeId, name: &str) -> String {
    let dims = types.array_dims(ty);
    let mut current = ty;
    while let ValueType::Array(element, _) = types.get(current) {
        current = *element;
    }
    let base = scalar_name(types.get(current));
    let suffix: String = dims
        .iter()
        .map(|dimension| format!("[{dimension}]"))
        .collect();
    format!("{base} {name}{suffix}")
}

/// 形参声明：数组形参用 `int a[]` / `int a[][3]` 表示。
fn parameter_declarator(types: &TypeTable, ty: TypeId, name: &str) -> String {
    match types.get(ty) {
        ValueType::Pointer(base) => {
            let dims = types.array_dims(*base);
            let mut current = *base;
            while let ValueType::Array(element, _) = types.get(current) {
                current = *element;
            }
            let base_name = scalar_name(types.get(current));
            let suffix: String = dims
                .iter()
                .map(|dimension| format!("[{dimension}]"))
                .collect();
            format!("{base_name} {name}[]{suffix}")
        }
        _ => declarator(types, ty, name),
    }
}

fn binary_op(op: BinaryOpKind) -> &'static str {
    match op {
        BinaryOpKind::Add => "+",
        BinaryOpKind::Sub => "-",
        BinaryOpKind::Mul => "*",
        BinaryOpKind::Div => "/",
        BinaryOpKind::Mod => "%",
        BinaryOpKind::Eq => "==",
        BinaryOpKind::Neq => "!=",
        BinaryOpKind::Lt => "<",
        BinaryOpKind::Gt => ">",
        BinaryOpKind::Leq => "<=",
        BinaryOpKind::Geq => ">=",
        BinaryOpKind::And => "&&",
        BinaryOpKind::Or => "||",
    }
}

fn unary_op(op: UnaryOpKind) -> &'static str {
    match op {
        UnaryOpKind::Plus => "+",
        UnaryOpKind::Neg => "-",
        UnaryOpKind::Not => "!",
    }
}

fn write_expr(expr: &Expr, output: &mut String) {
    match &expr.kind {
        ExprKind::IntLiteral(value) => {
            let _ = write!(output, "{value}");
        }
        ExprKind::FloatLiteral(value) => {
            let _ = write!(output, "{value:?}");
        }
        ExprKind::Ref(name) => output.push_str(name),
        ExprKind::BinaryOp { op, lhs, rhs } => {
            output.push('(');
            write_expr(lhs, output);
            let _ = write!(output, " {} ", binary_op(*op));
            write_expr(rhs, output);
            output.push(')');
        }
        ExprKind::UnaryOp { op, operand } => {
            output.push('(');
            output.push_str(unary_op(*op));
            write_expr(operand, output);
            output.push(')');
        }
        ExprKind::Call { func, args } => {
            write_expr(func, output);
            output.push('(');
            for (index, argument) in args.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                write_expr(argument, output);
            }
            output.push(')');
        }
        ExprKind::Index { array, index } => {
            write_expr(array, output);
            output.push('[');
            write_expr(index, output);
            output.push(']');
        }
        ExprKind::Cast { cast_kind, expr } => {
            let kind = match cast_kind {
                crate::node::CastKind::IntToFloat => "float",
                crate::node::CastKind::FloatToInt => "int",
                crate::node::CastKind::ArrayToPointer => "ptr",
            };
            let _ = write!(output, "(({kind})");
            write_expr(expr, output);
            output.push(')');
        }
        ExprKind::InitList(elements) => {
            output.push('{');
            for (index, element) in elements.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                write_expr(element, output);
            }
            output.push('}');
        }
    }
}

fn expr_text(expr: &Expr) -> String {
    let mut output = String::new();
    write_expr(expr, &mut output);
    output
}

fn write_block_contents(block: &Block, types: &TypeTable, indent: usize, output: &mut String) {
    for statement in &block.stmts {
        write_stmt(statement, types, indent, output);
    }
}

fn write_stmt(stmt: &Stmt, types: &TypeTable, indent: usize, output: &mut String) {
    let padding = "  ".repeat(indent);
    match &stmt.kind {
        StmtKind::NullStmt => {
            let _ = writeln!(output, "{padding};");
        }
        StmtKind::ExprStmt(expr) => {
            let _ = writeln!(output, "{padding}{};", expr_text(expr));
        }
        StmtKind::Assign { target, value } => {
            let _ = writeln!(
                output,
                "{padding}{} = {};",
                expr_text(target),
                expr_text(value)
            );
        }
        StmtKind::DeclStmt(decl) => write_decl(decl, types, indent, output),
        StmtKind::ReturnStmt(value) => match value {
            Some(value) => {
                let _ = writeln!(output, "{padding}return {};", expr_text(value));
            }
            None => {
                let _ = writeln!(output, "{padding}return;");
            }
        },
        StmtKind::IfStmt {
            cond,
            then_branch,
            else_branch,
        } => {
            let _ = writeln!(output, "{padding}if ({}) {{", expr_text(cond));
            write_stmt_body(then_branch, types, indent + 1, output);
            let _ = writeln!(output, "{padding}}}");
            if let Some(else_branch) = else_branch {
                let _ = writeln!(output, "{padding}else {{");
                write_stmt_body(else_branch, types, indent + 1, output);
                let _ = writeln!(output, "{padding}}}");
            }
        }
        StmtKind::WhileStmt { cond, body } => {
            let _ = writeln!(output, "{padding}while ({}) {{", expr_text(cond));
            write_stmt_body(body, types, indent + 1, output);
            let _ = writeln!(output, "{padding}}}");
        }
        StmtKind::BreakStmt => {
            let _ = writeln!(output, "{padding}break;");
        }
        StmtKind::ContinueStmt => {
            let _ = writeln!(output, "{padding}continue;");
        }
        StmtKind::BlockStmt(block) => {
            let _ = writeln!(output, "{padding}{{");
            write_block_contents(block, types, indent + 1, output);
            let _ = writeln!(output, "{padding}}}");
        }
    }
}

fn write_stmt_body(stmt: &Stmt, types: &TypeTable, indent: usize, output: &mut String) {
    match &stmt.kind {
        StmtKind::BlockStmt(block) => write_block_contents(block, types, indent, output),
        _ => write_stmt(stmt, types, indent, output),
    }
}

fn write_decl(decl: &Decl, types: &TypeTable, indent: usize, output: &mut String) {
    let padding = "  ".repeat(indent);
    match &decl.kind {
        DeclKind::VariableDecl(initializer) => {
            output.push_str(&padding);
            if decl.is_const {
                output.push_str("const ");
            }
            output.push_str(&declarator(types, decl.ty, &decl.ident));
            if let Some(initializer) = initializer {
                let _ = write!(output, " = {}", expr_text(initializer));
            }
            let _ = writeln!(output, ";");
        }
        DeclKind::FunctionDecl(function) => write_function(function, decl, types, indent, output),
    }
}

fn write_function(
    function: &Function,
    decl: &Decl,
    types: &TypeTable,
    indent: usize,
    output: &mut String,
) {
    let padding = "  ".repeat(indent);
    let return_type = types
        .function_return_type(decl.ty)
        .map(|ty| type_name(types, ty))
        .unwrap_or_else(|| "void".to_string());
    let params: Vec<String> = function
        .params
        .iter()
        .map(|parameter| parameter_declarator(types, parameter.ty, &parameter.ident))
        .collect();
    let _ = writeln!(
        output,
        "{padding}{return_type} {}({})",
        decl.ident,
        params.join(", ")
    );
    match &function.body {
        Some(body) => {
            let _ = writeln!(output, "{padding}{{");
            write_block_contents(body, types, indent + 1, output);
            let _ = writeln!(output, "{padding}}}");
        }
        None => {
            let _ = writeln!(output, "{padding};");
        }
    }
}

/// 把常量值渲染成文本（主要用于调试）。
pub fn constant(value: &ConstValue) -> String {
    match value {
        ConstValue::Int(value) => value.to_string(),
        ConstValue::Float(value) => format!("{value:?}"),
        ConstValue::Array(values) => {
            let rendered: Vec<String> = values.iter().map(constant).collect();
            format!("{{{}}}", rendered.join(", "))
        }
    }
}
