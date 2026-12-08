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
5. **内存模型与内存格式显式定义。**
   `Module` 携带 `DataLayout`（V1 固定 RV64 / LP64D）；类型的 size/align、数组行优先布局、
   全局初始化镜像、`alloca` 只在 entry block、自然对齐访问、禁止类型双关和聚合
   load/store 都在“内存模型与内存格式”一节固定，lowering/verifier/codegen 共用。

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
  也不依赖外部 IR。I0/I1（数据模型/Builder/Verifier/dump）已实现，见 `lib/ir`。
- `sysyust_ir_emitter`：`sysyust_ast::Program` → `sysyust_ir`。
- `sysyust_codegen`：`sysyust_ir` → RISC-V 汇编。
- `sysyust_koopa_ir`：可选的 Koopa 适配层，默认不参与构建；只作为实验目标，
  不进入主链路。
- `sysyust_interpreter`：规划中的 AST 解释器（尚未实现），将作为 lowering 的语义
  参考实现；当前 `lib/interpreter/src/lib.rs` 仍为空骨架。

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

记号约定：下文用 `i32` / `f32` / `[T, n]` / `*T` 指代 `Type::I32` / `Type::F32` /
`Type::Array` / `Type::Pointer`。dump 时 `I32` 打印为 LLVM 的 `i32`，
**`F32` 打印为 LLVM 的 `float`**（LLVM 类型系统没有 `f32` 关键字）；
`*T` 在 opaque pointer 语法下统一打印为 `ptr`。

### 目标数据布局（DataLayout）

“类型形状”与“目标数据布局”分离：`TypeId` 只描述类型的形状（`i32`、`[T, n]`、`*T` 等），
而指针宽度、端序这类目标相关参数集中在 `Module` 携带的一份 `DataLayout` 中，由
lowering、verifier、dump 和 codegen 共同使用，避免目标参数散落在各层。

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DataLayout {
    /// 指针宽度（字节）：V1 固定 RV64，`pointer_bytes = 8`。
    pointer_bytes: u32,
    /// 栈/帧对齐（字节）：RISC-V psABI 要求 16。
    stack_align: u32,
    /// 端序。V1 固定为 `true`（RISC-V psABI 使用小端）。
    little_endian: bool,
}

impl DataLayout {
    /// V1 的交付目标：RV64GC / LP64D（官方 RISC-V 运行时库为 RV64 静态库）。
    const fn rv64() -> Self {
        Self { pointer_bytes: 8, stack_align: 16, little_endian: true }
    }
    /// 仅用于单元测试/未来 RV32 目标，不是 V1 的交付 ABI。
    const fn rv32() -> Self {
        Self { pointer_bytes: 4, stack_align: 16, little_endian: true }
    }
    /// dump 头部使用的 canonical RISC-V datalayout 字符串（与 clang/LLVM 一致）。
    const fn datalayout_string(self) -> &'static str {
        match (self.pointer_bytes, self.little_endian) {
            (4, true) => "e-m:e-p:32:32-i64:64-n32-S128",
            (8, true) => "e-m:e-p:64:64-i64:64-i128:128-n32:64-S128",
            // V1 只允许小端；非法组合在 verifier 中被拒绝。
            _ => "e-m:e-p:32:32-i64:64-n32-S128",
        }
    }
}
```

- **V1 固定 RV64（LP64D，GC 扩展）**。依据：SysY2022 的 RISC-V 赛道要求 64 位
  （2023/2025/2026 技术方案均为 RV64GC，官方 RISC-V 运行时库 `libsysy_riscv.a`
  是 ELF64 / LP64D），而本项目后端明确是 RISC-V；2022 年本届比赛本身的平台是 ARM，
  与本项目的 RISC-V 目标无关。`DataLayout::rv64()` 因此是默认值。
- `DataLayout::rv32()` 只保留给单元测试/未来扩展；**V1 的 codegen 只支持 RV64**，
  用 RV32 的 IR 即使 verifier 通过也不能交付（否则与官方 RV64 `sylib` ABI 不兼容）。
- 指针宽度只影响“指针值”的宽度、`ptr` 值占用的寄存器/栈槽宽度以及函数调用 ABI。
  SysY 程序不会产生指针类型的变量、数组或全局对象（没有 `&`、没有指针声明），
  因此 **SysY 可见对象（`i32`/`f32`/数组）的布局与指针宽度无关**，在 RV32/RV64
  下相同。
- 注意：AST 侧 `lib/ast/src/ast_type.rs` 的 `WORD_SIZE = 4` 只对 `i32`/`f32` 成立；
  它把 `Pointer`/`Func` 的 `ty_size` 也当作 4 只是占位近似，**IR 不继承这个近似**：
  指针宽度由 `DataLayout` 给出，函数类型没有尺寸。AST 的类型尺寸不应被后端直接使用。
- `DataLayout` 不进入类型驻留表；需要尺寸/对齐时用 `size_of`/`align_of`
  （见下节）按 `DataLayout` 计算。**IR 的 size/align 不得复用 AST 的 `TypeTable::ty_size`**：
  AST 的宽度假设只是 V1 目标选择的依据，且它把 `Pointer`/`Func` 也当作 4 字节。

### 类型的尺寸与对齐

只有**有尺寸类型**（sized object type）可以作为内存对象。它由 `i32`、`f32` 和
由它们组成的数组递归定义：

```rust
impl Module {
    /// 类型作为内存对象的字节数；`void`/函数类型/指针类型返回 `None`。
    fn size_of(&self, ty: TypeId) -> Option<usize>;
    /// 类型的自然对齐（字节）；不可作为对象的类型返回 `None`。
    fn align_of(&self, ty: TypeId) -> Option<usize>;
}
```

| 类型 | size | align | 可作为内存对象 | 内存中的表示 |
|---|---:|---:|---|---|
| `i32` | 4 | 4 | 是 | 32 位二补码，小端 |
| `f32` | 4 | 4 | 是 | IEEE-754 binary32，小端 |
| `[T, n]` | `n * size(T)` | `align(T)` | 是 | 行优先、连续、元素间无 padding |
| `ptr T` | — | — | 否 | 指针值宽度 = `pointer_bytes`，但指针类型不是对象类型 |
| `void` | — | — | 否 | 仅函数返回类型 |
| `fn(...) -> ...` | — | — | 否 | 仅函数签名/被调用者值 |

规则：

1. 自然对齐：`align(i32) = align(f32) = 4`，`align([T, n]) = align(T)`；所有对齐都是
   2 的幂。指针类型不是对象类型，不参与 `size_of`/`align_of`；指针值的宽度由
   `DataLayout::pointer_bytes` 给出。
2. `size(T)` 一定是 `align(T)` 的整数倍（叶子都是 4 字节，数组尺寸是元素尺寸之和），
   所以**数组内部、数组之间都不存在 padding**；任意嵌套数组的镜像等价于一段连续的
   `i32`/`f32` 序列。
3. 数组长度允许为 0（parser 目前接受“非负常量维度”）：`[T, 0]` 的 size 为 0，
   align 仍为 `align(T)`，不能解引用其中元素。但 **V1 拒绝零尺寸的内存对象**：
   `alloca`/全局对象不能使用 `size_of == 0` 的类型；lowering 遇到 parser 接受的
   0 维数组时报告诊断（官方用例不会出现）。
4. 没有 `i8`/`i16`/`i64`、struct/union/packed、位域：SysY 的标量只有 32 位
   `int`/`float`，所以内存格式中不存在字节粒度访问、结构体 padding 或布局歧义。
5. 指针类型本身**不是对象类型**（V1 不允许 `alloca *T`、`*T` 数组、全局指针对象），
   因此不会出现 `**`、指针数组和指针类型 punning；`ptr` 只作为 SSA 值和形参出现。
6. 具体对象的地址由 codegen 决定（栈槽/符号），但必须满足该对象的 `align_of`；
   IR 层只产生自然对齐的访问，不表达非对齐访问。

### 模块、函数与基本块

```rust
struct Module {
    data_layout: DataLayout,
    /// 模块私有的 IR 类型驻留表（与 AST 的 `TypeTable` 分开）；
    /// 所有 `TypeId` 都是它的索引。
    types: TypeTable,
    globals: Vec<Global>,
    functions: Vec<Function>,
}

