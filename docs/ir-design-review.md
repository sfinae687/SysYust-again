# 主 IR 设计审查记录（2026-12-08）

本文记录对主 IR 设计（[ir-architecture.md](ir-architecture.md)）的一次系统性审查：
发现的问题、已补全的定义、仍然待办的事项。**规范性内容以 `ir-architecture.md` 为准**，
本文只做审查索引。

## 审查范围与方法

- 对象：`docs/ir-architecture.md`、`lib/ir/src/lib.rs`，以及它们依赖的 AST/parser 事实
  （`lib/ast`、`lib/parser` 的初始化器展开、数组形参、const 折叠、运行时函数声明）。
- 方法：逐项对照 SysY2022 语义 → AST 表示 → IR 设计 → LLVM 文本合法性。
- LLVM 语法用本机 `llvm-as`（LLVM 23.1.5）实测校验；`ir-architecture.md` 中所有
  `llvm` 代码块均通过 `llvm-as`。
- 目标平台事实另行核对官方资料（见“目标平台”一节）。

## 本次补全的内容

### 内存格式（本轮主要目标）

`ir-architecture.md` 新增/补全了“内存模型与内存格式”规范性章节，包含：

1. **DataLayout**：`Module` 携带 `DataLayout`（V1 固定 RV64/LP64D：ptr 8 字节、
   i32/f32 4 字节、栈 16 字节对齐、小端），并提供 canonical RISC-V
   `datalayout_string()` 用于 dump。
2. **类型尺寸/对齐**：`size_of`/`align_of` 表；数组行优先、连续、无 padding；
   指针/void/函数类型不可作为内存对象；0 长度数组在类型层允许但 V1 拒绝零尺寸对象。
3. **内存对象**：栈对象（`alloca`）、全局对象、调用者对象三类；对象身份/生命周期/
   未初始化语义；指针不可逃逸（SysY 无 `&`、无指针变量/返回值）。
4. **全局对象内存格式**：`Global { name, ty, init, is_const }`、
   `GlobalInit::{Zero, Leaves}`；初始化镜像按行优先叶子、小端；
   `const` 全局可放只读段、写入是 UB；全局名与函数共享命名空间。
5. **栈对象与 alloca**：`alloca` 只在 entry block；每声明一对象；初始化 stores 在
   声明点执行（循环内每次重新初始化）；无 VLA/动态 alloca。
6. **GEP 语义**：LLVM 索引规则（首索引为指针索引）、结果类型推导、`i32` 索引、
   **inbounds 语义（越界 = 程序 UB，不建模 poison）**、dump 打印 `inbounds`。
7. **数组退化**：`ArrayToPointer` 精确公式——`1 + (DA - DT)` 个全 0 索引的 GEP
   （修正了原先写死 `[0, 0]` 的错误；parser 允许 leaf 跨维退化）。
8. **load/store**：只允许 `i32`/`f32` 标量、自然对齐、禁止类型双关、未初始化读取是 UB。
9. **别名与内存序**：对象独立性、GEP provenance（无 UB 前提下）、指针形参可能别名
   任意全局对象/调用者对象、call 是内存屏障、load-load 可互换而 load-store 需无别名。
10. **mem2reg**：内存形式是基准；标量可提升为块参数，数组保持内存形式。
11. **codegen 职责边界**：栈帧/段/段指令/ABI（RV64 LP64D、`lw/sw`/`flw/fsw`、
    `medany` 全局地址、`.word/.zero/.balign`）由 codegen 决定，但必须保持 IR 的布局语义。
12. **verifier 内存检查清单**：13 条（DataLayout、类型良构、Global、Function、
    ValueId、块参数、Alloca、GEP、Load/Store、调用/终结、禁止项、对齐、可选 lint）。
13. **dump**：opaque pointer、`target datalayout`、`global/constant`、`declare`、
    嵌套初始化器、`align`（GEP 除外）、`inbounds`、float 常量规则
    （最短 round-trip + 强制小数点；非有限值用 64 位 double 位模式的 LLVM hex 浮点）、
    `Compare → i1` 的 `zext`/`icmp ne` 降级、zeroinitializer 强制规范化、确定性命名的规则。

### 为支撑内存格式而补的结构性设计

- `Module` 增加模块私有 `TypeTable`（`Module::types`），`size_of`/`align_of` 及所有
  类型检查有归属；Builder 增加类型 intern API。
