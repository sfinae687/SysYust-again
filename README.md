# SysYust-again

上一世，我们手搓编译器，中道崩殂。这一世，我们携三十分钟静态分析功力重生归来，定要教那 CPU 流水线为我们倒转（这次真的 Rust 了。）

## 项目结构概述

项目组织为一个 Cargo Workspace，位于顶层的 package 是编译器的驱动程序，其余辅助库位于 `lib` 目录下。

- `util` 通用工具
- `ast` 纯 AST 表示（`TypeId`/`TypeTable` 类型驻留、节点、常量值、`Program`、常量求值、pretty）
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

运行时库函数已在 parser 的 `ParseState` 中预声明（`getfloat`/`putfloat`/`getfarray`/`putfarray` 等）。
`putf` 是带格式字符串的可变参数函数，而 SysY 文法本身没有字符串字面量，因此暂不预声明。

## 当前进度

- [x] AST 数据结构（类型、声明、语句、表达式）
- [x] 词法分析 + 完整 SysY2022 文法解析
- [x] AST 构造：名称解析、类型推导、隐式 int/float 转换、常量求值、初始化器展开、函数递归引用
- [x] AST 重构：`Program` 跨 crate 接口、解析期作用域移出 AST、`TypeId`/`TypeTable` 类型驻留、`DeclId` 声明表、全局初始化器常量折叠、`validate`/`pretty`
- [x] 解析错误恢复：语法/语义诊断通过 `ParseError { diagnostics }` 返回，不再 panic
- [x] 语义检查：`int main()` 签名、`break`/`continue` 的循环上下文；缺失 `return` 暂作为可选 lint（官方用例中存在依赖 C 未定义行为的写法）
- [ ] IR / 解释器 / RISC-V 后端

> 解析器已对官方公开样例与运行时库中的 258 个 `.sy` 文件完成解析校验（全部通过）。

## AST 架构取舍

- **解析期融合语义**：名称解析、类型推导、常量求值和初始化器展开都在 PEG 动作里完成。
  SysY 不需要类型推断/重载，融合方案实现简单、速度好；每完成一个规则就直接构造 AST 节点。
  语义错误通过 `Context::report` 收集，解析继续，最后由 `parse` 一次性返回诊断。
- **AST 节点用 `Rc` 树，语义对象用 ID**：节点本身是 `P<T> = Rc<T>` 的树，父节点拥有子节点；
  类型、声明和引用分别用 `TypeId`/`DeclId`/`NodeId` + `Program` 中的表管理。
  这样既保留树遍历的直观性，又避免在 AST 里嵌入作用域/类型图导致借用和循环引用问题。
- **暂不引入 arena / 两阶段 sema**：当前规模下 `Rc` 树 + 驻留表已经足够；等出现
  大量 AST 重写、增量编译或并行分析需求时，再把节点改为 arena/索引式并拆分 sema。
  这属于后续优化，不影响当前编译流程。

## 用法

`sysyust_parser::parse` 接受完整源文件并返回 `sysyust_ast::Program`：

```rust
let program = sysyust_parser::parse(source)?;
// program.unit: TranslateUnit（顶层声明/函数）
// program.ref_links: NodeId -> DeclId；program.decls: DeclId -> 声明
// program.types: TypeTable（TypeId -> ValueType）；Decl.ty / Expr.ty 都是 TypeId
// program.decl_of(node_id)、program.type_of(ty_id)、program.validate() 等辅助接口
```

AST 本身是纯数据：解析期作用域在 parser crate 的 `ParseState` 中，解析结束后丢弃；
`Program` 只保留编译单元、引用链接表、声明表和类型表，因此 interpreter / IR / codegen 只需依赖 `sysyust_ast`。

`parse` 在语法错误或语义错误（未定义标识符、类型不匹配、重复定义等）时返回
`ParseError`，其中 `diagnostics` 是带源码位置的诊断列表；解析器不会因用户输入 panic：

```rust
match sysyust_parser::parse(source) {
    Ok(program) => { /* ... */ }
    Err(error) => {
        for diagnostic in error.diagnostics() {
            eprintln!("{}:{}: {}", diagnostic.span.start.line, diagnostic.span.start.column, diagnostic.message);
        }
    }
}
```

## 测试

```sh
# 单元/集成测试
cargo test --workspace

# 对一批 .sy 文件做"只解析"冒烟测试（目录会递归遍历）
cargo run -p sysyust_parser --example parse_files -- path/to/testcases

# 官方公开用例回归（需先下载用例）
SYSY_TESTCASES=/path/to/公开样例与运行时库 \
    cargo test -p sysyust_parser --test corpus -- --ignored
```

仓库内测试：

- `lib/parser/src/parser.rs`：词法规则单测
- `lib/parser/tests/programs.rs`：完整程序解析 + AST 构造
- `lib/parser/tests/grammar_cases.rs`：文法正/反例矩阵（含语义错误用例）
- `lib/parser/tests/pretty_snapshots.rs`：AST pretty 输出的 snapshot 测试
- `lib/parser/tests/corpus.rs`：官方公开用例回归（ignored，需设置 `SYSY_TESTCASES`）

推荐的公开测试集：

- [国赛 SysY2022 官方公开样例与运行时库](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/tree/main/%E5%85%AC%E5%BC%80%E6%A0%B7%E4%BE%8B%E4%B8%8E%E8%BF%90%E8%A1%8C%E6%97%B6%E5%BA%93)：functional / hidden_functional / performance / final_performance，覆盖 int+float，最适合本项目的 parser 冒烟测试
- [PKU compiler-dev-test-cases](https://github.com/pku-minic/compiler-dev-test-cases)：按 lv1–lv9 分级的课程版 SysY 用例，适合按文法特性递进测试（课程版是 int-only 子集）
- [pku-minic/open-test-cases](https://github.com/pku-minic/open-test-cases)
- [jokerwyt/sysy-testsuit-collection](https://github.com/jokerwyt/sysy-testsuit-collection)：约 467 个 lvX 用例

官方用例体积较大，不提交进仓库，建议按需下载到本地后再用 `parse_files` 跑解析冒烟测试。


