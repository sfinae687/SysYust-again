//! SysY2022 语法分析器。
//!
//! 文法与 AST 构造的对应关系：
//! - `CompUnit` -> `TranslateUnit`
//! - `Decl`/`ConstDecl`/`VarDecl` -> `Decl`
//! - `FuncDef` -> `DeclKind::FunctionDecl`
//! - `Stmt`/`Block` -> `Stmt`/`Block`
//! - `Exp`/`LVal`/`Number` -> `Expr`
//!
//! 本阶段采用"解析时建符号表、推导类型"的融合方案：语法动作在
//! [`crate::builder`] 的辅助下完成名称解析、隐式转换、常量求值与初始化器展开。
//! 语义错误（未定义标识符、类型不匹配等）目前以 panic 形式报告；语法错误通过
//! `Result` 返回。

use sysyust_ast::ast_type::TypeId;
use sysyust_ast::ast_util::{Ident, Span, P};
use sysyust_ast::node::{BinaryOpKind, Block, Decl, Expr, Stmt, UnaryOpKind};
use sysyust_ast::Program;

use crate::builder::{self, InitNode};
use crate::context::{Context, Diagnostic};

fn int_with_radix(digits: &str, radix: u32) -> Result<i64, &'static str> {
    i64::from_str_radix(digits, radix).map_err(|_| "integer literal out of range")
}

/// 解析十进制浮点常量文本。
///
/// C 允许 `1.`、`.5`、`1.e3` 等写法，而 Rust 的 `f32::from_str` 不保证全部接受，
/// 因此先把文本规范化为 `1.0`、`0.5`、`1.0e3`。
fn parse_decimal_float(text: &str) -> Result<f32, &'static str> {
    let mut normalized = text.to_string();
    if normalized.starts_with('.') {
        normalized.insert(0, '0');
    }
    if normalized.ends_with('.') {
        normalized.push('0');
    }
    if let Some(pos) = normalized.find(['e', 'E']) {
        if normalized[..pos].ends_with('.') {
            normalized.insert(pos, '0');
        }
    }
    normalized
        .parse::<f32>()
        .map_err(|_| "invalid float literal")
}

/// 解析十六进制浮点常量文本（形如 `0x1.921fb6p+1`、`0x.AP-3`）。
fn parse_hex_float(text: &str) -> Result<f32, &'static str> {
    let body = &text[2..];
    let (mantissa, exponent) = body.split_once(['p', 'P']).ok_or("invalid float literal")?;
    let exponent: i32 = exponent.parse().map_err(|_| "invalid float literal")?;

    let (integer, fraction) = match mantissa.split_once('.') {
        Some((integer, fraction)) => (integer, fraction),
        None => (mantissa, ""),
    };

    let mut value = 0.0_f64;
    for ch in integer.chars() {
        value = value * 16.0 + f64::from(ch.to_digit(16).ok_or("invalid float literal")?);
    }
    let mut place = 1.0 / 16.0;
    for ch in fraction.chars() {
        value += f64::from(ch.to_digit(16).ok_or("invalid float literal")?) * place;
        place /= 16.0;
    }

    Ok((value * 2.0_f64.powi(exponent)) as f32)
}

use std::fmt;

/// 解析错误，可能包含多条语法/语义诊断。
///
/// 说明：rust-peg 的入口规则在失败时会为了生成错误信息再解析一遍，而本解析器
/// 的动作有副作用（建符号表），因此这里改用"永远成功 + 返回解析进度"的入口规则，
/// 由 [`parse`] 统一报告错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub diagnostics: Vec<Diagnostic>,
}

