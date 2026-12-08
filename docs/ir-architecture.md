# IR 架构

## 概述

项目的主 IR 放在 `sysyust_ir` crate 中，**语义上是 LLVM IR 的一个受限子集**，
但实现上优先做**自制的内存 IR**，不直接把 LLVM 库作为编译器核心依赖。

“LLVM 子集”在这里指的是**概念和语法风格上的子集**（typed SSA、basic block、
`load/store/getelementptr/br/ret` 等），而不是链接 LLVM 库（但是可以将 LLVM
库作为一个用于调试和对照的方案）。

### 已确定的设计决策

1. **合并值使用基本块参数（block arguments），不使用 phi 指令。**
   内部 IR 中每个基本块可以带参数；跳转边把实参传给目标块。
2. **Dump 使用 LLVM 语法。**
   因为 LLVM 语法没有块参数，只有 phi，所以主 dump 会把内部块参数机械地降成
   目标块入口的 `phi`；内部 IR 本身仍然不出现 phi 指令。
3. **Builder 分两层：`ModuleBuilder` + `FunctionBuilder`，并以 trait 提供。**
   模块级负责全局变量/函数/运行时函数声明；函数级负责基本块、块参数、指令和
   terminator。Verifier 也用 trait 提供，默认实现用于正常编译。
4. **调试信息不是重点。**
   V1 不维护 IR 级别的 Span 旁表，也不承诺优化后的 Span 有效性；只在 lowering
   过程中用临时 Span 产生立即诊断。

## 结构

```text
                 ┌──────────────────┐
                 │ sysyust_ast      │  Program（解析期完成语义）
                 └────────┬─────────┘
                          │ ir_emitter
                 ┌────────▼─────────┐
                 │ sysyust_ir       │  主 IR：typed SSA + 块参数 + 显式内存操作
                 └───┬──────────┬───┘
                     │          │
              ┌──────▼───┐  ┌───▼──────────────┐
              │ codegen  │  │ 可选：Koopa 实验 │
              │ RISC-V   │  │ sysyust_koopa_ir │
              └──────────┘  └──────────────────┘
```

- `sysyust_ir`：主 IR 定义、builder/verifier trait、LLVM 语法 dump；不依赖 AST，
  也不依赖外部 IR。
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

## 主 IR 的核心模型

### 类型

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

### 模块、函数与基本块

```rust
struct Module {
    globals: Vec<Global>,
    functions: Vec<Function>,
}

struct Function {
    name: String,
    params: Vec<ValueId>,      // 函数参数，入口块不重复声明
    return_type: TypeId,
    blocks: Vec<BasicBlock>,
}

struct BasicBlock {
    name: String,
    params: Vec<BlockParam>,   // 基本块参数：合并值的唯一内部表示
    instructions: Vec<Instruction>,
    terminator: Terminator,
}

struct BlockParam {
    value: ValueId,            // 在块入口定义的 SSA 值
    ty: TypeId,
}
```

规则：

- entry block 没有参数；函数参数通过 `Function::params` 提供；
- 只有带多个前驱的合流块才需要块参数；
- 跳转时实参按位置绑定到目标块参数，类型和数量必须匹配；
- 多个前驱边向同一块传值，本质上是 **parallel copy**：所有实参在跳转时同时生效，
  不能有先后依赖。Builder 必须显式表达这个语义，避免实现成顺序赋值。

### 值与指令

采用 typed SSA：

```rust
enum Value {
    Constant(Constant),
    Global(GlobalId),
    Function(FunctionId),
    BlockParam(ValueId),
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
}

enum Terminator {
    Jump {
        target: BlockId,
        args: Vec<ValueId>,                  // 绑定到 target 的块参数
    },
    Branch {
        cond: ValueId,
        then_bb: BlockId,
        then_args: Vec<ValueId>,
        else_bb: BlockId,
        else_args: Vec<ValueId>,
    },
    Return(Option<ValueId>),
}
```

**没有 `Phi` 指令**。合并值就是目标块入口的 `BlockParam`；前驱在 `Jump`/`Branch`
的实参列表里提供值。这样 CFG 变换时只需要改“边上的实参”，不需要扫描后继块里
所有 phi 的 incoming 列表。

