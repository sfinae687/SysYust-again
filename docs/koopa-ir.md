# Koopa IR

[Koopa IR](https://pku-minic.github.io/online-doc) 是北京大学编译原理实践课程使用的
精简 LLVM 风格中间表示，配套 `koopa` Rust crate。它**不是本项目的主 IR**，也
**不进入默认构建链路**；仅在显式启用 feature `koopa` 时才参与构建，作为可选的
实验/参考目标。

主 IR 现为 `sysyust_ir`（I0/I1 已实现，见 [ir-architecture.md](ir-architecture.md)）。
Koopa 适配层在 `sysyust_koopa_ir` 中，当前提供“外部 crate re-export + Koopa 文本
parse/dump”这一薄层；**没有** AST/主 IR → Koopa 的 lowering，也没有 Koopa codegen。

## 定位与现状

| 能力 | 状态 |
|---|---|
| `koopa` 可选依赖 + re-export | 已完成 |
| Koopa 文本 → 内存 form（`parse_program`） | 已完成（feature `koopa`） |
| 内存 form → Koopa 文本（`dump_program`） | 已完成（feature `koopa`） |
| 文本 round-trip 测试 | 已完成（`cargo test-koopa`） |
| AST → Koopa / 主 IR → Koopa lowering | **未实现**，需要时另建可选 crate/feature |
| Koopa → RISC-V codegen | 未实现，也不在计划内 |
| float | **Koopa 0.0.11 不支持**，无法作为 SysY2022 的完整后端 |

## Feature 配置

### 两个层级的 feature

| 位置 | feature | 默认 | 作用 |
|---|---|---|---|
| `sysyust_koopa_ir` | `koopa` | 关闭 | 引入并 re-export 外部 `koopa` crate，并编译 `text` 适配模块 |
| 根 package `SysYust-again` | `koopa` | 关闭 | 便捷聚合：启用 `sysyust_koopa_ir/koopa` |

Cargo **没有 workspace 级 feature**，workspace 根 manifest 里不能写
`[workspace.features]`。因此：

- 精确控制某个 crate：`cargo check -p sysyust_koopa_ir --features koopa`；
- 通过根 package 聚合开关：`cargo check -p SysYust-again --features koopa`；
- 在 workspace 中启用同名 feature：`cargo check --workspace --features koopa`
  （只对定义了该 feature 的 member 生效）；
- 构建所有 member 的所有 feature：`cargo check --workspace --all-features`。

### 相关 Cargo 配置

根 [Cargo.toml](../Cargo.toml)：

```toml
[workspace]
resolver = "2"          # 可选依赖不要被无关成员隐式打开

[workspace.dependencies]
koopa = "=0.0.11"       # 版本集中固定

[features]
koopa = ["dep:sysyust_koopa_ir", "sysyust_koopa_ir/koopa"]

[dependencies]
sysyust_koopa_ir = { path = "lib/koopa_ir", optional = true }
```

适配层 [lib/koopa_ir/Cargo.toml](../lib/koopa_ir/Cargo.toml)：

```toml
[features]
default = []
# 适配层会解析 Koopa 文本：打开 no-front-logger 后，解析错误以字符串返回，
# 而不是由 koopa 直接打印到 stderr。
koopa = ["dep:koopa", "koopa/no-front-logger"]

[dependencies]
koopa = { workspace = true, optional = true }

[package.metadata.docs.rs]
features = ["koopa"]
```

### 固定命令别名

[.cargo/config.toml](../.cargo/config.toml) 提供了：

```sh
cargo check-koopa        # check -p sysyust_koopa_ir --features koopa
cargo clippy-koopa       # clippy -p sysyust_koopa_ir --features koopa --all-targets
cargo test-koopa         # test -p sysyust_koopa_ir --features koopa
```

### 构建与验证

```sh
# 默认构建/测试：不会编译 koopa 外部依赖
cargo check --workspace
cargo test --workspace

# 只验证可选适配层
cargo check-koopa
cargo test-koopa          # 当前：3 个单元测试 + 5 个集成测试
cargo clippy-koopa

# 所有 feature 一起构建（会编译 koopa）
cargo check --workspace --all-features

# 查看 feature 依赖树
cargo tree -p sysyust_koopa_ir --features koopa
```

### 注意事项

- `koopa` 依赖虽然默认不编译，但仍会进入 Cargo 的依赖解析；首次解析可能需要网络；
- `koopa = "=0.0.11"` 固定版本，避免上游漂移；
- 根 `koopa` feature 只是聚合开关，主 IR、`ir_emitter`、`codegen` 默认仍不依赖它；
- Koopa 相关测试不要放进默认 `cargo test --workspace`，用 `cargo test-koopa`；
- `koopa 0.0.11` 使用 edition 2024，启用该 feature 需要 Rust ≥ 1.85；默认 workspace
  的 `rust-version = 1.81` 不受影响（可选依赖只在启用 feature 时编译）；
- `koopa` 与项目同为 GPL-3.0 许可，许可兼容；
- Koopa 前端使用线程局部的 Span 状态；适配层当前按“单线程串行解析/输出”使用。

## 适配层 API（feature = `koopa`）

```rust
use sysyust_koopa_ir::text::{
    dump_program, parse_program, roundtrip_program, TextError,
};

let program = parse_program("fun @main(): i32 { %entry: ret 0 }")?;
let text = dump_program(&program);          // 内存 form -> Koopa 文本
let text2 = roundtrip_program(&text)?;      // 文本 -> 内存 form -> 文本
assert_eq!(text, text2);
```

- `parse_program(&str) -> Result<koopa::ir::Program, TextError>`：调用
  `koopa::front::Driver`；
- `dump_program(&Program) -> String`：调用 `koopa::back::KoopaGenerator`，
  输出确定性的 Koopa 文本；
- `roundtrip_program(&str)`：parse + dump；
- `TextError::Normal(String)` / `TextError::Fatal(String)`：因为 feature 打开了
  `koopa/no-front-logger`，错误消息随 `Err` 返回而不是打印到 stderr；
  注意 koopa 对部分 EOF/截断输入只返回空消息，仍会返回 `Err`；
- 启用 feature 时也可以直接使用 re-export 的 `sysyust_koopa_ir::koopa`。

## 关键限制：没有 float

`koopa = 0.0.11` 的 `TypeKind` 只有：

```rust
Int32, Unit, Array(Type, usize), Pointer(Type), Function(Vec<Type>, Type)
```

没有 `float`/`f32`，也没有浮点指令。因此它不能作为 SysY2022 的唯一 IR：

- `int` 子集可以使用；
- `float`、`getfloat`/`putfloat`/`getfarray`/`putfarray`、隐式 int/float 转换都无法直接表达；
- 若仍希望用 Koopa 做实验后端，需要另选软浮点/位模式、扩展 Koopa，或只覆盖 int 测试。

这也是主 IR 必须自研/选 LLVM 子集、而不能把 Koopa 当核心的原因。

## 与主 IR 的映射参考

如果未来实现主 IR → Koopa 的实验导出，可参考下表。**依赖方向必须保持**：
`sysyust_koopa_ir` 不依赖 `sysyust_ir`；转换器放在新的可选 crate/feature 中
（例如 `sysyust_koopa_export`），同时依赖 `sysyust_ir` 和 `sysyust_koopa_ir`。

| 主 IR（`sysyust_ir`） | Koopa 0.0.11 | 说明 |
|---|---|---|
| `Module` | `Program` | 模块/程序 |
| `Global { ty, init, is_const }` | `global @x = alloc <ty>, <init>` | Koopa 没有 `const` 全局，`is_const` 丢失（实验导出需自行约定） |
| `GlobalInit::Zero` | `zeroinit` | |
| `GlobalInit::Leaves` | 聚合常量 `{...}` | 行优先叶子与 Koopa 数组常量布局一致 |
| `FunctionType { params, ret }` | `(params): ret` | |
| `Function` 定义/声明 | `fun` / `decl` | |
| `BasicBlock` + 块参数 | 基本块 + 块参数 | Koopa 支持 block arguments |
| `Instruction::Alloca` | `alloc` | 局部栈对象 |
| `Instruction::Load` / `Store` | `load` / `store` | |
| `GetElementPtr` | `getptr` + 逐层 `getelemptr` | 见下方说明 |
| `Binary` Add/Sub/Mul/Div/Rem（i32） | `binary add/sub/mul/div/mod` | Koopa 为有符号运算 |
| `Compare` Pred | `binary eq/ne/lt/gt/le/ge` | Koopa 比较结果为 `i32` |
| `IntToFloat` / `FloatToInt` | **无对应** | Koopa 没有 float |
| `Call` | `call @f(args)` | Koopa 函数不是一等值，不能作为普通 SSA 操作数 |
| `Jump` / `Branch` / `Return` | `jump` / `br` / `ret` | |

主 IR 的 GEP 采用 LLVM 索引规则（第一个索引是“指针索引”）。Koopa 拆成两类指令：

- `getptr <ptr>, <i>`：指针算术，结果类型与 `<ptr>` 相同，按 pointee 类型大小跨步；
- `getelemptr <ptr>, <i>`：要求 `<ptr>` 的 pointee 是数组，返回指向数组元素的指针。

因此主 IR 的 `getelementptr base, i0, i1, ..., ik` 通常映射为：

```text
%p0 = getptr base, i0          ; i0 是 LLVM 的指针索引（可为 0）
%p1 = getelemptr %p0, i1       ; 之后每一维用一层 getelemptr
...
%pk = getelemptr %p(k-1), ik
```

例如主 IR 的 `getelementptr [2 x [3 x i32]], ptr @g, i32 0, i32 1, i32 2`
映射为：

```koopa
%row = getelemptr @g, 1
%elem = getelemptr %row, 2
```

而数组形参 `int a[][3]` 的 `a[i][j]`（主 IR GEP `[i, j]`）映射为
`getptr %a, %i` 然后 `getelemptr ..., %j`。

> 注意：Koopa 的文本语法、类型拼写、命名（`@` 全局/函数、`%` 局部）都与 LLVM
> 不同；不要把主 IR 的 LLVM dump 当作 Koopa 文本。

## 后续可选方案（当前不做）

Koopa 只是实验目标。现阶段（主 IR 正在做 I2/I3 lowering）**不建议**为 Koopa
再写一套 lowering：

- **方案 A（当前采用）**：只保留 `sysyust_koopa_ir` 的文本适配层，不进入默认链路；
  用于手工 IR 实验、交叉阅读和外部 Koopa 工具验证。
- **方案 B**：实现 int-only 的 AST → Koopa 转换器，放在独立可选 crate/feature
  （如 `ir_emitter` 的 `koopa-experiment` feature 或新 crate `sysyust_koopa_export`），
  默认关闭，**不污染默认 `ir_emitter` 的依赖**。
- **方案 C**：实现主 IR → Koopa 导出，同样放在独立可选 crate/feature，依赖
  `sysyust_ir` + `sysyust_koopa_ir`；适合在 I2/I3 稳定后做“主 IR lowering 对照”。
- 任何方案都不能把 Koopa 放进默认依赖图，也不能让 `sysyust_koopa_ir` 反向依赖
  `sysyust_ir`。
- Koopa 不支持 float，因此它永远只能覆盖 SysY 的 int 子集；完整后端主线仍是
  `sysyust_ir → sysyust_codegen`。
- 在转换器存在之前，驱动不增加 `--koopa` target（避免一个只能报“未实现”的 CLI）。

## 测试

`cargo test-koopa` 当前覆盖：

- Koopa 文本 parse / dump 基本功能（函数、全局、数组、块参数、循环回边）；
- 文本 → 内存 form → 文本的 round-trip 确定性（二次 round-trip 完全一致）；
- 空程序 round-trip；
- 非法文本返回 `TextError`（含 EOF/截断输入也返回 `Err`）；
- feature 正确 re-export `koopa` crate。

Koopa 相关测试**不进入**默认 `cargo test --workspace`，避免默认构建被外部依赖拖慢。

## 当前状态（2026-12-08）

已完成：

- `sysyust_koopa_ir` crate 骨架、`koopa` optional 依赖与 feature 聚合；
- `koopa/no-front-logger` 适配（解析错误以字符串返回）；
- `text` 模块：`parse_program` / `dump_program` / `roundtrip_program` / `TextError`；
- 单元 + 集成测试（`cargo test-koopa`，3 + 5 个测试）；
- 本文档与主 IR 架构文档。

**没有**实现任何 AST/主 IR → Koopa 的 lowering、Koopa codegen 或 float 处理。