/// 函数签名：参数类型列表 + 返回类型。
struct FunctionType {
    params: Vec<TypeId>,
    ret: TypeId,
}

struct Function {
    name: String,
    signature: FunctionType,
    /// 函数形参的 SSA 值（在入口块之前定义），与 `values` 中的
    /// `ValueKind::FunctionParam(i)` 一一对应。
    params: Vec<ValueId>,
    /// true：只有声明，`blocks` 为空，dump 为 `declare`；
    /// false：有函数体，必须至少有一个 entry block。
    is_declaration: bool,
    blocks: Vec<BasicBlock>,
    /// 函数级 SSA 值 arena；`ValueId` 是它的索引，所有 SSA 值的类型从这里取。
    values: Vec<ValueData>,
}

struct BasicBlock {
    name: String,
    /// 块参数：合并值的唯一内部表示；类型从 `Function::values` 取。
    params: Vec<ValueId>,
    instructions: Vec<Instruction>,
    /// 构造期可为 `None`；verifier 要求定义中的每个块最终都有 terminator。
    terminator: Option<Terminator>,
}

/// 一个 SSA 值：类型 + 定义方式。`Function::values[ValueId]` 就是该值。
struct ValueData {
    ty: TypeId,
    kind: ValueKind,
}
```

规则：

- entry block 没有参数；函数形参通过 `Function::params` 提供（形参 SSA 值在入口块之前定义）；
- `Function::values` 是 SSA 值的唯一来源：`type_of(ValueId)` 就是
  `Function::values[id].ty`，verifier、GEP 类型推导、dump 都从这里取类型；
- 只有带多个前驱的合流块才需要块参数；
- 跳转时实参按位置绑定到目标块参数，类型和数量必须匹配；
- 多个前驱边向同一块传值，本质上是 **parallel copy**：所有实参在跳转时同时生效，
  不能有先后依赖。Builder 必须显式表达这个语义，避免实现成顺序赋值；
- 函数形参类型只能是 `i32`、`f32` 或 `*T`（`T` 为有尺寸类型）；返回类型只能是
  `void`、`i32`、`f32`。SysY 没有指针返回值，也没有按值传递的数组/聚合类型；
- **V1 限制块参数类型只能是 `i32`/`f32`**：SysY 的数组不是一等值，合流值只可能是
  标量；这样“指针值只属于一个对象”的 provenance 不变量对合法 IR 成立（见别名一节）。

### 标识（ID）

```rust
struct GlobalId(u32);    // 索引 Module::globals
struct FunctionId(u32);  // 索引 Module::functions（声明和定义共用）
struct BlockId(u32);     // 索引 Function::blocks
struct ValueId(u32);     // 索引 Function::values
/// 指令在块内的位置。删除/重排指令会影响该 id，pass 必须显式 remap。
struct InstructionId { block: BlockId, index: u32 }
```

- 全部 ID 都是 newtype，不裸露 `usize`，避免不同实体混用；
- `InstructionId` 用于 `ValueKind::Instruction`；V1 的 `(block, index)` 形式对只追加
  指令的 lowering 够用，mem2reg 等会删除指令的 pass 必须同时更新引用其结果的
  `ValueKind`（或提供 remap 表）。如果后续 pass 需要稳定 id，再改成函数级指令 arena。

### 全局对象与常量（Global / Constant）

被 `ValueKind::Global(GlobalId)` 引用的全局对象定义为：

```rust
struct Global {
    name: String,        // 模块内唯一；dump 为 `@name`
    ty: TypeId,          // 必须是 sized object type：i32/f32/数组
    init: GlobalInit,
    is_const: bool,      // const 全局：dump 为 `constant`，codegen 可放只读段
}

enum GlobalInit {
    /// `zeroinitializer`：`size_of(ty)` 字节全部为 0。
    Zero,
    /// 行优先平铺的叶子常量；长度必须等于 `leaf_count(ty)`。
    Leaves(Vec<Constant>),
}

/// 标量常量（叶子）。没有指针常量、没有未定义值（undef）。
enum Constant {
    Int(i32),          // i32 二补码
    Float(f32),        // IEEE-754 binary32
}
```

- 全局对象在程序整个生命周期内存在，`ValueKind::Global(g)` 对应的 SSA 值类型是
  `*Global.ty`，即“全局对象的地址”（与 LLVM 中 `@g` 作为指针值一致）；
- `GlobalInit` 是本项目对 AST 的 `ConstValue::Array` 的**平铺**表示：AST/parser 已经
  把初始化器按行优先展开、补零到 `leaf_count(ty)`（见 `lib/parser/src/builder.rs`
  的 `build_array_initializer`），所以 IR 不再保存嵌套花括号结构；
- 没有显式初始化器的全局对象用 `GlobalInit::Zero`（C/SysY 的静态存储期零初始化）；
  `const` 全局必须有初始化器（parser 已保证）；
- `GlobalInit` 只允许常量，**不允许地址常量/重定位**（SysY 没有 `&`、没有指针字面量），
  因此全局初始化数据可以在编译期完整确定；
- `name` 在模块的**全局命名空间**内唯一：全局变量、函数定义/声明、运行时库声明
  共享 LLVM 的 `@` 命名空间（`@g` 与 `@f`、`@getint` 不能重名）。
- 顶层 `const` 对象（标量和数组）都生成 `Global` 以保持翻译忠实；`const` 标量的
  使用已在 parser 阶段折叠，通常不会产生 `load`，优化 pass 可以删除未被引用的
  `const` 全局。

### 值与指令

采用 typed SSA。SSA 值本身保存在 `Function::values: Vec<ValueData>` 中，
`ValueData.kind` 表示它的定义方式：

```rust
enum ValueKind {
    /// 标量常量；类型由变体唯一决定（Int -> i32，Float -> f32）。
    Constant(Constant),
    /// 全局对象的地址；类型 = `*Global.ty`。
    Global(GlobalId),
    /// 被调用函数的值；类型 = 函数签名。
    Function(FunctionId),
    /// 函数形参；`u32` 是它在 `Function::params` 中的序号。
    FunctionParam(u32),
    /// 块参数；`(block, index)` 定位 `BasicBlock::params`。
    BlockParam { block: BlockId, index: u32 },
    /// 指令结果；通过 `InstructionId` 定位。
    Instruction(InstructionId),
}