局部变量仍然可以先用 `alloc/load/store` 表达；后续 mem2reg 时，
被提升的变量在合流点变成块参数，而不是 phi。

## Dump：LLVM 语法

### 为什么需要一次降级

内部 IR 用块参数，但 **LLVM 没有块参数，只有 phi**。所以“Dump 使用 LLVM 语法”
和“内部不使用 phi”需要一次机械转换：

- 内部：`br ^loop(%i.next, %acc.next)`；
- dump：先把 `%loop` 的块参数写成入口处的 phi，再把分支写成不带实参的
  `br label %loop`。

主 dump 的输出是 LLVM 兼容语法：

```llvm
define i32 @main() {
entry:
  br label %loop

loop:
  %i = phi i32 [ 0, %entry ], [ %i.next, %loop ]
  %acc = phi i32 [ 0, %entry ], [ %acc.next, %loop ]
  %cond = icmp slt i32 %i, 10
  br i1 %cond, label %body, label %exit

body:
  %acc.next = add i32 %acc, %i
  %i.next = add i32 %i, 1
  br label %loop

exit:
  ret i32 %acc
}
```

转换规则：

1. 对每个带参数的目标块，按前驱边收集实参；
2. 在目标块入口为每个参数生成一条 `phi`，incoming 为 `(edge_arg, pred_label)`；
3. 所有内部 `Jump/Branch` 的实参在 dump 时被吸收进 phi，输出普通 `br label`；
4. 如果同一前驱到目标块有多条边，dump 时按边分别生成 incoming（必要时拆分/重命名
   pred label，保证文本可读且不丢失语义）；
5. 控制流结束后按 CFG 顺序输出 block，保证 deterministic dump。

### 内部调试 dump

如果需要观察真实的块参数结构，可以提供独立的 `dump_ir`（MLIR 风格）：

```text
loop(%i: i32, %acc: i32):
  %cond = icmp slt %i, 10
  br %cond, body, exit
```

它不是 LLVM 语法，只用于调试和 snapshot；**对外主 dump 始终是 LLVM 语法**。
两者共享同一份 IR，区别只在打印阶段，不影响优化。

### 格式要求

- 指令、类型、常量格式固定，float 使用固定精度（不要依赖 `Debug` 的平台差异）；
- block 顺序、参数顺序、全局变量顺序必须稳定；
- dump 不包含调试信息；V1 不维护 Span 旁表，文本输出只包含 IR 本身；
- 可选：提供 `parse_llvm` 作为测试工具，把 LLVM 文本（含 phi）解析回来时
  自动把 phi 规范化成块参数；它不是编译器主流程的一部分。

## Builder / Verifier trait

### 分两层的原因

IR 构造天然分为两个作用域：

- **模块级**：全局变量、函数声明/定义、运行时库函数声明；
- **函数级**：基本块、块参数、指令、terminator。

如果只提供一个 `IrBuilder` 大接口，会出现两个问题：接口过宽、以及借用检查器里
需要同时可变借用 `Module` 和其中一个 `Function`。分两层后：

```rust
pub trait ModuleBuilder {
    type Error;

    fn add_global(&mut self, global: Global) -> Result<GlobalId, Self::Error>;

    fn add_function(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, Self::Error>;

    fn add_declaration(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, Self::Error>;

    fn function_mut(&mut self, function: FunctionId)
        -> Result<&mut Function, Self::Error>;

    fn module(&self) -> &Module;
}

pub trait FunctionBuilder {
    type Error;

    fn new_block(
        &mut self,
        name: Option<String>,
        params: Vec<TypeId>,
    ) -> Result<BlockId, Self::Error>;

    fn add_block_param(
        &mut self,
        block: BlockId,
        ty: TypeId,
    ) -> Result<ValueId, Self::Error>;

    fn push_inst(
        &mut self,
        block: BlockId,
        inst: Instruction,
    ) -> Result<Option<ValueId>, Self::Error>;

    fn set_terminator(
        &mut self,
        block: BlockId,
        term: Terminator,
    ) -> Result<(), Self::Error>;
}

pub trait IrVerifier {
    type Error;

    fn verify_module(&self, module: &Module) -> Result<(), Vec<Self::Error>>;
    fn verify_function(&self, function: &Function) -> Result<(), Vec<Self::Error>>;
}
```