impl ParseError {
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn message(&self) -> String {
        self.diagnostics
            .iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for ParseError {}

/// 解析整个 SysY 源文件。
pub fn parse(source: &str) -> Result<Program, ParseError> {
    let mut context = Context::new();
    context.set_source(source);
    let (end, item_count) = sysy::translate_unit(source, &mut context)
        .expect("the entry rule is total and never fails");
    let mut diagnostics = context.take_diagnostics();
    if item_count == 0 || end != source.len() {
        let offset = if item_count == 0 { 0 } else { end };
        let span = context.span(offset, offset);
        diagnostics.push(Diagnostic {
            span,
            message: "unexpected token".to_string(),
        });
    }
    if !diagnostics.is_empty() {
        return Err(ParseError { diagnostics });
    }

    let program = context.into_program();
    if let Err(errors) = program.validate() {
        let diagnostics = errors
            .into_iter()
            .map(|message| Diagnostic {
                span: sysyust_ast::ast_util::Span::default(),
                message,
            })
            .collect();
        return Err(ParseError { diagnostics });
    }
    if let Err(issues) = program.validate_semantics() {
        let diagnostics = issues
            .into_iter()
            .map(|issue| Diagnostic {
                span: issue.span,
                message: issue.message,
            })
            .collect();
        return Err(ParseError { diagnostics });
    }
    Ok(program)
}

peg::parser! {
    pub grammar sysy(ctx: &mut Context) for str {
        // -- 空白与注释 -----------------------------------------------------

        rule whitespace() = quiet!{[' ' | '\t' | '\r' | '\n' | '\u{b}' | '\u{c}']+}

        /// 行注释：`//` 到行尾，不包含换行符。文件末尾没有换行符也合法。
        #[no_eof]
        pub rule line_comment() = "//" (!['\n'] [_])*

        /// 块注释：`/* ... */`，不支持嵌套。
        #[no_eof]
        pub rule block_comment() = "/*" (!"*/" [_])* "*/"

        #[no_eof]
        pub rule comment() = line_comment() / block_comment()

        rule skip() = (whitespace() / comment())*

        // -- 标识符与关键字 -------------------------------------------------

        rule ident_start() = ['a'..='z' | 'A'..='Z' | '_']
        rule ident_continue() = ['a'..='z' | 'A'..='Z' | '_' | '0'..='9']

        /// 标识符。
        #[no_eof]
        pub rule ident() -> Ident
            = i:$(ident_start() ident_continue()*) { i.to_string() }

        rule keyword_token()
            = ("const" / "int" / "float" / "void" / "if" / "else" / "while" / "break" / "continue" / "return")
              !ident_continue()

        /// 保留字。
        #[no_eof]
        pub rule keyword() -> &'input str
            = k:$("const" / "int" / "float" / "void" / "if" / "else" / "while" / "break" / "continue" / "return")
              !ident_continue() { k }

        /// 标识符（拒绝保留字），并返回其源码区间。
        rule ident_span() -> (Ident, Span)
            = !keyword_token() start:position!() i:$(ident_start() ident_continue()*) end:position!() skip()
              { (i.to_string(), ctx.span(start, end)) }

        rule kw_const() = "const" !ident_continue() skip()
        rule kw_int() = "int" !ident_continue() skip()
        rule kw_float() = "float" !ident_continue() skip()
        rule kw_void() = "void" !ident_continue() skip()
        rule kw_if() = "if" !ident_continue() skip()
        rule kw_else() = "else" !ident_continue() skip()
        rule kw_while() = "while" !ident_continue() skip()
        rule kw_break() = "break" !ident_continue() skip()
        rule kw_continue() = "continue" !ident_continue() skip()
        rule kw_return() = "return" !ident_continue() skip()

        rule lp() = "(" skip()
        rule rp() = ")" skip()
        rule lbrace() = "{" skip()
        rule rbrace() = "}" skip()
        rule semi() = ";" skip()
        rule comma() = "," skip()
        rule equals() = "=" skip()

        // -- 整数/浮点常量 ---------------------------------------------------

        rule decimal_const() -> i64
            = n:$(['1'..='9'] ['0'..='9']*) {?
                n.parse::<i64>().map_err(|_| "integer literal out of range")
            }

        rule octal_const() -> i64
            = n:$("0" ['0'..='7']*) !['0'..='9'] {?
                if n.len() == 1 {
                    Ok(0)
                } else {
                    int_with_radix(&n[1..], 8)
                }
            }

        rule hexadecimal_const() -> i64
            = n:$("0" ['x' | 'X'] ['0'..='9' | 'a'..='f' | 'A'..='F']+) {?
                int_with_radix(&n[2..], 16)
            }

        /// 整型常量后缀（按规范忽略）。C 的后缀包括 u/U、l/L、ll/LL 及其组合。
        rule integer_suffix() = ['u' | 'U' | 'l' | 'L']*

        /// 整数常量：十进制、八进制或十六进制。
        #[no_eof]
        pub rule int_const() -> i64
            = v:(hexadecimal_const() / octal_const() / decimal_const())
              integer_suffix() !ident_continue() !['.'] { v }

        rule digits() = ['0'..='9']+
        rule hex_digits() = ['0'..='9' | 'a'..='f' | 'A'..='F']+
        rule decimal_exponent() = ['e' | 'E'] ['+' | '-']? digits()
        rule binary_exponent() = ['p' | 'P'] ['+' | '-']? digits()
        rule float_suffix() = ['f' | 'F' | 'l' | 'L']?

        rule decimal_float_text() -> &'input str
            = $(['0'..='9']+ "." ['0'..='9']* decimal_exponent()?)
            / $("." ['0'..='9']+ decimal_exponent()?)
            / $(['0'..='9']+ decimal_exponent())

        rule hex_float_text() -> &'input str
            = $("0" ['x' | 'X'] hex_digits() "." hex_digits()? binary_exponent())
            / $("0" ['x' | 'X'] "." hex_digits() binary_exponent())
            / $("0" ['x' | 'X'] hex_digits() binary_exponent())

        /// 浮点常量：十进制或十六进制，后缀（f/F/l/L）按规范忽略。
        #[no_eof]
        pub rule float_const() -> f32
            = n:decimal_float_text() float_suffix() !ident_continue() !['.'] {? parse_decimal_float(n) }
            / n:hex_float_text() float_suffix() !ident_continue() !['.'] {? parse_hex_float(n) }

        rule int_lit() -> P<Expr>
            = start:position!() n:int_const() end:position!() skip()
              { builder::int_literal(ctx, ctx.span(start, end), n) }

        rule float_lit() -> P<Expr>
            = start:position!() n:float_const() end:position!() skip()
              { builder::float_literal(ctx, ctx.span(start, end), n) }

        rule number() -> P<Expr> = float_lit() / int_lit()

        // -- 类型 ------------------------------------------------------------

        rule btype() -> TypeId
            = kw_int() { ctx.int_type() }
            / kw_float() { ctx.float_type() }

        rule func_type() -> TypeId
            = kw_void() { ctx.void_type() }
            / btype()

        // -- 表达式 ----------------------------------------------------------

        rule op_lor() = "||" skip()
        rule op_land() = "&&" skip()
        rule op_eq() -> BinaryOpKind = "==" skip() { BinaryOpKind::Eq } / "!=" skip() { BinaryOpKind::Neq }
        rule op_rel() -> BinaryOpKind
            = "<=" skip() { BinaryOpKind::Leq }
            / ">=" skip() { BinaryOpKind::Geq }
            / "<" skip() { BinaryOpKind::Lt }
            / ">" skip() { BinaryOpKind::Gt }
        rule op_add() -> BinaryOpKind = "+" skip() { BinaryOpKind::Add } / "-" skip() { BinaryOpKind::Sub }
        rule op_mul() -> BinaryOpKind
            = "*" skip() { BinaryOpKind::Mul }
            / "/" skip() { BinaryOpKind::Div }
            / "%" skip() { BinaryOpKind::Mod }
        rule unary_op() -> UnaryOpKind
            = "+" skip() { UnaryOpKind::Plus }
            / "-" skip() { UnaryOpKind::Neg }
            / "!" skip() { UnaryOpKind::Not }

        rule expr() -> P<Expr> = lor_exp()

        rule lor_exp() -> P<Expr>
            = lhs:land_exp() rest:(op_lor() rhs:land_exp() { rhs })*
              { rest.into_iter().fold(lhs, |lhs, rhs| builder::binary(ctx, BinaryOpKind::Or, lhs, rhs)) }

        rule land_exp() -> P<Expr>
            = lhs:eq_exp() rest:(op_land() rhs:eq_exp() { rhs })*
              { rest.into_iter().fold(lhs, |lhs, rhs| builder::binary(ctx, BinaryOpKind::And, lhs, rhs)) }

        rule eq_exp() -> P<Expr>
            = lhs:rel_exp() rest:(op:op_eq() rhs:rel_exp() { (op, rhs) })*
              { rest.into_iter().fold(lhs, |lhs, (op, rhs)| builder::binary(ctx, op, lhs, rhs)) }

        rule rel_exp() -> P<Expr>
            = lhs:add_exp() rest:(op:op_rel() rhs:add_exp() { (op, rhs) })*
              { rest.into_iter().fold(lhs, |lhs, (op, rhs)| builder::binary(ctx, op, lhs, rhs)) }

        rule add_exp() -> P<Expr>
            = lhs:mul_exp() rest:(op:op_add() rhs:mul_exp() { (op, rhs) })*
              { rest.into_iter().fold(lhs, |lhs, (op, rhs)| builder::binary(ctx, op, lhs, rhs)) }

        rule mul_exp() -> P<Expr>
            = lhs:unary_exp() rest:(op:op_mul() rhs:unary_exp() { (op, rhs) })*
              { rest.into_iter().fold(lhs, |lhs, (op, rhs)| builder::binary(ctx, op, lhs, rhs)) }

        rule unary_exp() -> P<Expr>
            = start:position!() op:unary_op() operand:unary_exp()
              { let span = ctx.span(start, operand.span.end.offset); builder::unary(ctx, op, operand, span) }
            / call()
            / primary_exp()

        rule primary_exp() -> P<Expr>
            = lp() e:expr() rp() { e }
            / number()
            / lval()

        rule arg_list() -> Vec<P<Expr>>
            = first:expr() rest:(comma() argument:expr() { argument })*
              { let mut args = vec![first]; args.extend(rest); args }

        rule call() -> P<Expr>
            = start:position!() name:ident_span() lp() args:arg_list()? ")" end:position!() skip()
              { builder::call(ctx, name, args.unwrap_or_default(), ctx.span(start, end)) }

        rule lval() -> P<Expr>
            = name:ident_span() indices:("[" skip() index:expr() "]" skip() { index })*
              { builder::lval(ctx, name, indices) }

        // -- 语句 ------------------------------------------------------------

        rule stmt() -> P<Stmt>
            = stmt_block()
            / stmt_if()
            / stmt_while()
            / stmt_break()
            / stmt_continue()
            / stmt_return()
            / stmt_simple()

        rule stmt_block() -> P<Stmt>
            = block:block() { builder::block_stmt(ctx, block) }

        rule stmt_if() -> P<Stmt>
            = start:position!() kw_if() lp() condition:expr() rp() then_branch:stmt()
              else_branch:(kw_else() else_stmt:stmt() { else_stmt })?
              end:position!()
              { builder::if_stmt(ctx, ctx.span(start, end), condition, then_branch, else_branch) }

        rule stmt_while() -> P<Stmt>
            = start:position!() kw_while() lp() condition:expr() rp() body:stmt() end:position!()
              { builder::while_stmt(ctx, ctx.span(start, end), condition, body) }

        rule stmt_break() -> P<Stmt>
            = start:position!() kw_break() semi() end:position!()
              { builder::break_stmt(ctx, ctx.span(start, end)) }

        rule stmt_continue() -> P<Stmt>
            = start:position!() kw_continue() semi() end:position!()
              { builder::continue_stmt(ctx, ctx.span(start, end)) }

        rule stmt_return() -> P<Stmt>
            = start:position!() kw_return() value:expr()? semi() end:position!()
              { builder::return_stmt(ctx, ctx.span(start, end), value) }

        rule stmt_simple() -> P<Stmt>
            = start:position!() value:expr()? assignment:(equals() assigned:expr() { assigned })? semi() end:position!()
              { builder::simple_stmt(ctx, ctx.span(start, end), value, assignment) }

        // -- 语句块与声明 -----------------------------------------------------

        rule block_open() = lbrace() { ctx.push_scope(); }

        rule block_close()
            = rbrace() { ctx.pop_scope(); }

        rule block() -> P<Block>
            = start:position!() block_open() items:block_item()* block_close() end:position!()
              { P::new(Block { span: ctx.span(start, end), stmts: items.into_iter().flatten().collect() }) }

        rule block_item() -> Vec<P<Stmt>>
            = d:decl()
              { d.into_iter().map(|decl| builder::decl_stmt(ctx, decl)).collect() }
            / s:stmt() { vec![s] }

        rule dims() -> Vec<P<Expr>>
            = ("[" skip() dimension:expr() "]" skip() { dimension })*

        rule init_items() -> Vec<InitNode>
            = first:init_val() rest:(comma() item:init_val() { item })*
              { let mut items = vec![first]; items.extend(rest); items }

        rule init_val() -> InitNode
            = value:expr() { InitNode::Expr(value) }
            / start:position!() lbrace() items:init_items()? rbrace() end:position!() skip()
              { InitNode::List(items.unwrap_or_default(), ctx.span(start, end)) }

        rule const_def_list(base: TypeId) -> Vec<P<Decl>>
            = first:const_def(base) rest:(comma() next:const_def(base) { next })*
              {
                  let mut defs = vec![first];
                  defs.extend(rest);
                  defs
              }

        rule const_def(base: TypeId) -> P<Decl>
            = start:position!() name:ident_span() dims:dims() equals() initializer:init_val() end:position!()
              { builder::variable_decl(ctx, ctx.span(start, end), base, name, dims, Some(initializer), true) }

        rule var_def_list(base: TypeId) -> Vec<P<Decl>>
            = first:var_def(base) rest:(comma() next:var_def(base) { next })*
              {
                  let mut defs = vec![first];
                  defs.extend(rest);
                  defs
              }

        rule var_def(base: TypeId) -> P<Decl>
            = start:position!() name:ident_span() dims:dims()
              initializer:(equals() value:init_val() { value })?
              end:position!()
              { builder::variable_decl(ctx, ctx.span(start, end), base, name, dims, initializer, false) }

        rule decl() -> Vec<P<Decl>>
            = kw_const() base:btype() defs:const_def_list(base) semi() { defs }
            / base:btype() defs:var_def_list(base) semi() { defs }

        // -- 函数 ------------------------------------------------------------

        rule param() -> P<Decl>
            = start:position!() base:btype() name:ident_span() "[" skip() "]" skip() dims:dims() end:position!()
              { builder::array_parameter(ctx, ctx.span(start, end), base, name, dims) }
            / start:position!() base:btype() name:ident_span() end:position!()
              { builder::scalar_parameter(ctx, ctx.span(start, end), base, name) }

        rule param_list() -> Vec<P<Decl>>
            = first:param() rest:(comma() next:param() { next })*
              {
                  let mut params = vec![first];
                  params.extend(rest);
                  params
              }

        rule func_head() -> ((Ident, Span), Vec<P<Decl>>, TypeId)
            = return_type:func_type() name:ident_span() lp() params:param_list()? rp()
              {
                  let params = params.unwrap_or_default();
                  let param_tys = params.iter().map(|param| param.ty).collect();
                  let function_ty = ctx.func_type(return_type, param_tys);
                  ctx.begin_function(name.0.clone(), function_ty, return_type);
                  ctx.push_scope();
                  for param in &params {
                      ctx.declare_local(param.clone());
                  }
                  (name, params, function_ty)
              }

        rule func_def()
            = start:position!() head:func_head() body:block() end:position!()
              {
                  let (name, params, function_ty) = head;
                  ctx.pop_scope();
                  let span = ctx.span(start, end);
                  let decl = builder::function_decl(
                      ctx,
                      builder::FunctionParts {
                          span,
                          ident: name.0,
                          params,
                          body,
                          ty: function_ty,
                      },
                  );
                  ctx.declare_global(decl.clone());
                  ctx.finish_function(decl);
              }

        // -- 编译单元 --------------------------------------------------------

        rule comp_unit_item() -> usize
            = func_def() { 1 }
            / d:decl() { for decl in d { ctx.add_unit_decl(decl); } 1 }

        /// 解析入口。
        ///
        /// 该规则总是成功：返回已解析到的字节位置和顶层项数，由 [`parse`] 判断是否
        /// 完整、合法。这样避免 rust-peg 在失败时用同一 `Context` 重复解析。
        #[no_eof]
        pub rule translate_unit() -> (usize, usize)
            = skip() items:comp_unit_item()* end:position!() { (end, items.len()) }
    }
}

#[cfg(test)]
mod tests {
    use super::sysy;
    use crate::context::Context;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "{actual} is not close to {expected}"
        );
    }

