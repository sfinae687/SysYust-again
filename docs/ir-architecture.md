# 主 IR 架构（LLVM IR 子集 / 自研 IR）

> 状态：**设计文档，尚未实现。**
> 本文定义 `sysyust_ir` 的定位：它是编译器的主 IR，不是 Koopa IR。
> Koopa IR 只是一个可选的实验后端/参考实现，见 [koopa-ir.md](koopa-ir.md)。

## 1. 结论先行

项目的主 IR 放在 `sysyust_ir` crate 中，**语义上是 LLVM IR 的一个受限子集**，
但实现上优先做**自研的内存 IR**，不直接把 LLVM 库作为编译器核心依赖。

理由：

1. **需要 float**：SysY2022 必须支持 `float`。Koopa IR 0.0.11 只有 `i32`，
   不能作为唯一 IR；自研 IR 可以直接定义 `f32` 和浮点指令。
2. **需要多维数组和 SysY ABI**：SysY 的数组、形参数组退化、运行时库调用约定都很具体，
   与其把 LLVM IR 的复杂度全部背进来，不如只实现一个足够表达 SysY 的子集。
3. **可测试性**：自研 IR 可以定义稳定的文本格式、round-trip 和 verifier，
   方便对 lowering 做 golden/snapshot 测试。
4. **未来仍然可以接 LLVM**：如果确实需要 LLVM 的优化或机器码后端，
   再增加一个 `sysyust_ir → LLVM IR` 的导出层即可；编译器前端/中端仍然只依赖主 IR。

“LLVM 子集”在这里指的是**概念和语法风格上的子集**（typed SSA、basic block、
`load/store/getelementptr/br/ret` 等），而不是“必须链接 LLVM 库”。

## 2. 与非主 IR 的边界

```text
                 ┌──────────────────┐
                 │ sysyust_ast      │  Program（解析期完成语义）
                 └────────┬─────────┘
                          │ ir_emitter
                 ┌────────▼─────────┐
                 │ sysyust_ir       │  主 IR：typed SSA + 显式内存操作
                 └───┬──────────┬───┘
                     │          │
              ┌──────▼───┐  ┌───▼──────────────┐
              │ codegen  │  │ 可选：Koopa 实验 │
              │ RISC-V   │  │ sysyust_koopa_ir │
              └──────────┘  └──────────────────┘
```

- `sysyust_ir`：主 IR 定义、builder、verifier、文本输出；不依赖 AST，也不依赖外部 IR。
- `sysyust_ir_emitter`：`sysyust_ast::Program` → `sysyust_ir`。
- `sysyust_codegen`：`sysyust_ir` → RISC-V 汇编。
- `sysyust_koopa_ir`：可选的 Koopa 适配层，默认不参与构建；只作为实验目标，
  不进入主链路。
- `sysyust_interpreter`：目前是 AST 解释器，作为 lowering 的语义参考实现。

依赖图对应到 Cargo：

```text
sysyust_ast       ← sysyust_ir_emitter
sysyust_ir        ← sysyust_ir_emitter / sysyust_codegen
sysyust_koopa_ir  ← 可选（feature = "koopa"），不反向依赖 sysyust_ir
```

## 3. 主 IR 的核心模型（规划）

### 3.1 类型

```rust
enum Type {
    Void,          // 仅函数返回
    I32,           // SysY int
    F32,           // SysY float
    Array(TypeId, usize),
    Pointer(TypeId),
    Function(Vec<TypeId>, TypeId),
}
```

类型仍然通过驻留表管理（`TypeId`），与 AST 的 `TypeId` 分开：AST 类型是前端语义类型，
IR 类型是 lowering 后的机器相关类型。两者之间只做单向映射。

### 3.2 模块与函数

```rust
struct Module {
    globals: Vec<Global>,
    functions: Vec<Function>,
}

struct Function {
    name: String,
    params: Vec<ValueId>,
    return_type: TypeId,
    blocks: Vec<BasicBlock>,
}

struct BasicBlock {
    name: String,
    instructions: Vec<Instruction>,
    terminator: Terminator,
}
```

- 每个函数至少一个 entry block；
- 全局变量/常量放在 `Module::globals`；
- 运行时库函数声明与外层驱动约定在 `Module` 中统一处理。

### 3.3 值与指令

采用 typed SSA：

```rust
enum Value {
    Constant(Constant),
    Global(GlobalId),
    Function(FunctionId),
    Instruction(InstructionId),
}

enum Instruction {
    Alloc(TypeId),                         // 栈对象
    Load(ValueId),
    Store(ValueId, ValueId),
    GetElementPtr { base: ValueId, indices: Vec<ValueId> },
    Binary { op: BinaryOp, lhs: ValueId, rhs: ValueId },
    Compare { pred: Pred, lhs: ValueId, rhs: ValueId },
    IntToFloat(ValueId),
    FloatToInt(ValueId),
    Call { callee: ValueId, args: Vec<ValueId> },
    Phi { incoming: Vec<(ValueId, BlockId)> }, // 可选，先不用
}

enum Terminator {
    Jump(BlockId),
    Branch { cond: ValueId, then_bb: BlockId, else_bb: BlockId },
    Return(Option<ValueId>),
}
```

