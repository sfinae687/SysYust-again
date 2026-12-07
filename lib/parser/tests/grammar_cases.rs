//! 文法层面的正/反例矩阵。
//!
//! 这些用例按语法特性组织，用来锁定 parser 的边界行为；完整程序的测试在
//! `programs.rs`，词法规则的单测在 `parser.rs`。
//!
//! 说明：当前语义错误（未定义标识符、类型错误等）以 panic 报告，因此下面把
//! "语法错误"（应返回 `Err`）和"语义错误"（应 panic）分开测试。

use sysyust_parser::parse;

/// 合法的完整程序（解析应成功）。
fn valid_cases() -> Vec<(&'static str, &'static str)> {
    vec![
        ("minimal_main", "int main() { return 0; }"),
        ("empty_main", "int main() {}"),
        (
            "empty_statements",
            "int main() { ; ; ; return 0; }",
        ),
        (
            "nested_blocks_shadowing",
            "int main() { int x = 1; { int x = 2; { int x = 3; x = x + 1; } } return x; }",
        ),
        (
            "dangling_else",
            "int main() { int x = 0; if (x) if (x) x = 1; else x = 2; return x; }",
        ),
        (
            "else_if_chain",
            "int main() { int x = 0; if (x == 0) x = 1; else if (x == 1) x = 2; else x = 3; return x; }",
        ),
        (
            "while_single_statement",
            "int main() { int i = 0; while (i < 10) i = i + 1; return i; }",
        ),
        (
            "break_and_continue",
            "int main() { int i = 0; while (i < 10) { i = i + 1; if (i % 2 == 0) continue; if (i > 7) break; } return i; }",
        ),
        (
            "operator_precedence",
            "int main() { return 1 + 2 * 3 - 4 / 2 % 3; }",
        ),
        (
            "logical_short_circuit",
            "int main() { return 1 && 0 || 1; }",
        ),
        (
            "unary_operators",
            "int main() { int x = 2; return - -x + !0 + +1; }",
        ),
        (
            "assignment_vs_expr_stmt",
            "int main() { int a = 1; int b = 2; a = b; a + b; return a; }",
        ),
        (
            "multiple_declarators",
            "int g1 = 1, g2, g3[2] = {2, 3}; int main() { int x = 1, y, z[2] = {1, 2}; return g1 + x; }",
        ),
        (
            "const_expr_dimensions",
            "const int N = 2; int a[N + 1][N * 2]; int main() { return a[0][0]; }",
        ),
        (
            "const_array_in_dimension",
            "const int A[2] = {3, 4}; int b[A[1]]; int main() { return b[0]; }",
        ),
        (
            "brace_elision_init",
            "int a[2][3] = {1, 2, 3, 4, 5, 6}; int b[2][3] = {{1, 2}, {3, 4}}; int c[2][3][4] = {1, 2, 3, 4, {5}, {}}; int main() { return a[1][2] + b[1][1] + c[0][1][0]; }",
        ),
        (
            "empty_init_and_scalar_brace",
            "int a[2] = {}; int main() { int b[2] = {}; int x = {1}; return x; }",
        ),
        (
            "int_literal_radix_and_suffix",
            "int a = 0x1fUL, b = 077u, c = 123L; int main() { return a + b + c; }",
        ),
        (
            "float_literal_forms",
            "const float PI = 0x1.921fb6p+1; float f = 1.5e-2; float g = .5; float h = 2.; float i = 1.0f; int main() { return 0; }",
        ),
        (
            "float_conditions",
            "int main() { if (1.5) return 1; while (0.0) { } return 0; }",
        ),
        (
            "functions_arrays_and_recursion",
            "int sum(int a[], int n) { int i = 0, s = 0; while (i < n) { s = s + a[i]; i = i + 1; } return s; } \
             int fact(int n) { if (n <= 1) return 1; return n * fact(n - 1); } \
             int mat(int a[][3]) { return a[1][2]; } \
             int main() { int a[3] = {1, 2, 3}; int m[2][3] = {{1, 2, 3}, {4, 5, 6}}; return sum(a, 3) + fact(4) + mat(m); }",
        ),
        (
            "array_decay_to_1d_parameter",
            "int first(int a[]) { return a[0]; } int main() { int m[2][3]; return first(m); }",
        ),
        (
            "void_function",
            "void p(int x) { putint(x); return; } int main() { p(1); putch(10); return 0; }",
        ),
        (
            "builtin_calls",
            "int main() { putint(getint()); putfloat(getfloat()); putch(32); return 0; }",
        ),
        (
            "comments_and_whitespace",
            "// leading comment\nint /* inline */ main( ) { // body\n  return 0; // trailing\n}\n// eof without newline",
        ),
    ]
}

