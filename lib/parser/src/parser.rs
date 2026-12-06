//! SysY2022 词法规则与后续语法分析入口。
//!
//! 本阶段按国赛 SysY2022 规范校准词法：
//! - 基本类型为 `int`/`float`，函数返回类型为 `void`/`int`/`float`；
//! - 整数常量支持十进制、八进制、十六进制，后缀按规范忽略；
//! - 浮点常量支持 C 风格的十进制写法（含指数、后缀）以及十六进制浮点常量
//!   （如 `0x1.921fb6p+1`、`0x.AP-3`）；
//! - `//` 注释到行尾结束（文件末尾没有换行符也合法）；
//! - 关键字匹配带词边界，避免把 `intx` 当成关键字。
//!
//! 语法规则（`CompUnit`/`Decl`/`Stmt`/`Exp` 等）将在后续补充，
//! 解析时通过 `Context` 完成作用域与引用登记。

use sysyust_ast::ast_util::Ident;
use sysyust_ast::context::Context;

/// 按给定进制解析整数常量文本。范围检查留给语义分析（`int` 为 32 位）。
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

peg::parser! {
    pub grammar sysy(ctx: &mut Context) for str {
        // -- 空白与注释 -----------------------------------------------------

        /// 行注释：`//` 到行尾，不包含换行符。文件末尾没有换行符也合法。
        #[no_eof]
        pub rule line_comment() = "//" (!['\n'] [_])*

        /// 块注释：`/* ... */`，不支持嵌套。
        #[no_eof]
        pub rule block_comment() = "/*" (!"*/" [_])* "*/"

        #[no_eof]
        pub rule comment() = line_comment() / block_comment()

        rule whitespace() = quiet!{[' ' | '\t' | '\r' | '\n' | '\u{b}' | '\u{c}']+}
        rule _() = (whitespace() / comment())*

        // -- 标识符与关键字 -------------------------------------------------

        rule ident_start() = ['a'..='z' | 'A'..='Z' | '_']
        rule ident_continue() = ['a'..='z' | 'A'..='Z' | '_' | '0'..='9']

        /// 标识符。
        #[no_eof]
        pub rule ident() -> Ident
            = i:$(ident_start() ident_continue()*) { i.to_string() }

        /// 保留字。匹配后要求关键字边界，避免 `intx` 被识别成 `int`。
        #[no_eof]
        pub rule keyword() -> &'input str
            = k:$("const" / "int" / "float" / "void" / "if" / "else" / "while" / "break" / "continue" / "return")
              !ident_continue() { k }

        // -- 整数常量 -------------------------------------------------------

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
        ///
        /// 末尾的边界检查避免 `intx`、`1.0` 之类被当成"整数前缀"接受。
        #[no_eof]
        pub rule int_const() -> i64
            = v:(hexadecimal_const() / octal_const() / decimal_const())
              integer_suffix() !ident_continue() !['.'] { v }

        // -- 浮点常量 -------------------------------------------------------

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
    }
}

#[cfg(test)]
mod tests {
    use super::sysy;
    use sysyust_ast::context::Context;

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