- `Function` 增加 `signature: FunctionType`、`is_declaration`、函数级
  `values: Vec<ValueData>` SSA 值 arena；`ValueData { ty, kind }` +
  `ValueKind::{Constant, Global, Function, FunctionParam, BlockParam, Instruction}`。
- 定义 `GlobalId`/`FunctionId`/`BlockId`/`ValueId`/`InstructionId` 与
  `InstructionId` 的 remap 约定。
- Builder 增加产生常量/全局地址/函数值/复用值的 API；verifier 改为可访问 `Module`
  （`verify_function(&Module, FunctionId)`）。
- 运行时函数签名表（`getint`…`putfarray`）与 `starttime/stoptime` 的行号约定；
  `declare` 的 dump 形式。

## 审查发现、决策与待办

### 已在本轮文档中修正

| 问题 | 处理 |
|---|---|
| 类型/值/ID 无归属，`size_of`/GEP 类型推导无法实现 | 补 `Module::types`、`Function::values`、ID 定义 |
| Builder 无法产生常量/全局/函数值 | 补 `constant`/`global_value`/`function_value`/`value` API |
| Function 声明/定义未区分，`FunctionType` 未定义，dump 无 `declare` | 补 `FunctionType`、`is_declaration`、`declare` 示例 |
| `Value::Param(ValueId)` 自指、`Param` 类型重复 | 改为值 arena + `ValueKind` |
| 数组退化写死 `[0, 0]` | 改为 `1 + (DA - DT)` 全 0 索引公式 |
| GEP “不引入 inbounds”与“结果留在对象内”矛盾 | 统一为 inbounds 语义（越界 = 程序 UB，不建模 poison），dump 打印 `inbounds` |
| 指针块参数破坏 provenance | V1 限制块参数类型只能是 `i32`/`f32` |
| float 常量规则假设 V1 不产生 NaN/Inf | 改为“十进制强制小数点；非有限值用 64 位 double 位模式的 LLVM hex 字面量” |
| GEP 打印 `align` | 改为 GEP 不打印 align |
| datalayout 非 canonical | 改为 clang/LLVM 的 RISC-V canonical 字符串，并由 `DataLayout` 派生 |
| `Compare` 内部 i32 与 dump 的 i1 未对齐 | 补 `zext`/`icmp ne` 降级规则 |
| zeroinitializer 打印可选 vs dump 确定性 | 改为强制规范化 |
| 运行时函数只有名字 | 补 IR 签名表与 `_sysy_starttime(i32)` 行号约定 |
| verifier 清单缺项 | 扩充为 13 条，并消除两处重复清单 |

### 仍需在实现阶段注意（不属于文档缺口）

1. **`starttime()/stoptime()` 的行号**：parser 目前只预声明无参函数，需要在 parser/AST
   阶段展开为 `_sysy_starttime(<line>)`；IR 没有 Span，lowering 之后拿不到行号。
2. **AST 的 `ty_size` 不可复用**：`lib/ast/src/ast_type.rs` 把 `Pointer`/`Func` 也当作
   4 字节，只是占位；IR 必须按 `DataLayout` 计算。建议后续把 AST 的 size API 移除或
   标注为仅前端使用。
3. **AST `ValueType::Func(ret, params)` 与 IR `Type::Function(params, ret)` 参数顺序相反**：
   lowering 时容易写反，建议在转换层加单元测试。
4. **零长度数组**：parser 接受 `int a[0]`；V1 约定 lowering/verifier 报诊断，不要在
   后端生成 0 字节对象。
5. **局部数组的非常量初始化器**：`int a[3] = {x, y, z}` 合法，不能假定初始化器一定是
   `ConstValue`；必须逐元素求值后 `store`。
6. **`InstructionId` 稳定性**：采用 `(block, index)` 定位时，删除/重排指令的 pass
   （mem2reg 等）必须 remap 引用该指令结果的值。
7. **dump 回归**：建议把“样例过 `llvm-as`”加入 I0 验收（当前 4 个 `llvm` 代码块已通过）。
8. **运行时 ABI**：`putfloat`/`putfarray` 用 `%a` 十六进制浮点输出，`f32` 必须位精确，
   codegen 不要引入 `f64` 中间值；`putf` 因无字符串字面量不声明。