/// 语法错误（解析应返回 `Err`）。
fn syntax_error_cases() -> Vec<(&'static str, &'static str)> {
    vec![
        ("empty_file", ""),
        ("comment_only", "// just a comment"),
        ("missing_semicolon", "int main() { return 0 }"),
        ("missing_brace", "int main() { return 0;"),
        ("missing_paren", "int main( { return 0; }"),
        ("trailing_garbage", "int main() { return 0; } trailing"),
        ("top_level_statement", "x = 1; int main() { return 0; }"),
        ("top_level_return", "return 0;"),
        (
            "struct_type",
            "struct S { int x; }; int main() { return 0; }",
        ),
        ("bool_type", "bool b; int main() { return 0; }"),
        ("string_literal", "int main() { return \"str\"; }"),
        ("bad_octal_literal", "int main() { return 08; }"),
        ("bad_hex_literal", "int main() { return 0x; }"),
        ("unterminated_block_comment", "int main() { return 0; } /*"),
        ("missing_initializer", "int main() { int x = ; return 0; }"),
        (
            "trailing_comma_in_init",
            "int main() { int a[2] = {1, 2,}; return 0; }",
        ),
        (
            "declaration_as_if_body",
            "int main() { if (1) int y; return 0; }",
        ),
        (
            "chained_assignment",
            "int main() { int a, b; a = b = 1; return 0; }",
        ),
        (
            "array_param_first_dim_must_be_empty",
            "int f(int a[3]) { return 0; } int main() { return 0; }",
        ),
        (
            "global_array_without_dimension",
            "int a[]; int main() { return 0; }",
        ),
        (
            "missing_comma_between_declarators",
            "int a b; int main() { return 0; }",
        ),
        (
            "const_without_initializer",
            "const int a; int main() { return 0; }",
        ),
        (
            "missing_while_condition",
            "int main() { while () ; return 0; }",
        ),
        ("missing_else_statement", "int main() { if (1) ; else }"),
    ]
}

/// 语法上合法、但应产生语义诊断的用例。
fn semantic_error_cases() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        (
            "undefined_identifier",
            "int main() { return x; }",
            "undefined identifier",
        ),
        (
            "duplicate_global_definition",
            "int x; int x; int main() { return 0; }",
            "duplicate variable",
        ),
        (
            "duplicate_local_definition",
            "int main() { int x; int x; return 0; }",
            "duplicate variable",
        ),
        (
            "assignment_to_const",
            "const int X = 1; int main() { X = 2; return 0; }",
            "cannot assign to constant",
        ),
        (
            "wrong_argument_count",
            "int f(int a) { return a; } int main() { return f(); }",
            "expects 1 argument",
        ),
        (
            "array_to_scalar",
            "int main() { int a[2]; int b = a; return 0; }",
            "cannot implicitly convert",
        ),
        (
            "void_return_value",
            "void f() { return 1; } int main() { f(); return 0; }",
            "void",
        ),
        (
            "negative_array_length",
            "int a[-1]; int main() { return 0; }",
            "non-negative",
        ),
        (
            "non_constant_global_initializer",
            "int f() { return 1; } int g = f(); int main() { return 0; }",
            "not a compile-time constant",
        ),
        ("missing_main", "int f() { return 0; }", "main"),
        (
            "main_with_parameters",
            "int main(int x) { return x; }",
            "must not take parameters",
        ),
        ("void_main", "void main() { }", "must return `int`"),
        (
            "break_outside_loop",
            "int main() { break; return 0; }",
            "only allowed inside a loop",
        ),
        (
            "continue_outside_loop",
            "int main() { continue; return 0; }",
            "only allowed inside a loop",
        ),
    ]
}

#[test]
fn accepts_valid_programs() {
    for (name, source) in valid_cases() {
        if let Err(error) = parse(source) {
            panic!("`{name}` should parse, but failed: {error}");
        }
    }
}

#[test]
fn rejects_syntax_errors() {
    for (name, source) in syntax_error_cases() {
        if parse(source).is_ok() {
            panic!("`{name}` is invalid syntax but parsed successfully");
        }
    }
}

#[test]
fn reports_semantic_errors() {
    for (name, source, expected) in semantic_error_cases() {
        let error = match parse(source) {
            Ok(_) => panic!("`{name}` should be rejected"),
            Err(error) => error,
        };
        let message = error.message();
        assert!(
            message.contains(expected),
            "`{name}` diagnostic should contain `{expected}`, got `{message}`"
        );
    }
}

#[test]
fn collects_multiple_diagnostics_without_panicking() {
    let error = parse("int main() { int x; int x; y = 1; return z; }").unwrap_err();
    assert!(
        error.diagnostics().len() >= 2,
        "expected multiple diagnostics, got {error}"
    );
    let message = error.message();
    assert!(message.contains("duplicate variable"), "{message}");
    assert!(message.contains("undefined identifier"), "{message}");
}

#[test]
fn syntax_errors_have_source_locations() {
    let error = parse("int main() { return 0; ").unwrap_err();
    let diagnostic = error.diagnostics().last().expect("a diagnostic");
    assert_eq!(diagnostic.span.start.line, 1);
    assert!(!error.message().is_empty());
}
