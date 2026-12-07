# Koopa IR：可选适配层（不是主 IR）

> 状态：**可选依赖 + 目录骨架，默认不参与构建，未实现 lowering/codegen。**
> 主 IR 的设计见 [ir-architecture.md](ir-architecture.md)。

## 1. 定位

项目的主 IR 是 `sysyust_ir` 中规划的 **LLVM IR 子集 / 自研 typed SSA IR**。
Koopa IR 只是一个**可选的实验目标/参考实现**，用于：

- 验证 IR 设计、文本 IR 和教学对比；
- 在 int-only 子集上做快速原型；
- 作为未来某个实验后端的输入。

它**不进入默认构建链路**：

```text
默认构建：
  sysyust_ast → sysyust_ir_emitter → sysyust_ir → sysyust_codegen

可选实验路径（feature "koopa"，默认关闭）：
  sysyust_koopa_ir（仅当显式启用时才编译外部 koopa）
```

Cargo 依赖关系：

| crate | 依赖 | 默认启用 |
|---|---|---|
| `sysyust_koopa_ir` | 可选 `koopa = "=0.0.11"` | 否 |
| `sysyust_ir` | 不依赖 `sysyust_koopa_ir` | — |
| `sysyust_ir_emitter` | `sysyust_ast` + `sysyust_ir` | — |
| `sysyust_codegen` | `sysyust_ir` | — |

启用实验依赖：

```sh
cargo check -p sysyust_koopa_ir --features koopa
```

## 2. 外部依赖信息

- crate：`koopa = "=0.0.11"`
- 上游：<https://github.com/pku-minic/koopa>
- 文档：<https://docs.rs/koopa/0.0.11/koopa/>
- License：**GPL-3.0**，与本项目 `LICENSE`（GPL-3.0）兼容
- 模块：`koopa::ir`（内存 IR）、`koopa::front`（文本解析）、`koopa::back`（文本输出）、
  `koopa::opt`（优化基础设施）
- 它**没有** RISC-V 机器码后端；即使采用 Koopa，`sysyust_codegen` 仍需自己实现指令选择、
  栈/寄存器分配、ABI 和运行时调用。

## 3. 关键限制：没有 float

`koopa = 0.0.11` 的 `TypeKind` 只有：

```rust
Int32, Unit, Array(Type, usize), Pointer(Type), Function(Vec<Type>, Type)
```

没有 `float`/`f32`，也没有浮点指令。因此它不能作为 SysY2022 的唯一 IR：

- `int` 子集可以使用；
- `float`、`getfloat`/`putfloat`/`getfarray`/`putfarray`、隐式 int/float 转换都无法直接表达；
- 若仍希望用 Koopa 做实验后端，需要另选软浮点/位模式、扩展 Koopa，或只覆盖 int 测试。

这也是主 IR 必须自研/选 LLVM 子集、而不能把 Koopa 当核心的原因。

## 4. 如果以后要做 Koopa 实验后端

### 4.1 类型映射（int-only）

| SysY | Koopa |
|---|---|
| `int` | `i32` |
| `int[n]` | `[i32, n]` |
| 数组形参 `int a[]` | `*i32` |
| 函数 | `Function(params, ret)` |
| `void` | `Unit` |

`float` 无映射；实验后端只能做 int-only。

### 4.2 lowering 约定（int-only）

- 全局变量：`global alloc` + 初始化数据；常量数组用 AST 的折叠初始化值。
- 局部变量：`alloc` + `load/store`。
- 数组下标：`getelemptr` 链。
- 控制流：basic block + `br/jump`；`&&/||` 展开成分支。
- 函数调用：`call`；运行时函数按需声明。
- 所有值都是 SSA 值；局部变量可以先全部落栈。

### 4.3 实验代码应该放哪

- `sysyust_koopa_ir`：只放外部 crate 适配、类型转换辅助、文本 dump/parse；
- 若需要 AST → Koopa，放在独立的可选 crate/feature 中（例如 `ir_emitter` 的
  `koopa-experiment` feature），**不要污染默认 `ir_emitter` 的依赖**；
- 主 IR 到 Koopa 的转换同理，只作为可选导出。

## 5. 测试（如果启用）

- 文本 IR snapshot：`koopa::back` 输出；
- round-trip：`koopa::front` 解析后再次输出；
- int-only 程序用 AST interpreter 对照结果；
- 不把 Koopa 相关测试放进默认 `cargo test --workspace`，避免默认构建被外部依赖拖慢。

## 6. 当前改动范围

已完成：

- `sysyust_koopa_ir` crate 骨架；
- `koopa` 依赖声明为 **optional**，feature `koopa` 默认关闭；
- workspace 依赖集中固定 `koopa = "=0.0.11"`；
- 本文档与主 IR 架构文档。

**没有**实现任何 Koopa lowering、IR builder、codegen 或 float 处理。