    #[test]
    fn identifiers_follow_the_spec() {
        let mut ctx = Context::new();
        assert_eq!(sysy::ident("abc_123", &mut ctx).unwrap(), "abc_123");
        assert_eq!(sysy::ident("_", &mut ctx).unwrap(), "_");
        assert!(sysy::ident("123abc", &mut ctx).is_err());
    }

    #[test]
    fn keywords_require_word_boundaries() {
        let mut ctx = Context::new();
        for keyword in [
            "const", "int", "float", "void", "if", "else", "while", "break", "continue", "return",
        ] {
            assert_eq!(sysy::keyword(keyword, &mut ctx).unwrap(), keyword);
        }
        // 国赛版没有 bool 关键字，且关键字要有词边界。
        assert!(sysy::keyword("intx", &mut ctx).is_err());
        assert!(sysy::keyword("bool", &mut ctx).is_err());
    }

    #[test]
    fn integer_constants_support_all_radixes() {
        let mut ctx = Context::new();
        assert_eq!(sysy::int_const("0", &mut ctx).unwrap(), 0);
        assert_eq!(sysy::int_const("123", &mut ctx).unwrap(), 123);
        assert_eq!(sysy::int_const("011", &mut ctx).unwrap(), 9);
        assert_eq!(sysy::int_const("0x1F", &mut ctx).unwrap(), 31);
        assert_eq!(sysy::int_const("0XFF", &mut ctx).unwrap(), 255);
        assert_eq!(
            sysy::int_const("2147483647", &mut ctx).unwrap(),
            i32::MAX as i64
        );
        // 后缀按规范忽略。
        assert_eq!(sysy::int_const("123u", &mut ctx).unwrap(), 123);
        assert_eq!(sysy::int_const("011L", &mut ctx).unwrap(), 9);
        assert_eq!(sysy::int_const("0x1fUL", &mut ctx).unwrap(), 31);
    }