enum Instruction {
    /// 在栈帧中分配一个 `ty` 类型的新对象，结果类型为 `*ty`。
    Alloca(TypeId),
    /// 从 `ptr` 指向的对象读取一个标量：`ptr: *T`，结果类型 `T`
    /// （`T` 只能是 `i32`/`f32`，见“内存模型与内存格式”）。
    Load { ptr: ValueId },
    /// 向 `ptr` 指向的对象写入一个标量：`value: T`，`ptr: *T`。
    Store { value: ValueId, ptr: ValueId },
    /// 类型化的地址计算；`base: *T0`，结果类型由索引类型推导。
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

**没有 `Phi` 指令**。合并值就是目标块入口的块参数（`ValueKind::BlockParam`）；
前驱在 `Jump`/`Branch` 的实参列表里提供值。这样 CFG 变换时只需要改“边上的实参”，
不需要扫描后继块里所有 phi 的 incoming 列表。

局部变量仍然可以先用 `alloca/load/store` 表达；后续 mem2reg 时，
被提升的变量在合流点变成块参数，而不是 phi。

### 指令的结果类型

每条指令的结果类型由操作数类型和指令语义唯一确定，并写进该结果值的
`ValueData.ty`；Builder/Verifier 用 `type_of(ValueId)` 检查 SSA（`Alloca`/`Load`/
`GetElementPtr` 的结果类型见下表）：

| 指令 | 结果类型 | 说明 |
|---|---|---|
| `Alloca(T)` | `*T` | `T` 必须是有尺寸类型 |
| `Load { ptr: p }` | `T` | `p: *T`，`T ∈ {i32, f32}` |
| `Store { .. }` | 无 | 无结果值 |
| `GetElementPtr { base, indices }` | `*T_result` | 按 LLVM 索引规则逐层推导（见内存一节） |
| `Binary { op, lhs, rhs }` | `lhs` 的类型 | `i32` 或 `f32`；两操作数同型 |
| `Compare { pred, .. }` | `i32` | 结果是 0/1 |
| `IntToFloat` | `f32` | 操作数 `i32` |
| `FloatToInt` | `i32` | 操作数 `f32` |
| `Call { callee, .. }` | 被调函数返回类型 | `void` 调用无结果值 |

## 内存模型与内存格式

主 IR 是“typed SSA + 显式内存操作”的 IR：控制流合并用块参数，而所有可寻址对象都通过
`alloca/load/store/getelementptr` 访问。lowering 先产生**内存形式**的 IR（局部变量落栈），
可选 mem2reg 再把不取地址的标量提升为 SSA 值。这里的“内存形式”指 lowering 直接产出的、
用 `alloca/load/store` 表达局部变量读写的 IR 形态（与之相对的是 mem2reg 之后的 SSA 形态）。
本节定义内存形式 IR 的完整语义：地址空间、对象、布局、指针/GEP、load/store、别名与访问顺序。
**本节是内存格式的规范性章节**；其他章节中涉及内存的表述只是摘要，若与本节冲突以本节为准。
本次设计审查的发现与决策记录见 [ir-design-review.md](ir-design-review.md)。

### 地址空间

- 只有一个**平坦、字节寻址**的地址空间：地址宽度是 `DataLayout::pointer_bytes` 字节，
  对象按字节线性排列；无分段、无地址空间编号、无地址空间转换。
- 小端序；`i32` 为 32 位二补码，`f32` 为 IEEE-754 binary32。
- 没有 `volatile`/`atomic`/fence，程序按单线程语义执行。
- 没有 `ptrtoint`/`inttoptr`/`bitcast`，没有指针比较，也没有 `getelementptr` 之外的
  指针算术。因此指针的来源（provenance）在 IR 中是静态可追踪的。

### 内存对象

内存中的“对象”（object）只有三类：

| 对象 | 产生方式 | 生命周期 | 大小/对齐 |
|---|---|---|---|
| 栈对象 | `alloca(T)` | 从函数入口到函数返回 | `size_of(T)` / `align_of(T)` |
| 全局对象 | `Global { ty, .. }` | 整个程序运行期 | `size_of(ty)` / `align_of(ty)` |
| 调用者对象 | 调用方通过指针形参传入 | 由调用方决定 | 调用方对象的类型，被调函数只知道 `*T` 视图 |

不变量：

1. **对象身份唯一**：每个 `alloca`、每个全局对象都是互不重叠的独立对象。
2. 每个指针值都有确定的来源，最多属于一个对象：
   - `alloca(T)` 的结果和 `ValueKind::Global(g)` 指向各自对象的起始地址；
   - `getelementptr` 的结果指向其 base 所属对象内部的某个子对象：
     - 对 `alloca`/全局对象，base 指向整个对象，结果不能越出该对象；
     - 对指针形参，base 指向调用者对象中的某个 `T0` 元素，GEP 可以在调用者对象内
       跨过多个 `T0`，但不能越出调用者对象；
     越界是程序 UB，不改变 IR 的合法性（见 GEP 一节）。
   - 指针形参指向调用者的对象；被调函数只知道它满足 `*T` 的类型约束，不知道该
     对象是栈对象还是全局对象。
   - V1 **没有空指针常量/null 值**（SysY 没有 `0` 转指针、没有 `&`）。
3. 指针**不能逃逸**：SysY 没有指针变量、指针返回值、`&`，所以
   - 被调函数无法从指针形参得到指向自己 `alloca` 对象的指针；
   - 被调函数的 `alloca` 对象不可能被调用者或形参别名；
   - 指针值不可能存进内存（指针不是对象类型）。
4. 对象内容：
   - `alloca` 出来的对象**未初始化**，内容是未定义值；读之前必须先写
     （SysY 层读取未初始化局部变量是 UB，见 load/store 一节）；
   - 全局对象总有确定的初始内容（`GlobalInit`，缺省为全零）；
   - 指针形参指向的对象内容由调用者决定。
5. 指针类型 `*T` 的 `T` 必须是有尺寸类型（`i32`/`f32`/数组）；V1 没有 `*void`、
   `**T`、函数指针、指针数组。

### 数组的内存布局

`[T, n]` 的布局是行优先、连续的 `n` 个 `T`，没有长度前缀/header/padding：

```text
[T, n]：下标 i 的字节偏移 = i * size(T)
```

多维数组 `int a[D0][D1]...[Dk]` 在 IR 中右嵌套为 `[D0 x [D1 x ... [Dk x i32]]]`；
叶子 `(i0, i1, ..., ik)` 的字节偏移：

```text
offset(i0, ..., ik) = i0 * (D1*...*Dk*4) + i1 * (D2*...*Dk*4) + ... + ik * 4
```

对 `int m[2][3]`（`[2 x [3 x i32]]`）：

| 元素 | 字节偏移 |
|---|---:|
| `m[0][0]` | 0 |
| `m[0][1]` | 4 |
| `m[0][2]` | 8 |
| `m[1][0]` | 12 |
| `m[1][1]` | 16 |
| `m[1][2]` | 20 |

- 数组元素类型只能是 `i32`/`f32`/数组；数组整体尺寸等于叶子尺寸之和。
- **数组不是一等值**：不能整体 `load`/`store`，不能按值传参/返回，不能整体赋值。
  数组只能通过 `getelementptr` 得到元素/子数组的指针，再逐个 `load/store` 叶子。
- AST 的数组初始化器在 parser 阶段已按上述行优先顺序平铺并补零
  （`lib/parser/src/builder.rs` 的 `build_array_initializer`），IR 直接使用叶子序列。

### 全局对象的内存格式

`Global` 的存储镜像就是 `size_of(ty)` 字节的连续内存，字节表示由叶子类型决定：

- `Constant::Int(v)` → 4 字节小端二补码；
- `Constant::Float(v)` → 4 字节小端 IEEE-754 binary32（`f32::to_bits()`）；
- 数组叶子按行优先顺序依次写入，相邻叶子之间没有 padding；
- `GlobalInit::Zero` → 整块 `size_of(ty)` 字节为 0；
- 没有显式初始化器的全局对象（AST `initializer_value == None`）用 `Zero`。

`is_const` 的语义：

- `const` 全局必须有完整初始化器（parser 保证）；LLVM dump 用 `constant` 而不是
  `global`，codegen **可以**把它放在只读段（如 `.rodata`）；
- 通过任何指针（包括数组退化后传给 `getarray` 这类会写内存的运行时函数）写入
  `const` 对象是 **UB**；V1 依赖这一 C 风格约定，不要求 verifier 做流敏感检查；
- `const` 标量的使用在 parser 阶段已折叠为常量，通常不产生 `load`；但需要它的地址时
  （例如把 `const` 数组传给 `putarray`），emitter 仍为它生成全局对象/栈对象作为存储。

### 栈对象与 alloca

`alloca(T)` 的语义：

- 在当前函数的栈帧中分配一个**新的、独立的** `T` 类型对象，结果类型 `*T`；
- 对象内存在写入前是未定义值；对象在函数返回后失效；
- 递归调用时每次调用有自己的一套 `alloca` 对象；
- 对象大小固定（类型静态确定）；**没有 VLA / 动态 alloca / stacksave / restore**；
- 没有显式 `free`；栈帧由 codegen 按函数整体分配。

放置规则（V1）：

1. **`alloca` 只允许出现在 entry block**。lowering 把所有局部对象（标量、数组、需要
   地址的 `const` 数组）的 `alloca` 提升到入口块，保证栈帧大小在函数入口固定。
2. `alloca` 的**执行位置**（入口块）与对象**初始化/使用的位置**（声明点、赋值点）分离：
   例如循环体内的 `int a[3] = {1, 2, 3};`，`alloca [3 x i32]` 在入口块，但三条
   `store` 仍在循环体里每次迭代执行（SysY/C 语义：每次进入声明都重新初始化）。
3. 每个局部声明对应自己的 `alloca` 对象；IR 层不做对象复用/栈槽着色；codegen 只有在
   对生命周期做完整分析后才允许合并不同对象（V1 不要求）。
4. `alloca` 的类型必须是有尺寸类型（`i32`/`f32`/数组）；不允许 `alloca void`、
   `alloca fn`、`alloca ptr`。

### 指针与 getelementptr

指针值在内部 IR 中是 typed 的：`*T` 由 `Pointer(TypeId)` 表示；dump 时使用 LLVM
opaque pointer 语法，统一打印成 `ptr`（见 dump 一节）。

#### GEP 的索引语义（与 LLVM 一致）

`getelementptr { base, indices }` 的 `base` 是 `*T0`；索引列表至少一个，类型均为 `i32`。
从 `T0` 开始逐层“走”类型：

1. `current = T0`；`offset = idx[0] * size(T0)`（第一个索引是**指针索引**，以整个 `T0`
   对象为单位跨步）；
2. 对 `j = 1..`：要求 `current = [E, n]`，`offset += idx[j] * size(E)`，`current = E`；
3. 结果类型是 `*current`，结果地址是 `base_addr + offset`。

- 索引个数是 `1 + k`，`k` 是进入的聚合层数（`k` 不能超过数组嵌套深度，即不能索引到
  非聚合类型）；索引多于数组嵌套深度是**非法 IR**，verifier 拒绝。
- 索引值是有符号 `i32`；在 RV64 上计算地址时先符号扩展到 64 位；地址运算按指针宽度回绕。
- **GEP 带 inbounds 语义**：对程序有定义（well-defined）的执行，结果必在 base 所属对象
  （`alloca`/全局对象/调用者对象）范围内；越界是程序 UB。对指针形参，边界是调用者的
  对象（IR 不知道其范围），GEP 的第一个索引可以在调用者对象内跨过多个 `T0`。
- 本项目 IR **不建模 poison/undef**：越界 GEP 不产生“毒值传播”，而是整个程序无定义。
  因此优化可以依赖“在无 UB 的程序里，GEP 结果只指向 base 所属对象的子对象”。
- dump 打印 `getelementptr inbounds ...`，与上述语义承诺一致。
- 对可静态判定越界的常量下标（base 是 `alloca`/全局对象且索引全为常量），V1 的 verifier
  只做 **lint/诊断**，不把 UB 程序判为非法 IR；类型层的合法性仍照常检查。

#### lowering 映射

设数组变量/对象的基类型为 `T = [D0 x [D1 x ... x leaf]]`：

| 场景 | base 类型 | GEP 索引列表 | 结果类型 |
|---|---|---|---|
| 局部/全局数组 `a`，访问 `a[i0][i1]...` | `*T`（指向整个对象） | `[0, i0, i1, ...]` | `*leaf` / `*子数组` |
| 数组形参 `int a[][D1]...`，访问 `a[i0][i1]...` | `*[D1 x ...]`（已退化为首元素指针） | `[i0, i1, ...]` | `*leaf` / `*子数组` |
| 数组退化（`ArrayToPointer`，局部/全局） | 局部/全局：`*T`；形参本身已是退化指针 | 见下方公式（全 0 索引）；形参不加 GEP | 指向目标元素/子数组的指针 |
| 子数组退化（如 `a[i0]`） | 由上一层 GEP 得到 | 先按公式退化该子数组，再接在已有索引后 | 指向子数组首元素的指针 |
| 标量变量 | `*i32`/`*f32` | 不需要 GEP | — |

**数组退化（`CastKind::ArrayToPointer`）的精确规则**：IR 没有 bitcast，退化必须物化成
一条 GEP。设源数组类型 `A`，目标指针的 pointee 类型 `T`（`A` 的某个数组后缀或叶子
类型），`DA`/`DT` 分别是 `A`/`T` 的数组层数（非数组为 0），则：

```text
getelementptr inbounds A, ptr %a, i32 0, i32 0, ...   // 共 1 + (DA - DT) 个 0
```

结果类型是 `*T`。例：

| SysY 退化 | DA | DT | GEP 索引 |
|---|---:|---:|---|
| `int a[4]` → `int b[]` | 1 | 0 | `[0, 0]` |
| `int a[3][4]` → `int b[][4]` | 2 | 1 | `[0, 0]` |
| `int a[3][4]` → `int b[]`（parser 允许 leaf 匹配） | 2 | 0 | `[0, 0, 0]` |
| `int a[2][3][4]` → `int b[][4]` | 3 | 1 | `[0, 0, 0]` |

parser 的 `coerce_argument` 允许 `element == base || leaf == base` 两种退化
（`lib/parser/src/builder.rs`），所以必须按上表计算，不能只写死 `[0, 0]`；
建议在 `sysyust_ir_emitter` 里提供共享 helper 并加单元测试。

要点：

- 第一个 GEP 索引是“指针索引”：对指向**整个数组对象**的指针（局部/全局数组）固定传
  `0`，随后才是 SysY 的第一个下标；对**数组形参**，SysY 的第一个下标直接作为指针索引
  （因为形参类型已经省略了第一维）。
- 多维访问既可以一次性生成 `[0, i0, i1, ...]`，也可以逐层生成 `[0, i0]` 再在结果指针上
  生成 `[0, i1]`；两者等价，dump/codegen 不区分。
- 叶子元素是 `i32`/`f32`；对叶子指针做 `load/store` 即读写数组元素。

#### 示例

```llvm
; int g[2][3]; int f(int a[][3], int i, int j) { a[i][j] = g[1][2]; return a[i][j]; }
@g = global [2 x [3 x i32]] zeroinitializer, align 4

define i32 @f(ptr %a, i32 %i, i32 %j) {
entry:
  ; g[1][2]：base 是 @g（*[2 x [3 x i32]]），先 0 跨过指针，再 1、2
  %p1 = getelementptr inbounds [2 x [3 x i32]], ptr @g, i32 0, i32 1, i32 2
  %v = load i32, ptr %p1, align 4
  ; a[i][j]：形参 a 是 *[3 x i32]，第一个下标 i 直接是指针索引
  %p2 = getelementptr inbounds [3 x i32], ptr %a, i32 %i, i32 %j
  store i32 %v, ptr %p2, align 4
  %r = load i32, ptr %p2, align 4
  ret i32 %r
}
```

### load / store

- `load { ptr }`：`ptr: *T`，`T ∈ {i32, f32}`，结果是 `T`；
- `store { value, ptr }`：`value: T`，`ptr: *T`，`T ∈ {i32, f32}`，无结果；
- **V1 不允许聚合 load/store**：数组不是一等值；也不允许 `ptr` 类型的 load/store，
  因为 V1 没有指针对象。需要整体复制数组时由 lowering 展开成逐叶子 `load/store`
  （未来可用 `memcpy` 内建，见“后续扩展”）。
- 访问必须自然对齐：`i32`/`f32` 的地址是 4 的倍数；IR 只构造对齐访问，不表达非对齐
  访问。dump 会打印 `align 4`（派生自类型，见 dump 一节）。
- 值的字节表示由类型唯一决定：`i32` → 4 字节小端二补码；`f32` → 4 字节小端
  IEEE-754 binary32。`store` 写入整个值，`load` 读出整个值，没有部分写/位域访问。
- **禁止类型双关**：同一内存位置不允许用不同类型读写；`int`/`float` 的转换只能用
  `IntToFloat`/`FloatToInt` 指令（即 `fcvt` 语义），不能“store i32 再 load f32”。
  这与 typed pointer 模型一致，也让别名/优化分析简单。
- 未初始化内存：读一个从未被写过的 `alloca` 对象得到未定义值；SysY 语义下读取
  未初始化的局部变量是 UB。verifier 不做流敏感的“先写后读”检查，该不变量由
  lowering 和 SysY 程序本身保证。
- `load/store` 都是 non-volatile、非原子的普通访问；单线程模型下没有数据竞争。

### 别名与内存序

别名规则（优化 pass 可以依赖）：

1. 不同的 `alloca` 对象互不别名；不同的全局对象互不别名；`alloca` 与全局对象互不别名。
2. 从对象 `O` 经 GEP 得到的指针只可能指向 `O` 内部的子对象，不会指向其他对象；
   动态下标可能命中 `O` 内任意子对象，所以同源 GEP 之间需要下标分析才能判定不别名。
3. 指针形参指向**调用者**的对象：
   - 两个指针形参可能指向同一个对象（调用方可以传 `f(a, a)`），也可能指向全局对象或
     其他栈对象；被调函数内不能假设它们互不别名；
   - `*T` 形参可能指向：调用者的栈对象、**任意全局对象（包括 `const` 全局）**、
     调用者对象的子对象；因此通过形参的 `load/store` 可能别名任意全局对象与调用者
     可达内存；
   - 指针形参不能指向被调函数自己的 `alloca` 对象（该对象在调用发生后才可寻址，且
     指针不能逃逸），所以局部 `alloca` 对象与所有传入指针互不别名。
4. `call` 是内存上的粗粒度屏障：除非将来给函数加 `readonly`/`readnone` 等属性，否则
   `call` 可能读取/写入**所有全局对象**以及**所有从指针实参可达的内存**；优化 pass
   不能把 `load/store` 随意搬过 `call`。
5. 在“程序无 UB”的前提下、且中间没有可能观察到该内存的 `call` 时：
   - 两条 `load` 可以互换/合并；不同对象（或已证明不重叠的地址）的 `load`/`store`
     可以重排；
   - **同一对象上可能重叠的 `load`/`store`、`store`/`store` 不能互换**；
   - 不可达的 `store` 可以删除。
   这些是后续优化（DCE、GVN、mem2reg）可以依赖的规则，不属于 IR 的强制改写；
   使用这些规则的前提是“程序无 UB”（inbounds GEP、内存访问均在对象内）。

### mem2reg 与内存形式

- lowering 的初始输出是**内存形式**：每个局部变量（含形参）都有 `alloca`，读用 `load`、
  写用 `store`；形参在入口块被 `store` 进自己的 `alloca`；数组下标用 `getelementptr`。
  注意：IR 层的形参本身是 SSA 值（`Function::params` 指向 `ValueKind::FunctionParam`），
  把它 store 进 `alloca` 只是**内存形式的 lowering 约定**，供 mem2reg 还原成 SSA 值。
- mem2reg：满足“不取地址”的 `alloca` 可以提升为 SSA 值——它的所有使用都必须是直接的
  `load/store`；提升后合流点用块参数（不是 phi），该对象不再出现在内存中。
- 数组的 `alloca` 因为 GEP 使用而不能提升（GEP 视为取地址），数组保持内存形式；
  由于 SysY 没有指针变量/`&`，标量 `alloca` 的地址不会传播到别处，所以标量通常都可提升。
- 语义以内存形式为准；mem2reg 必须保持上述规则（对齐、类型、未初始化语义、const
  全局只读等）。dump 和 verifier 对两种形态使用同一套内存规则。
- mem2reg 后剩下的 `alloca` 只有数组（以及未来可能出现的显式取地址场景）。

### 与 codegen 的职责边界

IR 固定、codegen 必须保持：

- 类型的 size/align、对象独立性、自然对齐访问、行优先连续布局、小端；
- 全局对象的零初始化/扁平初始化镜像；`const` 对象在运行时不被写；
- 每个 `alloca` 对象有独立、不重叠的存储，生命周期到函数返回。

codegen 决定（IR 不规定）：

- 栈帧的具体偏移、帧大小、`sp` 对齐（RISC-V psABI 要求 16 字节）和保存的寄存器；
  推荐按 `alloca` 在入口块中的出现顺序分配偏移，逐个按 `align_of` 向上取整，帧大小
  按 16 字节向上取整（确定性输出，便于 snapshot）；
- 全局地址的物化方式（2026 官方要求 code model `medany`）：用 `la`/`lla` 等
  PC 相对方式取全局地址，不假定对象在低 2GB；跳转用 `call`/`jal`；
- 全局对象所在段（`.data`/`.rodata`/`.bss`）和汇编指示符：

