# Koopa IR

Koopa IR 是来自 [北京大学编译原理实践课程](https://pku-minic.github.io/online-doc)。它是一个精简的 LLVM IR风格的中间表示，适用于教学和实验目的，
并配套了一些方便操作的库。但是由于功能过于精简，对于本项目来说，他只是一个可选的中间层。

它**不进入默认构建链路**，仅当 feature `koopa`被设置时，它才被构建。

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