第一版为了简单，局部变量可以全部用 `alloc/load/store` 表达，不强制 SSA 构造 phi；
后续如果需要优化，再引入 mem2reg 和 phi。

### 3.4 文本格式

提供稳定的、类似 LLVM IR 的文本格式，用于 snapshot 测试和人工调试：

```llvm
define i32 @main() {
entry:
  %x = add i32 1, 2
  %f = sitofp i32 %x to float
  %g = fadd float %f, 1.500000
  %y = fptosi float %g to i32
  ret i32 %y
}
```

float 常量使用固定格式（避免 `Debug` 平台差异），文本输出必须可重复。

## 4. AST → 主 IR 的 lowering 约定

### 4.1 类型映射

| SysY | 主 IR |
|---|---|
| `int` | `i32` |
| `float` | `f32` |
| `int[n]` | `[i32, n]`（行优先） |
| `int[n][m]` | `[[i32, m], n]` |
| 数组形参 `int a[]` | `*i32` |
| 数组形参 `int a[][m]` | `*[i32, m]` |
| `void` | `void` |

### 4.2 存储与表达式

- 全局变量/常量：`Module::globals`，初始化数据直接使用 AST 的 `initializer_value`
  （全局 const/变量折叠值已在 parser 阶段准备好）。
- 局部标量：`alloc` + `load/store`；后续可 mem2reg。
- 局部数组：`alloc`，多维下标用 `getelementptr` 逐维计算。
- 字面量：`Constant::Int` / `Constant::Float`。
- 算术/比较：按 AST 已插入的 int/float 转换生成对应指令。
- 赋值：左值先求地址，再 `store`；需要表达式值时从同一地址 `load`。
- 函数调用：按 AST 函数签名生成 `call`，参数已由 parser 做了隐式转换。
- 短路 `&&`/`||`：展开为 basic block + `br`。
- `if`/`while`/`break`/`continue`：basic block + `br/jump`。

### 4.3 运行时函数

按需在 `Module` 中声明 SysY 运行时库函数：`getint`、`getch`、`getfloat`、
`getarray`、`getfarray`、`putint`、`putch`、`putfloat`、`putarray`、`putfarray`、
`starttime`、`stoptime`。`putf` 因 SysY 文法无字符串字面量，暂不声明。

## 5. Verifier 与错误处理

第一版 verifier 至少检查：

- 每个 block 以 terminator 结尾；
- 值/类型引用合法，函数签名与调用参数匹配；
- `load/store/getelementptr` 的指针类型匹配；
- 同一函数内 block/instruction ID 唯一；
- 全局初始化数据的类型/长度正确。

错误返回结构化 `IrError`，不要 panic。若需要源码定位，在 lowering 阶段维护
`InstructionId -> Span` 的旁表，而不是把 span 塞进 IR 指令本身。

## 6. 与 Koopa IR 的关系

Koopa IR 只是**可选实验目标**：

- 默认构建不编译 `koopa`（`sysyust_koopa_ir` 的 feature 默认关闭）；
- 它只支持 `i32`，无法覆盖 SysY2022 float；
- 可以用于 int-only 的教学对比、文本 IR 参考或实验后端；
- 主链路始终是 `sysyust_ir`，下游 codegen 不直接依赖 Koopa。

详见 [koopa-ir.md](koopa-ir.md)。

## 7. 外部依赖策略

- `sysyust_ir`：**不引入外部 IR/LLVM 依赖**，只用标准库和 `sysyust_util`；
- `sysyust_codegen`：第一版同样无外部依赖，直接生成 RISC-V 文本汇编；
- 若未来要接 LLVM，作为可选 feature/crate（`sysyust_llvm_export`）加入，
  不改变主 IR 的公共接口；
- `koopa` 仅在 `sysyust_koopa_ir` 的 `koopa` feature 下引入，版本固定 `=0.0.11`。

## 8. 里程碑

| 里程碑 | 内容 | 验收 |
|---|---|---|
| I0 | 主 IR 类型/模块/函数/指令定义 + 文本输出 | 单元测试、pretty 稳定 |
| I1 | verifier + 错误类型 | 非法 IR 返回结构化错误 |
| I2 | int-only AST → 主 IR | IR snapshot / interpreter 对照 |
| I3 | 数组、全局变量、控制流、函数调用 | 官方 int 用例 |
| I4 | float 类型与运算 | 官方 float 用例 |
| I5 | RISC-V codegen（主 IR → asm） | qemu/spike 运行对比 |
| I6 | 寄存器分配与性能优化 | performance 用例 |

## 9. 待决问题

1. 主 IR 是否坚持“自研 + LLVM 语义子集”，还是直接使用 LLVM C++ API/llvm-sys？
   当前建议自研，避免过早引入 LLVM 依赖。
2. 第一版是否需要 phi，还是全部用内存变量 + mem2reg 后置？
3. 文本格式是否要兼容 LLVM 语法（便于未来导出），还是只用自定义简化语法？
4. 主 IR 是否要在 `sysyust_ir` 中提供 builder/verifier 的 trait，还是保持结构体 + 自由函数？
5. 调试信息（Span）旁表的生命周期与 IR 变换后的失效策略。

这些决策不会影响 `ir_emitter` / `codegen` 的 crate 边界；边界已经由 `sysyust_ir` 固定。