  | IR 内容 | 推荐 RISC-V 输出 |
  |---|---|
  | `i32` 叶子（有初始化） | `.word <value>` |
  | `f32` 叶子（有初始化） | `.word <bits>`（`f32::to_bits()`） |
  | 一段 0 叶子 | `.zero <bytes>`，或无初始化的全局放 `.bss` |
  | 全局对齐 | `.balign <align>` |
  | 符号声明 | `.globl <name>` + `.type <name>, @object` + `.size` |
  | `is_const` 全局 | 可放 `.section .rodata` |
  | 无初始化器的全局 | `.bss` + `.zero size` |

- 访问实现：`alloca` 地址 = `sp + offset`；`load/store` 选 `lw/sw`/`flw/fsw`
  （RV64 上 `i32` 运算用 `*w` 指令，指针/地址运算用 64 位指令）；
  `getelementptr` 的字节偏移按上文的 size 计算并物化；
- 函数调用约定（RV64 LP64D，由 codegen 负责）：整型/指针参数用 `a0`–`a7`，
  `f32` 参数用 `fa0`–`fa7`，超出部分按 8 字节槽入栈；返回值用 `a0`/`fa0`；
  `ra`/`s0` 等保存寄存器按 8 字节保存；局部 `alloca` 按对象自身 `align_of` 分配
  （`i32`/`f32` 可用 4 字节槽，不必强制 8 字节）；
- dump/codegen 输出必须确定性：全局按声明顺序、函数按定义顺序、`alloca` 按出现顺序；
- 代码生成侧的两层表示（MIR/Asm）、ABI 常量表、打印格式与 C1–C4 计划见
  [codegen-design.md](codegen-design.md)。

### verifier 的内存检查清单

内存相关检查（返回结构化 `IrError`，不 panic）：

1. **`DataLayout`**：`pointer_bytes ∈ {4, 8}` 且为 2 的幂（V1 交付固定 8，4 只用于
   单元测试）；`stack_align == 16`、`little_endian == true`（V1）。
2. **类型良构**：每个 `TypeId` 都能在 `Module::types` 中解析；`Pointer(T)` 的 `T`
   必须是有尺寸类型且不是指针/void/函数（V1 无 `**T`）；`Array(E, n)` 的 `E` 必须是
   有尺寸类型（不允许指针数组）；`Function(params, ret)` 的参数 ∈ {`i32`,`f32`,`*T`}，
   `ret ∈ {void, i32, f32}`。
3. **`Global`**：名字在全局命名空间唯一（与函数/运行时声明共用一个 `@` 命名空间）；
   `ty` 是有尺寸类型（`i32`/`f32`/数组，不允许 ptr/void/fn）；`Leaves` 长度等于
   `leaf_count(ty)` 且每个 `Constant` 与对应叶子类型匹配；`const` 全局必须有初始化器；
   `Zero` 可用于任意对象类型；V1 拒绝 `size_of(ty) == 0` 的全局对象。
4. **`Function`**：`signature` 合法；声明（`is_declaration`）必须 `blocks.is_empty()`，
   定义必须有 entry block；函数名与全局名/运行时声明共享命名空间。
5. **`ValueId` 可解析**：每个 `ValueId` 都在 `Function::values` 范围内；`ValueKind`
   引用的 `GlobalId`/`FunctionId`/`BlockId`/`InstructionId` 有效；`type_of(v)` 与指令
   结果类型表一致，没有悬挂 id。
6. **块参数**：类型只能是 `i32`/`f32`；个数/类型与所有前驱 `Jump`/`Branch` 实参匹配；
   entry block 没有块参数。
7. **`Alloca`**：只出现在 entry block；`ty` 是有尺寸类型；V1 拒绝 `size_of(ty) == 0`
   的对象；结果类型为 `*ty`。
8. **`GetElementPtr`**：至少一个索引；所有索引是 `i32`；沿类型逐层推导合法（第一索引
   作用在指针上，其余只能作用于数组）；结果类型与推导一致；索引个数 = `1 + k`，其中
   `k` 是聚合下降层数，必须不超过数组嵌套深度。
9. **`Load` / `Store`**：`Load` 操作数是 `*i32`/`*f32`，结果类型等于 pointee；
   `Store` 的 `ptr` 是 `*T`、`value` 类型等于 `T`、`T ∈ {i32, f32}`。
10. **调用/终结**：`Call` 的 callee 必须是 `ValueKind::Function`（V1 无函数指针），
    实参个数/类型与签名一致，`void` 调用无结果值；`Branch.cond` 必须是 `i32`；
    `Return(value)` 类型等于返回类型，`void` 函数必须 `None`。
11. **禁止项**：没有聚合 load/store、没有指针 load/store；指令集里没有
    `ptrtoint`/`inttoptr`/`bitcast`。
12. **对齐**：IR 不携带显式 align 属性，访问按类型自然对齐；若未来增加 align 字段，
    必须等于 `align_of(T)`。
13. **块名/形参定义唯一性（实现附加检查）**：同一函数内块名唯一（dump label 安全）；
    每个 `FunctionParam(i)` 位置最多由一个 SSA 值定义；每个指令最多有一个结果值。
14. **CFG 可达性（V1 取硬错误）**：定义中的所有块必须从 entry 可达；不可达块报
    `UnreachableBlock`。优化 pass 删除边后需要同时清理死块，或后续改为可配置诊断。
15. **可选 debug 检查（不属于硬错误）**：常量 GEP 下标越界 lint、对 `const` 全局的
    `store` 可达性检查、未初始化 `alloca` 的读取检查。这些程序在 SysY 语义下是 UB，
    verifier 不应拒绝“合法 IR + UB 程序”。

### 后续扩展（不在 V1）

- 聚合 load/store、`memcpy` 内建（数组整体复制优化）；
- 更精细的 inbounds 越界静态验证、显式 `align` 属性、`volatile`/`atomic`；
- 指针类型对象、指针数组、`ptrtoint`/`inttoptr`、空指针常量；
- 其他指针宽度/RV32 目标：换 `DataLayout` 并同步 codegen ABI 即可，IR 结构不变
  （V1 只交付 RV64）。

## Dump：LLVM 语法

### 为什么需要一次降级

内部 IR 用块参数，但 **LLVM 没有块参数，只有 phi**。所以“Dump 使用 LLVM 语法”
和“内部不使用 phi”需要一次机械转换：

- 内部：`br ^loop(%i.next, %acc.next)`；
- dump：先把 `%loop` 的块参数写成入口处的 phi，再把分支写成不带实参的
  `br label %loop`。

主 dump 的输出是 LLVM 兼容语法（示例为可读性使用语义化名字 `%i`/`%acc`；
实际 dump 的值名是 `%{ValueId.raw()}`，见本文“命名规则”）：

```llvm
define i32 @main() {
entry:
  br label %loop

loop:
  %i = phi i32 [ 0, %entry ], [ %i.next, %body ]
  %acc = phi i32 [ 0, %entry ], [ %acc.next, %body ]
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

### 内存指令与全局对象的 dump 语法

主 dump 采用 LLVM 15+ 的 **opaque pointer** 语法：所有指针值的类型统一打印为 `ptr`，
`getelementptr` 在指令里显式写出 source element type。内部的 typed pointer（`*T`）
只在分析和验证时使用；打印时丢失具体 pointee 类型，但每条 GEP 自身仍然类型明确。

模块头部固定打印 `DataLayout::datalayout_string()`（canonical RISC-V 字符串）：

```llvm
; V1 = RV64 LP64D；RV32 仅用于单测（cstr 为 "e-m:e-p:32:32-i64:64-n32-S128"）
target datalayout = "e-m:e-p:64:64-i64:64-i128:128-n32:64-S128"
```

内存/全局相关指令的固定格式：

```llvm
; 全局变量：global / constant，初始化器与 align 都打印
@gi = global i32 0, align 4
@gf = global float 0.0, align 4
@ga = global [3 x i32] zeroinitializer, align 4
@gc = constant [2 x [3 x i32]] [[3 x i32] [i32 1, i32 2, i32 3], [3 x i32] [i32 0, i32 0, i32 0]], align 4

; 运行时库/外部函数：只有声明，打印 declare（is_declaration = true）
declare i32 @getint()
declare i32 @getarray(ptr)
declare void @putarray(i32, ptr)
declare void @_sysy_starttime(i32)

define i32 @f(ptr %a, i32 %n) {
entry:
  ; 栈对象：alloca，结果是指针
  %x = alloca i32, align 4
  %fx = alloca float, align 4
  %arr = alloca [10 x i32], align 4
  ; 标量访问：load/store 都带 align
  store i32 %n, ptr %x, align 4
  %v = load i32, ptr %x, align 4
  %fv = load float, ptr %fx, align 4
  ; GEP：source element type + ptr + i32 索引；带 inbounds
  %p = getelementptr inbounds [10 x i32], ptr %arr, i32 0, i32 %v
  %e = load i32, ptr %p, align 4
  ret i32 %e
}
```

格式约定：

- 指针值全部打印成 `ptr`；没有 `i32*`/`[3 x i32]*` 之类的 typed pointer 文本。
- `alloca`/`load`/`store`/全局定义显式打印 `align`（由类型推导），即使 LLVM 允许省略；
  **`getelementptr` 不打印 `align`**（LLVM 的 GEP 没有 align 操作数）。
- 全局初始化器按数组维度重新嵌套成 LLVM 的 aggregate 常量（IR 内部只有平铺叶子，
  打印时按 `array_dims` 重建 `[T, n]` 的嵌套 `[...]`）。
- **zeroinitializer 规范化（强制）**：`GlobalInit::Zero`，或 `Leaves` 的叶子全为
  0 时，一律打印 `zeroinitializer`；否则逐叶子打印（零叶子也打印 `i32 0`/`float 0.0`）。
- `i32` 常量以有符号十进制打印（`-2147483648..=2147483647`）。
- `f32` 常量（dump 为 LLVM 的 `float`）的打印算法：
  1. 取最短 round-trip 十进制文本 `s`（实现用单元测试锁定，不依赖 `Debug`）；
  2. 若 `s` 不含 `.` 且不含 `e/E`，补 `.0`（`1` → `1.0`）；
  3. 若 `s` 含 `e/E` 但不含 `.`，在指数前补 `.0`（`1e20` → `1.0e20`；
     LLVM 的十进制浮点字面量**必须带小数点**）；
  4. `-0.0` 保留符号；
  5. 非有限值（`inf`/`-inf`/`NaN`）打印 LLVM 的十六进制浮点字面量
     `0x{:016X}`，输入取 `(value as f64).to_bits()`（LLVM 的 hex 浮点是
     64 位 double 位模式，不是 f32 位模式）。
     非有限值在 V1 可能出现（如 `float x = 1e40;` 在 parser 中解析为 `inf`，浮点
     常量折叠也不检查除零），不能用十进制直接打印。
- **`Compare` 的 dump 降级**：内部 `Compare` 结果是 `i32`；LLVM `icmp`/`fcmp` 结果是
  `i1`，因此 dump 时必须按使用场景插入转换：
  - 仅作为 `Branch.cond` 使用时，直接 `br i1 %cmp, ...`；
  - 作为普通 `i32` 使用时，插入 `%z = zext i1 %cmp to i32`；
  - `Branch.cond` 是普通 `i32` 值时，插入 `%nz = icmp ne i32 %v, 0`。
- 全局对象按 `Module::globals` 顺序打印；`is_const` 打印 `constant`，否则 `global`；
  `is_declaration` 的函数打印 `declare`，否则打印 `define`。
- **命名规则（确定性）**：SSA 值按 `ValueId` 序号打印为 `%0`、`%1`……；
  块按生成顺序打印为 `entry`、`bb1`、`bb2`……（entry 固定为 `entry`，忽略
  `BasicBlock.name`）；全局/函数用其 `name`，重名由 verifier 保证不存在；
  `Compare` 的 `zext` 结果命名为 `%z{ValueId}`，普通 i32 条件的 `icmp ne` 结果命名为
  `%nz{ValueId}`（同一值在多个块作条件时加 `_{block_index}` 后缀保证唯一）。
  dump 不写源码变量名。
- dump 不打印栈帧偏移、段名、寄存器等 codegen 细节。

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

- 指令、类型、常量格式固定；float 按“内存指令与全局对象的 dump 语法”一节的
  最短 round-trip 规则打印（不要依赖 `Debug` 的平台差异）；
- block 顺序、参数顺序、全局变量顺序必须稳定；
- 内存指令统一使用 opaque pointer 语法与 `inbounds`，并打印 `target datalayout`
  和 `alloca`/`load`/`store`/全局定义的 `align`；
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

    // -- 类型（模块私有 TypeTable；与 AST 的 TypeId 无关）--
    fn data_layout(&self) -> DataLayout;
    fn intern_type(&mut self, ty: Type) -> Result<TypeId, Self::Error>;
    fn array_type(&mut self, element: TypeId, len: usize) -> Result<TypeId, Self::Error>;
    fn pointer_type(&mut self, pointee: TypeId) -> Result<TypeId, Self::Error>;
    fn function_type(
        &mut self,
        params: Vec<TypeId>,
        ret: TypeId,
    ) -> Result<TypeId, Self::Error>;

    // -- 全局与函数 --
    fn add_global(&mut self, global: Global) -> Result<GlobalId, Self::Error>;
    fn add_function(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, Self::Error>;       // is_declaration = false
    fn add_declaration(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, Self::Error>;       // is_declaration = true

    fn function_mut(&mut self, function: FunctionId)
        -> Result<&mut Function, Self::Error>;
    fn module(&self) -> &Module;
    /// 可写访问模块（默认 `FunctionBuilder` 需要它来解析类型/全局/函数）。
    fn module_mut(&mut self) -> &mut Module;
}

pub trait FunctionBuilder {
    type Error;

    // -- 块与块参数 --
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

    // -- 产生 SSA 值（内存指令的操作数来源）--
    /// 常量 SSA 值；类型与 `Constant` 变体一致（Int -> i32，Float -> f32）。
    fn constant(&mut self, value: Constant) -> Result<ValueId, Self::Error>;
    /// 全局对象地址值；类型 = `*Global.ty`。
    fn global_value(&mut self, global: GlobalId) -> Result<ValueId, Self::Error>;
    /// 被调用函数值；类型 = 函数签名。
    fn function_value(&mut self, function: FunctionId) -> Result<ValueId, Self::Error>;
    /// 复用已有的 SSA 值（跨块使用、作为指令操作数）。
    fn value(&self, value: ValueId) -> Result<ValueId, Self::Error>;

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
    /// 需要 `module` 才能拿到 types/data_layout/globals/functions。
    fn verify_function(&self, module: &Module, function: FunctionId)
        -> Result<(), Vec<Self::Error>>;
}
```

说明：`FunctionBuilder` 需要访问 `Module::types`/`globals`/`functions` 才能解析类型、
全局地址值和函数值，因此默认实现持有 `&mut Module` + `FunctionId`（按索引访问函数），
而不是裸 `&mut Function`；这样两类接口仍然分离，又不会出现借用冲突。

### 各层职责

**`ModuleBuilder`**

- 拥有 `Module`，负责类型驻留、全局变量、函数定义、外部/运行时函数声明；
- 创建 `Module` 时写入 `DataLayout`（V1 默认 `DataLayout::rv64()`），并保证模块内
  全局名字唯一；
- `add_function`/`add_declaration` 按 `signature.params` 预先创建形参 SSA 值
  （`ValueKind::FunctionParam`），返回的 `FunctionId` 可直接交给函数级 builder；
- 频率低，不需要和函数内部的 builder 共享状态；
- `function_mut` 返回单个函数的可变借用（只读场景可直接用 `module()`）。

**`FunctionBuilder`**

- 只操作一个函数，负责 block 创建、块参数、指令追加、terminator 设置；
- 即时检查：一个 block 只能有一个 terminator、块参数与跳转实参数量/类型一致、
  指令的 SSA 值在同一函数内唯一；
- 热路径，默认实现为 `DefaultFunctionBuilder<'a>`，内部持有
  `&'a mut Module` 与 `FunctionId`（见上面的借用说明）。

**`IrVerifier`**

- 全量检查：ID 唯一、SSA 支配关系、块参数与所有前驱实参匹配、全局初始化器长度、
  函数签名等；
- 默认实现 `DefaultVerifier`；
- 在 lowering 完成后、以及每个优化 pass 后（debug 构建）运行。

### 默认实现

- `DefaultModuleBuilder`：持有 `Module`，实现 `ModuleBuilder`；
- `DefaultFunctionBuilder<'a>`：持有 `&'a mut Module` + `FunctionId`，
  实现 `FunctionBuilder`；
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

> 列中的 `[i32, n]` 是内部记号，dump 时写成 LLVM 的 `[n x i32]`；`f32` 在 dump 中
> 写作 `float`，`*T` 写作 `ptr`（见“类型”一节的记号约定）。

### 存储与表达式

- 全局变量/常量：生成 `Global`；AST 的 `initializer_value`（已按行优先平铺并补零）
  直接映射为 `GlobalInit::Leaves`，没有显式初始化器时用 `GlobalInit::Zero`。
- **局部变量（标量/数组/形参）在 entry block 生成 `alloca`**；形参在入口块被
  `store` 进自己的 `alloca`；对象的初始化/赋值在声明点、赋值点执行（循环体内
  每次迭代重新执行）。
- 局部标量：`alloca` + `load/store`；后续 mem2reg 提升为 SSA。
- 局部数组：`alloca` 整个数组对象；下标按“指针与 getelementptr”一节生成 GEP 链，
  叶子用 `load/store`；数组初始化器展开成逐叶子的 `store`（包括补零的叶子，
  因为 `alloca` 内存未初始化）。**局部数组初始化器允许非常量表达式**（SysY
  `InitVal → Exp`），此时不能使用 `GlobalInit`/`ConstValue`，必须逐元素求值后
  `store`；只有全局变量和 `const` 声明才要求编译期常量。
- 数组形参：直接使用 `Function::params` 的指针值，不复制数组；第一维已省略，
  第一个 SysY 下标作为 GEP 的指针索引。
- 数组退化（`CastKind::ArrayToPointer`）：按“指针与 getelementptr”一节的精确公式
  生成 `1 + (DA - DT)` 个全 0 索引的 GEP（`int a[3][4]` → `int b[]` 需要 `[0,0,0]`，
  不能写死 `[0,0]`）；子数组退化同理；数组形参本身已是退化后的指针。IR 没有
  bitcast，退化只能这样物化。
- 地址计算：`getelementptr` 只做类型化地址计算，不读写内存；真正访问内存的是
  `load/store`。
- 需要地址的 `const` 数组（如传给 `putarray`）：照常生成 `alloca`/全局对象并初始化；
  `const` 标量的使用已被折叠，不生成 `load`。
- 字面量：`Constant::Int` / `Constant::Float`。
- 算术/比较：按 AST 已插入的 int/float 转换生成对应指令。
- 赋值：左值先求地址，再 `store`；需要表达式值时从同一地址 `load`。
- 函数调用：按 AST 函数签名生成 `call`，参数已由 parser 做了隐式转换。
- 短路 `&&`/`||`：展开为 basic block + 条件分支。
- `if`/`while`/`break`/`continue`：basic block + 带块参数/带实参的 `br/jump`。
- 合流值：在目标块创建块参数；前驱的 `br/jump` 传入对应值。

### 运行时函数

按需在 `Module` 中声明 SysY 运行时库函数。签名（IR 记法；dump 时 `f32` 写作 `float`、
`*T` 写作 `ptr`）：

| 运行时函数 | IR 签名 | 备注 |
|---|---|---|
| `getint` | `i32 @getint()` | |
| `getch` | `i32 @getch()` | |
| `getfloat` | `f32 @getfloat()` | |
| `getarray` | `i32 @getarray(*i32)` | 向实参数组写入若干 int |
| `getfarray` | `i32 @getfarray(*f32)` | 向实参数组写入若干 float |
| `putint` | `void @putint(i32)` | |
| `putch` | `void @putch(i32)` | |
| `putfloat` | `void @putfloat(f32)` | |
| `putarray` | `void @putarray(i32, *i32)` | 第一个参数是元素个数 |
| `putfarray` | `void @putfarray(i32, *f32)` | 第一个参数是元素个数 |
| `starttime`/`stoptime` | 见下方说明 | |

`putf` 因 SysY 文法无字符串字面量，暂不声明。`putfloat`/`putfarray` 用 `%a`
十六进制浮点输出，因此 `f32` 必须位精确：IR 的 `f32` 运算/codegen 不得引入 `f64`
中间表示。

符号声明：全局对象和函数在汇编中需要 `.globl <name>`、`.type <name>, @object/@function`
和 `.size`；`const` 全局不要出现在可写段。

注意 `starttime()/stoptime()`：官方 `sylib.h` 里它们是宏，实际运行时入口是
`_sysy_starttime(int line)` / `_sysy_stoptime(int line)`。V1 的 IR 不保存 Span，
lowering 无法恢复源码行号，因此约定：**行号必须在 parser/AST 阶段展开为常量实参**
（即把 `starttime()` 变成对 `_sysy_starttime(<line>)` 的调用）；IR 侧按
`void @_sysy_starttime(i32)` / `void @_sysy_stoptime(i32)` 声明运行时入口，
不能依赖 IR 的 Span。当前 parser 只预声明了无参的 `starttime`/`stoptime`，
这一点需要在实现 lowering（里程碑 I2/I3）前补上。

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
- `load/store/getelementptr` 的指针/元素类型匹配，GEP 索引数量和类型可推导；
- 同一函数内 block/instruction ID 唯一；
- 块参数数量、类型与所有前驱跳转实参匹配；
- 存在多个前驱的块（非 entry）必须通过块参数接收合流值；
- 全局初始化数据的类型/长度正确（`Leaves.len() == leaf_count(ty)`）。

与内存格式相关的完整检查清单（`DataLayout`、`Global`、`alloca` 只在 entry block、
GEP 类型推导、聚合/指针 load-store 禁止、自然对齐等）见
“内存模型与内存格式 → verifier 的内存检查清单”。两处不重复实现，后者是前者的细化。

错误返回结构化 `IrError`，不要 panic。Verifier 由 `IrVerifier` trait 提供默认实现；
需要 LLVM 兼容性检查时，可以再实现一个 `LlvmVerifier`，而不改主 IR 数据。

## 与 Koopa IR 的关系

Koopa IR 只是**可选实验目标**：

- 默认构建不编译 `koopa`（`sysyust_koopa_ir` 的 feature 默认关闭）；
- 它只支持 `i32`，无法覆盖 SysY2022 float；
- 适配层（feature `koopa`）提供 Koopa 文本 `parse_program` / `dump_program` /
  round-trip 测试，以及 `koopa` crate 的 re-export；**不**做主 IR → Koopa 的 lowering；
- 若未来要做实验后端，转换器放在独立的可选 crate/feature 中，且 `sysyust_koopa_ir`
  不反向依赖 `sysyust_ir`；
- 主链路始终是 `sysyust_ir`，下游 codegen 不直接依赖 Koopa。

详见 [koopa-ir.md](koopa-ir.md)。

## 外部依赖策略

- `sysyust_ir`：**不引入外部 IR/LLVM 依赖**，只用标准库和 `sysyust_util`；
- `sysyust_codegen`：第一版同样无外部依赖，直接生成 RISC-V 文本汇编；
- 若未来要接 LLVM，作为可选 feature/crate（`sysyust_llvm_export`）加入，
  不改变主 IR 的公共接口；
- `koopa` 仅在 `sysyust_koopa_ir` 的 `koopa` feature 下引入，版本固定 `=0.0.11`。

## 里程碑

| 里程碑 | 内容 | 验收 | 状态 |
|---|---|---|---|
| I0 | 类型/模块/函数/基本块参数/指令定义 + `DataLayout`/内存格式 + LLVM 语法 dump（块参数降 phi） | 单元测试、pretty 稳定、dump 样例过 `llvm-as` | **已完成** |
| I1 | `ModuleBuilder` / `FunctionBuilder` / `IrVerifier` trait + 默认实现 | 非法 IR 返回结构化错误 | **已完成** |
| I2 | int-only AST → 主 IR | IR snapshot / interpreter 对照 | 未开始 |
| I3 | 数组、全局变量、控制流、函数调用 | 官方 int 用例 | 未开始 |
| I4 | float 类型与运算 | 官方 float 用例 | 未开始 |
| I5 | RISC-V codegen（主 IR → asm） | qemu/spike 运行对比 | 表示层 C0 已完成（见 codegen-design.md） |
| I6 | 寄存器分配与性能优化 | performance 用例 | 未开始 |

## 已确定的实现约定

1. **函数参数单独存放**，entry block 没有块参数；块参数只用于 CFG 合流。
2. **主 dump 输出 LLVM 语法**：块参数在打印时降级为 phi；内部调试可用块参数
   形式，但不是 LLVM 语法。
3. 可选提供 `parse_llvm` 作为测试工具，把 LLVM 文本规范化回块参数，不进入主流程。
4. **Builder 分两层**：`ModuleBuilder` 拥有模块并处理全局/函数声明；
   `FunctionBuilder` 借用单个函数，处理基本块、块参数、指令和 terminator。
5. **V1 不维护 Span 旁表**；只在 lowering 内做临时诊断。需要时再以可选
   `debug-info` feature 增加，不改变主 IR 接口。
6. **内存格式固定**：`Module` 携带 `DataLayout`（V1 固定 RV64 / LP64D）；类型尺寸/对齐、
   数组行优先且无 padding、全局初始化器平铺保存、`alloca` 只在 entry block、
   自然对齐访问、禁止类型双关/聚合 load-store；完整定义见
   “内存模型与内存格式”。
7. **内部 typed pointer + dump opaque pointer**：内部用 `*T` 做类型检查，
   dump 统一打印 `ptr`，GEP 显式携带 source element type。
8. **dump 自包含内存信息**：打印 `target datalayout`、全局的 `global/constant`、
   嵌套初始化器和每一项内存访问的 `align`。

这些约定不会影响 `ir_emitter` / `codegen` 的 crate 边界；边界已经由 `sysyust_ir` 固定。