### 各层职责

**`ModuleBuilder`**

- 拥有 `Module`，负责全局变量、函数定义、外部/运行时函数声明；
- 频率低，不需要和函数内部的 builder 共享状态；
- `function_mut` 返回单个函数的可变借用，之后交给函数级 builder。

**`FunctionBuilder`**

- 只操作一个函数，负责 block 创建、块参数、指令追加、terminator 设置；
- 即时检查：一个 block 只能有一个 terminator、块参数与跳转实参数量/类型一致、
  指令的 SSA 值在同一函数内唯一；
- 热路径，默认实现为 `DefaultFunctionBuilder<'a>`，内部持有 `&'a mut Function`。

**`IrVerifier`**

- 全量检查：ID 唯一、SSA 支配关系、块参数与所有前驱实参匹配、全局初始化器长度、
  函数签名等；
- 默认实现 `DefaultVerifier`；
- 在 lowering 完成后、以及每个优化 pass 后（debug 构建）运行。

### 默认实现

- `DefaultModuleBuilder`：持有 `Module`，实现 `ModuleBuilder`；
- `DefaultFunctionBuilder<'a>`：持有 `&'a mut Function`，实现 `FunctionBuilder`；
- `DefaultVerifier`：实现 `IrVerifier`；
- 测试可用 mock builder（记录调用序列）或宽松 verifier；
- 以后接 LLVM 校验可以增加 `LlvmCompatibleVerifier`，不改变数据模型。

### 为什么用 trait 而不是自由函数

- lowering、优化 pass、测试可以替换构造/验证实现；
- 两层接口分别约束“模块级”和“函数级”不变量，避免一个巨大的 builder；
- 默认实现是具体类型，需要动态分派时再 `&mut dyn FunctionBuilder`；
- 数据模型保持普通结构体，builder 状态不写进 IR 节点。

## AST 到 IR 的 lowering 约定

### 类型映射

| SysY | 主 IR |
|---|---|
| `int` | `i32` |
| `float` | `f32` |
| `int[n]` | `[i32, n]`（行优先） |
| `int[n][m]` | `[[i32, m], n]` |
| 数组形参 `int a[]` | `*i32` |
| 数组形参 `int a[][m]` | `*[i32, m]` |
| `void` | `void` |

### 存储与表达式

- 全局变量/常量：`Module::globals`，初始化数据直接使用 AST 的 `initializer_value`
  （全局 const/变量折叠值已在 parser 阶段准备好）。
- 局部标量：`alloc` + `load/store`；后续 mem2reg。
- 局部数组：`alloc`，多维下标用 `getelementptr` 逐维计算。
- 字面量：`Constant::Int` / `Constant::Float`。
- 算术/比较：按 AST 已插入的 int/float 转换生成对应指令。
- 赋值：左值先求地址，再 `store`；需要表达式值时从同一地址 `load`。
- 函数调用：按 AST 函数签名生成 `call`，参数已由 parser 做了隐式转换。
- 短路 `&&`/`||`：展开为 basic block + 条件分支。
- `if`/`while`/`break`/`continue`：basic block + 带块参数/带实参的 `br/jump`。
- 合流值：在目标块创建块参数；前驱的 `br/jump` 传入对应值。

### 运行时函数

按需在 `Module` 中声明 SysY 运行时库函数：`getint`、`getch`、`getfloat`、
`getarray`、`getfarray`、`putint`、`putch`、`putfloat`、`putarray`、`putfarray`、
`starttime`、`stoptime`。`putf` 因 SysY 文法无字符串字面量，暂不声明。

## 调试信息（Span）：V1 从简

这是练习项目，调试信息不作为 IR 的核心能力。V1 的策略是：

- **IR 节点不保存 Span**，也不建立跨 pass 的 `DebugInfo` 旁表；
- lowering 时可以使用临时 `Span` 立即生成诊断（例如类型不匹配、非法下标），
  一旦离开 lowering 阶段就丢弃；
