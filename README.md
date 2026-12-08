# SysYust-again

上一世，我们手搓编译器，中道崩殂。这一世，我们携三十分钟静态分析功力重生归来，定要教那 CPU 流水线为我们倒转（这次真的 Rust 了。）

## 项目结构概述

项目组织为一个 Cargo Workspace，位于顶层的 package 是编译器的驱动程序，其余辅助库位于 `lib` 目录下。

- `util` 通用工具
- `ast` 纯 AST 表示（`TypeId`/`TypeTable` 类型驻留、节点、常量值、`Program`、常量求值、pretty）
- `parser` 解析器
- `interpreter` AST 解释器（语义参考实现）
- `ir` **主 IR**：LLVM IR 子集/自研 typed SSA IR（I0/I1 已实现：类型/值/Builder/Verifier/LLVM dump）
- `koopa_ir` Koopa IR 可选适配层（默认不参与构建，仅实验/参考；启用 feature 时提供 Koopa 文本 parse/dump）
- `ir_emitter` AST → 主 IR 转换（规划）
- `codegen` RISC-V 代码生成（C0 表示层已完成：MIR/Asm/ABI/printer；lowering/寄存器分配规划中）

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
  - [x] 主 IR 选型与 crate 边界、内存模型/数据布局定义（LLVM IR 子集/自研，
        详见 [docs/ir-architecture.md](docs/ir-architecture.md)；
        内存格式审查记录见 [docs/ir-design-review.md](docs/ir-design-review.md)）
  - [x] Koopa IR 可选适配层：`koopa` 依赖 optional + feature（默认不参与构建）；
        提供 re-export、Koopa 文本 parse/dump/round-trip 与测试（`cargo test-koopa`），
        不做 AST/主 IR → Koopa 的 lowering，详见 [docs/koopa-ir.md](docs/koopa-ir.md)
  - [x] 主 IR 类型/指令/值 arena、`ModuleBuilder`/`FunctionBuilder`、全量 verifier、
        LLVM 语法 dump（含块参数降 phi、`inbounds` GEP、float 特殊值）；测试与 dump
        均通过 `llvm-as` 校验
  - [ ] AST → 主 IR lowering
  - [x] RISC-V codegen 表示层（C0）：MIR/Asm/ABI/寄存器/操作数/栈帧表示、
        确定性 GNU as printer，并用真实汇编器校验；详见 [docs/codegen-design.md](docs/codegen-design.md)
  - [ ] IR → MIR lowering、帧布局/寄存器分配/序言尾声（C1–C3）
  - [ ] 端到端 RISC-V 运行与官方用例（C4）
  - [ ] float 类型/运算（主 IR 支持；Koopa 0.0.11 无 float）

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

## 主 IR 与 Koopa IR

**主 IR 不是 Koopa IR**。主 IR 放在 `sysyust_ir`，语义上是 LLVM IR 的一个受限子集，
实现上优先做自研 typed SSA IR（`i32`/`f32`、数组、指针、基本块、显式 `load/store`），
不依赖 LLVM 库。这样可以直接支持 SysY2022 的 `float`，并为后续接入 LLVM 导出层留出空间。
详见 [docs/ir-architecture.md](docs/ir-architecture.md)。

I0/I1 已经实现（`lib/ir`，约 5k 行含测试）：

```rust
use sysyust_ir::{
    Constant, DefaultModuleBuilder, DefaultVerifier, FunctionBuilder, FunctionType,
    Instruction, IrVerifier, ModuleBuilder, Terminator, TypeId,
};

let mut mb = DefaultModuleBuilder::rv64()?;
let f = mb.add_function("main".into(), FunctionType::new(vec![], TypeId::I32))?;
{
    let mut fb = mb.function_builder(f)?;
    let entry = fb.new_block(None, vec![])?;
    let value = fb.constant(Constant::Int(42))?;
    fb.set_terminator(entry, Terminator::Return(Some(value)))?;
}
let module = mb.into_module();
DefaultVerifier::new().verify_module(&module)?;
let llvm_text = sysyust_ir::dump_module(&module);
```

AST → 主 IR lowering 与 RISC-V codegen 仍在规划中。

Koopa IR 只是**可选的实验/参考目标**：

```text
默认链路：
  sysyust_ast → sysyust_ir_emitter → sysyust_ir → sysyust_codegen

可选、默认关闭：
  sysyust_koopa_ir（feature = "koopa"）→ 外部 koopa
```

- `sysyust_ir` 不依赖 Koopa，`ir_emitter` / `codegen` 也不直接依赖 `koopa`；
- 适配层已提供 Koopa 文本 parse/dump（feature `koopa`）与 round-trip 测试；
  但**没有** AST/主 IR → Koopa 的 lowering，也**不进入**默认链路；
- `sysyust_koopa_ir` 的 `koopa` 依赖是 **optional**，默认 workspace 不编译它；
- workspace 使用 `resolver = "2"`，root 提供便捷 feature `koopa`（聚合
  `sysyust_koopa_ir/koopa`）；Cargo 本身没有 workspace 级 feature。

```sh
# 只验证适配层
cargo check -p sysyust_koopa_ir --features koopa
cargo check-koopa          # .cargo/config.toml 中的别名
cargo clippy-koopa
cargo test-koopa

# 通过根 package 聚合开关
cargo check -p SysYust-again --features koopa

# workspace 中启用同名 feature（只对定义了该 feature 的成员生效）
cargo check --workspace --features koopa
```

feature 配置表、`docs.rs` 元数据和依赖解析注意事项见
[docs/koopa-ir.md](docs/koopa-ir.md)。

Koopa 0.0.11 的 `TypeKind` 只有 `Int32`/`Unit`/`Array`/`Pointer`/`Function`，
没有 `float`，所以它不能作为 SysY2022 的唯一 IR；这进一步确认了主 IR 自研/LLVM 子集的方向。
Koopa 的映射和实验方案见 [docs/koopa-ir.md](docs/koopa-ir.md)。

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

## 命令行驱动

根 package 提供了一个最小可用的驱动：

```sh
# 解析并打印 AST（当前唯一已实现的 target）
cargo run -- --ast path/to/file.sy

# 其余后端先用驱动检查“能解析”，但会报告尚未实现
cargo run -- --interpreter path/to/file.sy
cargo run -- --llvm-ir-dump path/to/file.sy
cargo run -- --riscv path/to/file.sy
```

行为：

- 读取源文件 → `sysyust_parser::parse`；
- 语法/语义错误输出 `文件:行:列: 消息` 到 stderr，退出码 1；
- `--ast` 用 `sysyust_ast::pretty` 输出到 stdout，退出码 0；
- 其余 target 解析成功后明确报告 “not implemented yet”，退出码 1，避免静默假装成功。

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


