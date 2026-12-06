//! 对完整 SysY 程序的解析测试（集成测试）。

use sysyust_ast::ast_type::{ConstValue, ValueType};
use sysyust_ast::ast_util::P;
use sysyust_ast::node::{Decl, DeclKind, ExprKind, Function, StmtKind};
use sysyust_parser::{parse, ParseOutput};

fn find_decl<'a>(output: &'a ParseOutput, name: &str) -> &'a P<Decl> {
    output
        .unit
        .iter()
        .find(|decl| decl.ident == name)
        .unwrap_or_else(|| panic!("declaration `{name}` not found"))
}

fn find_function<'a>(output: &'a ParseOutput, name: &str) -> &'a Function {
    match &find_decl(output, name).kind {
        DeclKind::FunctionDecl(function) => function,
        DeclKind::VariableDecl(_) => panic!("`{name}` is not a function"),
    }
}

fn const_int(output: &ParseOutput, name: &str) -> i32 {
    match &find_decl(output, name).const_value {
        Some(ConstValue::Int(value)) => *value,
        other => panic!("`{name}` is not an int constant: {other:?}"),
    }
}

fn const_float(output: &ParseOutput, name: &str) -> f32 {
    match &find_decl(output, name).const_value {
        Some(ConstValue::Float(value)) => *value,
        other => panic!("`{name}` is not a float constant: {other:?}"),
    }
}

fn function_body<'a>(output: &'a ParseOutput, name: &str) -> &'a P<sysyust_ast::node::Block> {
    find_function(output, name)
        .body
        .as_ref()
        .unwrap_or_else(|| panic!("function `{name}` has no body"))
}

#[test]
fn parses_minimal_main() {
    let output = parse("int main() { return 0; }").unwrap();
    assert_eq!(output.unit.len(), 1);
    let body = function_body(&output, "main");
    assert_eq!(body.stmts.len(), 1);
    match &body.stmts[0].kind {
        StmtKind::ReturnStmt(Some(expr)) => match expr.kind {
            ExprKind::IntLiteral(0) => {}
            _ => panic!("expected `return 0`"),
        },
        other => panic!("expected a return statement, got {other:?}"),
    }
}

#[test]
fn parses_globals_constants_and_keyword_free_arrays() {
    let source = r#"
        const int N = 3;
        const int M = N + 1;
        int g = 1;
        int a[M];
        float f = 1.5;
        int main() {
            int x = 2;
            x = x + 1;
            return x;
        }
    "#;
    let output = parse(source).unwrap();
    assert_eq!(output.unit.len(), 6);
    assert_eq!(const_int(&output, "N"), 3);
    assert_eq!(const_int(&output, "M"), 4);

    let a = find_decl(&output, "a");
    match &*a.ty {
        ValueType::Array(element, length) => {
            assert_eq!(*length, 4);
            assert!(matches!(&**element, ValueType::Int));
        }
        other => panic!("expected an int array, got {other:?}"),
    }

    let f = find_decl(&output, "f");
    assert!(matches!(&*f.ty, ValueType::Float));
}

#[test]
fn flattens_nested_initializers_in_row_major_order() {
    let source = r#"
        int a[4][2] = {1, 2, {3}, {5}, 7, 8};
        int main() {
            int b[2][3] = {{1, 2}, {3, 4}};
            return a[1][0] + b[0][1];
        }
    "#;
    let output = parse(source).unwrap();

    let a = find_decl(&output, "a");
    let initializer = match &a.kind {
        DeclKind::VariableDecl(Some(initializer)) => initializer,
        other => panic!("expected an initialized variable, got {other:?}"),
    };
    let elements = match &initializer.kind {
        ExprKind::InitList(elements) => elements,
        other => panic!("expected an init list, got {other:?}"),
    };
    let values: Vec<i64> = elements
        .iter()
        .map(|element| match element.kind {
            ExprKind::IntLiteral(value) => value,
            ref other => panic!("expected an int literal, got {other:?}"),
        })
        .collect();
    assert_eq!(values, vec![1, 2, 3, 0, 5, 0, 7, 8]);

    let body = function_body(&output, "main");
    let b_initializer = match &body.stmts[0].kind {
        StmtKind::DeclStmt(decl) => match &decl.kind {
            DeclKind::VariableDecl(Some(initializer)) => initializer,
            other => panic!("expected an initialized variable, got {other:?}"),
        },
        other => panic!("expected a declaration statement, got {other:?}"),
    };
    let elements = match &b_initializer.kind {
        ExprKind::InitList(elements) => elements,
        other => panic!("expected an init list, got {other:?}"),
    };
    let values: Vec<i64> = elements
        .iter()
        .map(|element| match element.kind {
            ExprKind::IntLiteral(value) => value,
            ref other => panic!("expected an int literal, got {other:?}"),
        })
        .collect();
    assert_eq!(values, vec![1, 2, 0, 3, 4, 0]);
}

