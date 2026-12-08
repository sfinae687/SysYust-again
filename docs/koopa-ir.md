# Koopa IR

Koopa IR 是来自 [北京大学编译原理实践课程](https://pku-minic.github.io/online-doc)。它是一个精简的 LLVM IR风格的中间表示，适用于教学和实验目的，
并配套了一些方便操作的库。但是由于功能过于精简，对于本项目来说，他只是一个可选的中间层。

它**不进入默认构建链路**，仅当 feature `koopa`被设置时，它才被构建。

## Feature 配置

### 两个层级的 feature

| 位置 | feature | 默认 | 作用 |
|---|---|---|---|
| `sysyust_koopa_ir` | `koopa` | 关闭 | 引入并 re-export 外部 `koopa` crate |
| 根 package `SysYust-again` | `koopa` | 关闭 | 便捷聚合：启用 `sysyust_koopa_ir/koopa` |

Cargo **没有 workspace 级 feature**。workspace 根 manifest 里不能写
`[workspace.features]`；因此：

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
koopa = ["dep:koopa"]

[dependencies]
koopa = { workspace = true, optional = true }

[package.metadata.docs.rs]
features = ["koopa"]
```

### 固定命令别名

[.cargo/config.toml](../.cargo/config.toml) 提供了：

```sh
cargo check-koopa
cargo clippy-koopa
cargo test-koopa
```

它们等价于带 `--features koopa` 的 `sysyust_koopa_ir` 操作。默认的
`cargo check/test --workspace` 不会触发 Koopa 的下载或编译。

### 构建与验证

```sh
# 默认构建：不编译 koopa
cargo check --workspace

# 只验证可选适配层
cargo check -p sysyust_koopa_ir --features koopa
# 或
cargo check-koopa

# 查看 feature 依赖树
cargo tree -p sysyust_koopa_ir --features koopa
```

### 注意事项

- `koopa` 依赖虽然默认不编译，但仍会进入 Cargo 的依赖解析；首次解析可能需要网络；
- `koopa = "=0.0.11"` 固定版本，避免上游漂移；
- 根 `koopa` feature 只是聚合开关，主 IR、`ir_emitter`、`codegen` 默认仍不依赖它；
- 不要把 Koopa 相关测试放进默认 `cargo test --workspace`；用 `cargo test-koopa`；
- 若未来 `ir_emitter`/`codegen` 增加 Koopa 实验路径，再在各自 crate 中定义
  `koopa` feature 并向上聚合，保持默认依赖图不变。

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

## 计划 

### 类型映射

| SysY | Koopa |
|---|---|
| `int` | `i32` |
| `int[n]` | `[i32, n]` |
| 数组形参 `int a[]` | `*i32` |
| 函数 | `Function(params, ret)` |
| `void` | `Unit` |

> Koopa IR 没有 float 所以，使用了 float 的程序是无法使用 Koopa IR 的。

### lowering 约定

- 全局变量：`global alloc` + 初始化数据；常量数组用 AST 的折叠初始化值。
- 局部变量：`alloc` + `load/store`。
- 数组下标：`getelemptr` 链。
- 控制流：basic block + `br/jump`；`&&/||` 展开成分支。
- 函数调用：`call`；运行时函数按需声明。
- 所有值都是 SSA 值；局部变量可以先全部落栈。

### 实验代码位置

- `sysyust_koopa_ir`：只放外部 crate 适配、类型转换辅助、文本 dump/parse；
- 若需要 AST → Koopa，放在独立的可选 crate/feature 中（例如 `ir_emitter` 的
  `koopa-experiment` feature），**不要污染默认 `ir_emitter` 的依赖**；
- 主 IR 到 Koopa 的转换同理，只作为可选导出。

## 测试

- 文本 IR snapshot：`koopa::back` 输出；
- round-trip：`koopa::front` 解析后再次输出；
- int-only 程序用 AST interpreter 对照结果；
- 不把 Koopa 相关测试放进默认 `cargo test --workspace`，避免默认构建被外部依赖拖慢。

## 当前

已完成：

- `sysyust_koopa_ir` crate 骨架；
- `koopa` 依赖声明为 **optional**，feature `koopa` 默认关闭；
- workspace 依赖集中固定 `koopa = "=0.0.11"`；
- 本文档与主 IR 架构文档。

**没有**实现任何 Koopa lowering、IR builder、codegen 或 float 处理。
