# SysYust-again

上一世，我们手搓编译器，中道崩殂。这一世，我们携三十分钟静态分析功力重生归来，定要教那 CPU 流水线为我们倒转（这次真的 Rust 了。）

## 项目结构概述

项目组织为一个 Cargo Workspace，位于顶层的 package 是编译器的驱动程序，其余辅助库位于 `lib` 目录下。

- `util` 通用工具
- `ast` AST 表示（类型、节点、作用域）
- `parser` 解析器
- `interpreter` 解释器
- `ir` IR 表示
- `ir_emitter` AST → IR 转换
- `codegen` 代码生成器

## 语言规范

目标语言为国赛 **SysY2022**（支持 `int`/`float` 基本类型、多维数组、`const` 常量以及隐式 int/float 转换）。

- [SysY2022 语言定义（官方 V1）](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/raw/main/SysY2022%E8%AF%AD%E8%A8%80%E5%AE%9A%E4%B9%89-V1.pdf)
- [SysY2022 运行时库（官方 V1）](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/raw/main/SysY2022%E8%BF%90%E8%A1%8C%E6%97%B6%E5%BA%93-V1.pdf)
- [官方公开样例与运行时库](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/tree/main/%E5%85%AC%E5%BC%80%E6%A0%B7%E4%BE%8B%E4%B8%8E%E8%BF%90%E8%A1%8C%E6%97%B6%E5%BA%93)

运行时库函数已在 `Context` 中预声明（`getfloat`/`putfloat`/`getfarray`/`putfarray` 等）。
`putf` 是带格式字符串的可变参数函数，而 SysY 文法本身没有字符串字面量，因此暂不预声明。

## 当前进度

- [x] AST 数据结构（类型、声明、语句、表达式、作用域）
- [x] 词法分析 + 完整 SysY2022 文法解析
- [x] AST 构造：名称解析、类型推导、隐式 int/float 转换、常量求值、初始化器展开、函数递归引用
- [ ] 语义检查收尾（`main` 校验、`break`/`continue` 位置、缺失 `return` 等）
- [ ] IR / 解释器 / RISC-V 后端

> 解析器已对官方公开样例与运行时库中的 258 个 `.sy` 文件完成解析校验（全部通过）。

## 用法

`sysyust_parser::parse` 接受完整源文件并返回 `ParseOutput`：

```rust
let output = sysyust_parser::parse(source)?;
// output.unit: TranslateUnit（顶层声明/函数）
// output.context: 作用域、引用链接、内建函数、常量值
```

语法错误通过 `ParseError` 返回；当前语义错误（未定义标识符、类型不匹配、重复定义等）
以 panic 形式报告。

## 测试

```sh
# 单元/集成测试
cargo test --workspace

# 对一批 .sy 文件做"只解析"冒烟测试（目录会递归遍历）
cargo run -p sysyust_parser --example parse_files -- path/to/testcases
```

仓库内测试：

- `lib/parser/src/parser.rs`：词法规则单测
- `lib/parser/tests/programs.rs`：完整程序解析 + AST 构造
- `lib/parser/tests/grammar_cases.rs`：文法正/反例矩阵（含语义错误用例）

推荐的公开测试集：

- [国赛 SysY2022 官方公开样例与运行时库](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/tree/main/%E5%85%AC%E5%BC%80%E6%A0%B7%E4%BE%8B%E4%B8%8E%E8%BF%90%E8%A1%8C%E6%97%B6%E5%BA%93)：functional / hidden_functional / performance / final_performance，覆盖 int+float，最适合本项目的 parser 冒烟测试
- [PKU compiler-dev-test-cases](https://github.com/pku-minic/compiler-dev-test-cases)：按 lv1–lv9 分级的课程版 SysY 用例，适合按文法特性递进测试（课程版是 int-only 子集）
- [pku-minic/open-test-cases](https://github.com/pku-minic/open-test-cases)
- [jokerwyt/sysy-testsuit-collection](https://github.com/jokerwyt/sysy-testsuit-collection)：约 467 个 lvX 用例

官方用例体积较大，不提交进仓库，建议按需下载到本地后再用 `parse_files` 跑解析冒烟测试。