- dump、codegen、优化都不读取 Span；
- **不承诺**优化/变换后的源码定位，因此也不存在“旁表失效策略”的负担；
- 块参数和 dump 出来的 `phi` 都不记录来源 Span。

如果以后确实需要调试信息（例如生成 `!dbg` 或汇编注释），再以可选 feature 的形式
增加：

```text
feature = "debug-info"
```

届时再引入稳定 `ValueId` + `Vec<Option<Span>>` 的旁表，并规定变换 remap 规则；
它不应该反向影响主 IR 的类型和接口。当前阶段不实现。

## Verifier 与错误处理

第一版 verifier 至少检查：

- 每个 block 以 terminator 结尾；
- 值/类型引用合法，函数签名与调用参数匹配；
- `load/store/getelementptr` 的指针类型匹配；
- 同一函数内 block/instruction ID 唯一；
- 块参数数量、类型与所有前驱跳转实参匹配；
- 存在多个前驱的块（非 entry）必须通过块参数接收合流值；
- 全局初始化数据的类型/长度正确。

错误返回结构化 `IrError`，不要 panic。Verifier 由 `IrVerifier` trait 提供默认实现；
需要 LLVM 兼容性检查时，可以再实现一个 `LlvmVerifier`，而不改主 IR 数据。

## 与 Koopa IR 的关系

Koopa IR 只是**可选实验目标**：

- 默认构建不编译 `koopa`（`sysyust_koopa_ir` 的 feature 默认关闭）；
- 它只支持 `i32`，无法覆盖 SysY2022 float；
- 可以用于 int-only 的教学对比、文本 IR 参考或实验后端；
- 主链路始终是 `sysyust_ir`，下游 codegen 不直接依赖 Koopa。

详见 [koopa-ir.md](koopa-ir.md)。

## 外部依赖策略

- `sysyust_ir`：**不引入外部 IR/LLVM 依赖**，只用标准库和 `sysyust_util`；
- `sysyust_codegen`：第一版同样无外部依赖，直接生成 RISC-V 文本汇编；
- 若未来要接 LLVM，作为可选 feature/crate（`sysyust_llvm_export`）加入，
  不改变主 IR 的公共接口；
- `koopa` 仅在 `sysyust_koopa_ir` 的 `koopa` feature 下引入，版本固定 `=0.0.11`。

## 里程碑

| 里程碑 | 内容 | 验收 |
|---|---|---|
| I0 | 类型/模块/函数/基本块参数/指令定义 + LLVM 语法 dump（块参数降 phi） | 单元测试、pretty 稳定 |
| I1 | `ModuleBuilder` / `FunctionBuilder` / `IrVerifier` trait + 默认实现 | 非法 IR 返回结构化错误 |
| I2 | int-only AST → 主 IR | IR snapshot / interpreter 对照 |
| I3 | 数组、全局变量、控制流、函数调用 | 官方 int 用例 |
| I4 | float 类型与运算 | 官方 float 用例 |
| I5 | RISC-V codegen（主 IR → asm） | qemu/spike 运行对比 |
| I6 | 寄存器分配与性能优化 | performance 用例 |

## 已确定的实现约定

1. **函数参数单独存放**，entry block 没有块参数；块参数只用于 CFG 合流。
2. **主 dump 输出 LLVM 语法**：块参数在打印时降级为 phi；内部调试可用块参数
   形式，但不是 LLVM 语法。
3. 可选提供 `parse_llvm` 作为测试工具，把 LLVM 文本规范化回块参数，不进入主流程。
4. **Builder 分两层**：`ModuleBuilder` 拥有模块并处理全局/函数声明；
   `FunctionBuilder` 借用单个函数，处理基本块、块参数、指令和 terminator。
5. **V1 不维护 Span 旁表**；只在 lowering 内做临时诊断。需要时再以可选
   `debug-info` feature 增加，不改变主 IR 接口。

这些约定不会影响 `ir_emitter` / `codegen` 的 crate 边界；边界已经由 `sysyust_ir` 固定。