    #[test]
    fn invalid_integer_constants_are_rejected() {
        let mut ctx = Context::new();
        assert!(sysy::int_const("08", &mut ctx).is_err());
        assert!(sysy::int_const("0x", &mut ctx).is_err());
        assert!(sysy::int_const("1e3", &mut ctx).is_err());
        assert!(sysy::int_const("1.0", &mut ctx).is_err());
        assert!(sysy::int_const("1.0f", &mut ctx).is_err());
        assert!(sysy::int_const("18446744073709551616", &mut ctx).is_err());
    }

    #[test]
    fn float_constants_follow_c_syntax() {
        let mut ctx = Context::new();
        assert_eq!(sysy::float_const("1.0", &mut ctx).unwrap(), 1.0);
        assert_eq!(sysy::float_const("1.", &mut ctx).unwrap(), 1.0);
        assert_eq!(sysy::float_const(".5", &mut ctx).unwrap(), 0.5);
        assert_eq!(sysy::float_const("1e3", &mut ctx).unwrap(), 1000.0);
        assert_eq!(sysy::float_const("1E+3", &mut ctx).unwrap(), 1000.0);
        assert_eq!(sysy::float_const("2.", &mut ctx).unwrap(), 2.0);
        // 后缀按规范忽略。
        assert_eq!(sysy::float_const("1.0f", &mut ctx).unwrap(), 1.0);
        assert_eq!(sysy::float_const("1.0L", &mut ctx).unwrap(), 1.0);
        // 官方测试用例中出现的形式。
        assert_close(
            sysy::float_const("03.141592653589793", &mut ctx).unwrap(),
            std::f32::consts::PI,
        );
        assert_close(
            sysy::float_const("0x1.921fb6p+1", &mut ctx).unwrap(),
            std::f32::consts::PI,
        );
        assert_eq!(sysy::float_const("0x.AP-3", &mut ctx).unwrap(), 0.078125);
        assert_eq!(sysy::float_const("0x1p3", &mut ctx).unwrap(), 8.0);
        assert_eq!(sysy::float_const(".33E+5", &mut ctx).unwrap(), 33000.0);
        assert_eq!(sysy::float_const("1e-6", &mut ctx).unwrap(), 1e-6);
    }

    #[test]
    fn invalid_float_constants_are_rejected() {
        let mut ctx = Context::new();
        assert!(sysy::float_const("1", &mut ctx).is_err());
        assert!(sysy::float_const("0x1", &mut ctx).is_err());
        assert!(sysy::float_const("0x1.8", &mut ctx).is_err());
        assert!(sysy::float_const("1.0x", &mut ctx).is_err());
        assert!(sysy::float_const("1e", &mut ctx).is_err());
        assert!(sysy::float_const("1.0.0", &mut ctx).is_err());
    }

    #[test]
    fn comments_end_at_the_spec_boundaries() {
        let mut ctx = Context::new();
        // 行注释不要求文件末尾有换行符。
        assert!(sysy::line_comment("// no newline at eof", &mut ctx).is_ok());
        // 行注释在换行符处结束（no_eof 规则允许留下后续输入）。
        assert!(sysy::line_comment("// line\nnext", &mut ctx).is_ok());
        assert!(sysy::block_comment("/* block\ncomment */", &mut ctx).is_ok());
        assert!(sysy::block_comment("/* unterminated", &mut ctx).is_err());
    }
}
