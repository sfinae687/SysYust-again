//! AST pretty 输出的 snapshot 测试，用来锁定文法优先级、初始化器展开和声明结构。

use sysyust_parser::parse;

fn pretty(source: &str) -> String {
    let program = parse(source).expect("source should parse");
    sysyust_ast::pretty::program(&program)
}

#[test]
fn expression_precedence_is_visible_in_the_tree() {
    let expected = "\
int main()
{
  int x = (1 + (2 * 3));
  x = (x + 1);
  return x;
}
";
    assert_eq!(
        pretty("int main() { int x = 1 + 2 * 3; x = x + 1; return x; }"),
        expected
    );
}

#[test]
fn initializer_list_is_flattened_and_padded() {
    let expected = "\
const int N = 3;
int a[4][2] = {1, 2, 3, 0, 5, 0, 7, 8};
int main()
{
  while ((N > 0)) {
    a[0][0] = (a[0][0] + 1);
    break;
  }
  return a[1][0];
}
";
    assert_eq!(
        pretty(
            "const int N = 3; int a[4][2] = {1, 2, {3}, {5}, 7, 8}; \
             int main() { while (N > 0) { a[0][0] = a[0][0] + 1; break; } return a[1][0]; }"
        ),
        expected
    );
}

#[test]
fn function_parameters_and_multi_declarators() {
    let expected = "\
int sum(int a[], int n)
{
  int i = 0;
  int s = 0;
  while ((i < n)) {
    s = (s + a[i]);
    i = (i + 1);
  }
  return s;
}
int main()
{
  int a[1] = {0};
  return sum(((ptr)a), 0);
}
";
    assert_eq!(
        pretty(
            "int sum(int a[], int n) { int i = 0, s = 0; \
             while (i < n) { s = s + a[i]; i = i + 1; } return s; } \
             int main() { int a[1] = {0}; return sum(a, 0); }"
        ),
        expected
    );
}