#[test]
fn parses_the_official_float_testcase_shape() {
    let source = r#"
        const float RADIUS = 5.5, PI = 03.141592653589793, EPS = 1e-6;
        const float PI_HEX = 0x1.921fb6p+1, HEX2 = 0x.AP-3;
        const float FACT = -.33E+5, EVAL1 = PI * RADIUS * RADIUS, EVAL2 = 2 * PI_HEX * RADIUS;
        const int MAX = 1e9, TWO = 2.9, THREE = 3.2, FIVE = TWO + THREE;

        float float_abs(float x) {
            if (x < 0) return -x;
            return x;
        }

        float circle_area(int radius) {
            return (PI * radius * radius + (radius * radius) * PI) / 2;
        }

        int float_eq(float a, float b) {
            if (float_abs(a - b) < EPS) {
                return 1 * 2. / 2;
            } else {
                return 0;
            }
        }

        int main() {
            int i = 1, p = 0;
            float arr[10] = {1., 2};
            int len = getfarray(arr);
            while (i < MAX) {
                float input = getfloat();
                float area = PI * input * input, area_trunc = circle_area(input);
                arr[p] = arr[p] + input;
                putfloat(area);
                putch(32);
                putint(area_trunc);
                putch(10);
                i = i * - -1e1;
                p = p + 1;
            }
            putfarray(len, arr);
            return 0;
        }
    "#;
    let output = parse(source).unwrap();

    assert_eq!(const_int(&output, "MAX"), 1_000_000_000);
    assert_eq!(const_int(&output, "TWO"), 2);
    assert_eq!(const_int(&output, "THREE"), 3);
    assert_eq!(const_int(&output, "FIVE"), 5);
    assert!((const_float(&output, "PI") - std::f32::consts::PI).abs() < 1e-5);
    assert!((const_float(&output, "PI_HEX") - std::f32::consts::PI).abs() < 1e-5);
    assert_eq!(const_float(&output, "HEX2"), 0.078125);

    let expected_eval1 = const_float(&output, "PI")
        * const_float(&output, "RADIUS")
        * const_float(&output, "RADIUS");
    assert!((const_float(&output, "EVAL1") - expected_eval1).abs() < 1e-3);
    // 函数与数组初始化都已经过类型检查
    assert!(find_function(&output, "float_abs").body.is_some());
    assert!(find_function(&output, "circle_area").body.is_some());
    assert!(find_function(&output, "float_eq").body.is_some());
}

#[test]
fn parses_functions_with_array_parameters_and_recursion() {
    let source = r#"
        int fact(int n) {
            if (n <= 1) return 1;
            return n * fact(n - 1);
        }

        int sum(int a[], int n) {
            int i = 0, s = 0;
            while (i < n) {
                s = s + a[i];
                i = i + 1;
            }
            return s;
        }

        int main() {
            int a[3] = {1, 2, 3};
            int x = sum(a, 3);
            return fact(x);
        }
    "#;
    let output = parse(source).unwrap();

    let fact = find_function(&output, "fact");
    assert_eq!(fact.params.len(), 1);
    assert!(matches!(&*fact.params[0].ty, ValueType::Int));

    let sum = find_function(&output, "sum");
    assert_eq!(sum.params.len(), 2);
    match &*sum.params[0].ty {
        ValueType::Pointer(element) => assert!(matches!(&**element, ValueType::Int)),
        other => panic!("expected an int pointer parameter, got {other:?}"),
    }
    assert!(matches!(&*sum.params[1].ty, ValueType::Int));

    // 递归自引用应该在函数构造完成后被链接到函数声明。
    let fact_decl = find_decl(&output, "fact");
    let self_refs = output
        .context
        .ref_links()
        .values()
        .filter(|decl| P::ptr_eq(decl, fact_decl))
        .count();
    assert!(self_refs >= 1, "recursive call was not linked");
}

#[test]
fn parses_builtin_calls_and_void_functions() {
    let source = r#"
        void log(int value) {
            putint(value);
            putch(10);
            return;
        }

        int main() {
            log(getint());
            putfloat(getfloat());
            return 0;
        }
    "#;
    let output = parse(source).unwrap();
    assert!(find_function(&output, "log").body.is_some());
    assert!(find_function(&output, "main").body.is_some());
}

#[test]
fn const_arrays_can_be_used_in_constant_expressions() {
    let source = r#"
        const int a[2] = {3, 4};
        const int m[2][3] = {{1, 2, 3}, {4, 5, 6}};
        int b[a[1]];
        int c[m[1][2] + 1];
        const int d = m[0][2] * 2;
        int main() {
            return d;
        }
    "#;
    let output = parse(source).unwrap();

    match &*find_decl(&output, "b").ty {
        ValueType::Array(_, length) => assert_eq!(*length, 4),
        other => panic!("expected an int array, got {other:?}"),
    }
    match &*find_decl(&output, "c").ty {
        ValueType::Array(_, length) => assert_eq!(*length, 7),
        other => panic!("expected an int array, got {other:?}"),
    }
    assert_eq!(const_int(&output, "d"), 6);
}

#[test]
fn parses_dangling_else_and_local_scopes() {
    let source = r#"
        int main() {
            int x = 0;
            if (x) if (x) x = 1; else x = 2;
            {
                int x = 3;
                x = x + 1;
            }
            return x;
        }
    "#;
    let output = parse(source).unwrap();
    let body = function_body(&output, "main");
    assert!(matches!(&body.stmts[1].kind, StmtKind::IfStmt { .. }));
    assert!(matches!(&body.stmts[2].kind, StmtKind::BlockStmt(_)));
}

#[test]
fn tracks_line_and_column_spans() {
    let source = "int main() {\n  return 0;\n}\n";
    let output = parse(source).unwrap();
    let body = function_body(&output, "main");
    let span = body.stmts[0].span;
    assert_eq!(span.start.line, 2);
    assert_eq!(span.start.column, 3);
}

#[test]
fn reports_syntax_errors() {
    assert!(parse("").is_err());
    assert!(parse("int main() { return 0 }").is_err());
    assert!(parse("int main() { int x = ; return 0; }").is_err());
    assert!(parse("int main() { return 0; } trailing").is_err());
}

#[test]
#[should_panic]
fn rejects_undefined_identifier() {
    let _ = parse("int main() { return x; }");
}

#[test]
#[should_panic]
fn rejects_assignment_to_a_constant() {
    let _ = parse("const int X = 1; int main() { X = 2; return 0; }");
}