9. **全局命名空间**：全局变量、函数、运行时声明共享 `@` 命名空间，verifier 要跨表查重。
10. **指针形参 vs 全局对象**：别名规则已写明“形参可能指向任意全局对象”；优化 pass
    必须保守处理，不能只按“alloca 与全局不别名”做重排。

## 目标平台结论（为什么是 RV64）

- SysY2022 语言规范本身与平台无关。
- 2022 年（第三届）比赛官方 `compiler2022` 的 `libsysy.a` 是 ELF32 ARM EABI5；
  RISC-V 赛道自 **2023 年**起才引入，且明确是 **64 位**（VisionFive 2、
  `-march=rv64gc`）；2025/2026 官方 RISC-V `libsysy_riscv.a` 为 ELF64 / RV64GC /
  LP64D（double-float ABI），2026 还要求 code model `medany`。
- 本项目后端明确是 RISC-V，因此 **V1 目标固定 RV64 / LP64D**，不存在官方 RV32
  RISC-V 目标；`DataLayout::rv32()` 仅用于单元测试。
- 关键 ABI 数据：ptr=8/align 8，i32/f32=4/align 4，栈 16 字节对齐，小端；
  canonical datalayout（LLVM/clang）：
  `e-m:e-p:64:64-i64:64-i128:128-n32:64-S128`。

## LLVM 语法实测要点（供 dump 实现参考）

| 写法 | 结果 |
|---|---|
| `float 1e20` | **非法**（十进制浮点必须含小数点）；`float 1.0e20` 合法 |
| `float 0x3FC00000`（f32 位模式） | **非法** |
| `float 0x3FF8000000000000`（1.5，double 位模式） | 合法 |
| `float 0x7FF0000000000000` / `0x7FF8000000000000`（inf/NaN） | 合法 |
| `getelementptr inbounds [3 x i32], ptr %a, i32 %i, i32 %j` | 合法（i32 索引） |
| `declare i32 @getarray(ptr)` / `declare void @_sysy_starttime(i32)` | 合法 |
| `target datalayout = "e-m:e-p:64:64-i64:64-i128:128-n32:64-S128"` | 合法（canonical） |
| `i32 4294967295`（无符号形式） | 合法；我们统一打印有符号十进制 |

## 参考

- [ir-architecture.md](ir-architecture.md)：主 IR 规范性设计
- [koopa-ir.md](koopa-ir.md)：可选 Koopa 实验目标
- SysY2022 语言定义与运行时库文档（官方赛事仓库）
- RISC-V psABI（LP64D、栈 128-bit 对齐）

## 实现进展（2026-12-08，I0/I1）

`sysyust_ir` 已按本文与 [ir-architecture.md](ir-architecture.md) 实现 I0/I1：

| 模块 | 文件 | 内容 |
|---|---|---|
| 标识 | `lib/ir/src/id.rs` | `GlobalId`/`FunctionId`/`BlockId`/`ValueId`/`InstructionId` |
| 类型 | `lib/ir/src/ty.rs` | `Type`/`TypeTable`、size/align、leaf_count、LLVM 类型文本 |
| 数据模型 | `lib/ir/src/model.rs` | `DataLayout`、`Module`/`Function`/`BasicBlock`、值 arena、指令/terminator、GEP/类型检查辅助 |
| 错误 | `lib/ir/src/error.rs` | 结构化 `IrError` |
| Builder | `lib/ir/src/builder.rs` | `ModuleBuilder`/`FunctionBuilder` trait + 默认实现（即时检查） |
| Verifier | `lib/ir/src/verify.rs` | 全量 verifier（类型/值/CFG/SSA 支配性/内存规则，错误全量收集） |
| Dump | `lib/ir/src/dump.rs` | LLVM opaque pointer 语法；块参数降 phi；重复边合成中转块；Compare→i1 降级 |
| 测试 | `lib/ir/tests/{build,dump,verify}.rs` | 61 个集成测试 + 16 个单元测试；dump 样例过 `llvm-as` |

已验证：`cargo test --workspace`、`cargo clippy --workspace --all-targets`、
`cargo fmt --all -- --check` 全部通过；dump 集成测试实际调用本机
`llvm-as`（LLVM 23.1.5）校验生成的 LLVM 文本。

仍未实现（后续里程碑）：AST → 主 IR lowering（I2/I3）、float 完整 lowering（I4）、
RISC-V codegen（I5）；parser 的 `starttime/stoptime` 行号展开、AST `ty_size` 清理等
实现期事项见上文。
