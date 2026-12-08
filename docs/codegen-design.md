# RISC-V Codegen

本文是 `sysyust_codegen` 的规范性设计文档，当前覆盖**代码生成所需的数据结构表示**。
IR → MIR 的转换、帧布局分配、寄存器分配、序言/尾声生成与优化属于后续里程碑
（C1–C4），本文只给出它们的目标形态和边界。

主 IR 的内存格式/ABI 前提见 [ir-architecture.md](ir-architecture.md)；代码生成必须
保持其中规定的对象布局、对齐、端序与零初始化语义。

## 目标与范围

- 目标：RV64GC / LP64D（`sysyust_ir::DataLayout::rv64()`），小端，栈 16 字节对齐。
- 允许使用 GNU as 的伪指令（`li`/`la`/`mv`/`sext.w`/`j`/`call`/`tail`/`ret`/
  `bgt`/`ble` 等），由汇编器展开；不要求自己展开伪指令。
- 当前只实现“表示 + 打印 + 汇编器校验”：
  - 寄存器/操作数/指令/基本块/函数/模块/段/数据项/栈槽/帧布局的类型；
  - MIR 与 Asm 两层表示；
  - 确定性的 GNU as 文本打印器；
  - 用真实汇编器（`riscv64-linux-gnu-as`，可选 `llvm-mc`）验证语法。
- 当前**不**实现：IR → MIR、MIR → Asm、寄存器分配、帧布局计算、序言/尾声、
  优化、完整程序运行。

## 两层表示

```text
sysyust_ir（typed SSA + 显式内存）
        │  C1：指令选择 / alloca→栈槽 / block 参数保留
        ▼
MIR（机器级，虚拟寄存器 + 块参数 + 栈槽）
        │  C2：block 参数消除 / 帧布局 / 序言尾声；C3：寄存器分配
        ▼
Asm（物理寄存器 + 段/数据 + 可打印指令）
        │  printer
        ▼
GNU as 文本（.s）
```

### MIR 层（[lib/codegen/src/mir.rs](../lib/codegen/src/mir.rs)）

- `MirType { I32, F32, Ptr }` 与主 IR 类型解耦；`VRegData { class, ty }` 记录每个
  虚拟寄存器的寄存器类/类型。
- `MirInst`：已选择成 RISC-V 语义的指令（`IntBin`/`IntImm`/`Load`/`Store`/
  `FloatBin`/`FloatCmp`/`FloatNeg`/`FloatCvt`/`Li`/`La`/`Mv`/`SextW`），加上
  MIR 专用的 `Copy`/`StackAddr`/`ParallelCopy`/`Comment`。
- `MirTerminator { Jump, Branch, Return }` 保留块参数与边实参，供 C2 的
  parallel copy 消除使用。
- `MirBlock { label, params, insts, terminator }`、`MirFunction { params, blocks,
  vregs, frame }`、`MirModule { functions }`。
- `FrameLayout { slots, outgoing_arg_bytes, saved_regs, ra_saved, frame_size }`：
  只表示“有哪些栈槽/需要保存什么/帧多大”；偏移分配和帧大小计算在 C2 实现并回填
  `StackSlot::offset`/`frame_size`。

### Asm 层（[lib/codegen/src/asm.rs](../lib/codegen/src/asm.rs)）

- `PhysReg { class, index }`，打印为 ABI 名（`a0`/`fa0`/`s0`/`t0` …）。
- `AsmInst`：物理寄存器/内存寻址/标签/符号的 RISC-V 指令与伪指令；
  `Call`/`Tail`/`Jump`/`Branch` 等直接携带 `Symbol`/`Label`。
- `AsmFunction { name, global, blocks }`、`AsmBlock { label, insts }`、
  `AsmModule { functions, globals }`。
- `AsmGlobal { name, section, align, data }`、`Section { Text, Data, Rodata, Bss }`、
  `AsmGlobalData::{Items, Zero}`、`DataItem::{Int, Float, Zero}`：
  数据段表示已经完成“IR 叶子 → `.word`/`.zero`”的选择，但尚未计算栈偏移或寄存器分配。

## 目标 ABI（RV64 / LP64D）

常量表在 [lib/codegen/src/abi.rs](../lib/codegen/src/abi.rs)：

| 项 | 约定 |
|---|---|
| 整数/指针参数 | `a0`–`a7` |
| 浮点参数 | `fa0`–`fa7` |
| 返回值 | 整数 `a0`；浮点 `fa0`（V1 只支持标量返回） |
| 被调用者保存（整数） | `s0`–`s11`（`s0` 可作 frame pointer） |
| 被调用者保存（浮点） | `fs0`–`fs11` |
| 调用者保存（整数） | `ra`、`t0`–`t6`、`a0`–`a7` |
| 调用者保存（浮点） | `ft0`–`ft11`、`fa0`–`fa7` |
| 栈对齐 | 16 字节（psABI 128-bit 边界） |
| 栈上传参槽宽 | 8 字节 |
| 全局地址 | `la`/`call` 等 medany 友好的伪指令，不假定低 2GB |
| 链接 | 与官方 RISC-V `libsysy.a`（LP64D）静态链接 |

`zero`/`gp`/`tp` 不参与普通寄存器分配；`sp` 由帧布局/序言尾声维护。

## 必须保持的不变量

1. **`i32` 的规范表示**：RV64 上 `i32` 值在 GPR 中保持 sign-extended 64 位表示。
   - 32 位运算用 `*w` 指令（`addw`/`subw`/`mulw`/`divw`/`remw`/`addiw`），
     它们把结果符号扩展到 64 位；
   - `i32` load 用 `lw`（RV64 的 `lw` 自带符号扩展）；必要时用 `sext.w` 规范化；
   - 不允许把未规范化的高 32 位当作有效数据（比较/分支/地址计算依赖该不变量）。
2. **`f32` 位精确**：FPR 中用 `flw/fsw`，浮点运算/比较用 `fadd.s` 等；
   数据段中的 `f32` 用 `.word <bits>`（`f32::to_bits()`），不用 `.float`，
   避免汇编器十进制舍入差异。
3. **指针/地址是 64 位**：指针 load/store 用 `ld/sd`；地址算术用 64 位指令；
   主 IR 的 GEP 偏移是字节偏移（`i32` 索引符号扩展后按元素大小计算）。
4. **栈**：帧大小 16 字节向上对齐；`ra` 在函数有 call/tail 时保存；被调用者保存
   寄存器按 ABI 保存；栈槽按对象 `align_of` 分配。
5. **对象布局**：数组行优先、无 padding、`i32`/`f32` 4 字节、指针 8 字节；全局
   数据段/`.rodata`/`.bss` 选择遵循 IR 的 `is_const`/零初始化语义。
6. **确定性**：函数、块、指令、全局、数据项输出顺序固定；不输出时间戳/路径；
   值名/标签由表示层保证文件内唯一（printer 不额外做重命名）。
7. **标签/符号唯一**：表示层负责保证同一汇编文件内标签不重复；printer 只按
   存储内容输出。

## 指令集（表示层支持范围）

只覆盖 SysY2022 int/float/指针需要的子集；不包含压缩指令、原子/CSR/系统指令、
字节/半字访问（SysY 不需要）：

| 类别 | MIR/Asm 表示 |
|---|---|
| 整数算术/逻辑/移位 | `add(–)`, `addw`, `sub(–)`, `subw`, `mul(–)`, `mulw`, `div(–)`, `divw`, `rem(–)`, `remw`, `and`, `or`, `xor`, `sll`, `srl`, `sra` |
| 整数立即数 | `addi`, `addiw`, `andi`, `ori`, `xori`, `slli`, `srli`, `srai`, `slti`, `sltiu` |
| 比较 | `slt`, `sltu` + `sext.w`/分支 |
| 加载/存储 | `lw`, `ld`, `flw` / `sw`, `sd`, `fsw` |
| 浮点 | `fadd.s`, `fsub.s`, `fmul.s`, `fdiv.s`, `fsgnjn.s`（`fneg.s`）, `feq.s`, `flt.s`, `fle.s`, `fcvt.s.w`, `fcvt.w.s`, `fmv.x.w`, `fmv.w.x` |
| 分支/跳转 | `beq`, `bne`, `blt`, `bge`, `bltu`, `bgeu`（+`bgt/ble/bgtu/bleu` 伪指令）、`beqz/bnez`、`j`、`call`、`tail`、`ret` |
| 杂项 | `li`, `la`, `mv`, `sext.w`, `nop`、`#` 注释 |

MIR/Asm 指令枚举使用 [lib/codegen/src/inst.rs](../lib/codegen/src/inst.rs) 中的共享
操作码分类（`IntBinOp`/`IntImmOp`/`LoadOp`/`StoreOp`/`FloatBinOp`/`FloatCmpOp`/
`FloatCvtOp`/`BranchOp`/`ZeroBranchOp`），避免两层操作码漂移。

## 打印格式（printer）

规范由 [lib/codegen/src/printer.rs](../lib/codegen/src/printer.rs) 实现并有快照测试。

- 段顺序：`.text`（所有函数）→ `.data` → `.rodata` → `.bss`；每个段只在有内容时输出；
- 函数：
  ```asm
  .text
  .globl main
  .type main, @function
  main:
  entry:
    addi sp, sp, -32
    ...
  .size main, .-main
  ```
- 全局对象：
  ```asm
  .data
  .globl g
  .type g, @object
  .balign 4
  g:
    .word 1
    .zero 8
  .size g, 12
  ```
- 指令缩进 2 空格，标签顶格；注释打印为 `# ...`；行尾统一 `\n`；
- 数据项：`i32` → `.word <signed>`；`f32` → `.word 0x<bits>`；零填充 → `.zero N`；
- 立即数用十进制打印；`li`/`la` 等伪指令原样输出；
- 标签/符号按表示层存储的名字原样输出（不自动加函数前缀）。

## 后续里程碑

| 阶段 | 内容 | 验收 |
|---|---|---|
| **C0（已完成）** | 本文件 + MIR/Asm/ABI/寄存器/操作数/栈帧表示 + printer + 汇编器校验 | 快照稳定、真实汇编器通过 |
| C1 | IR → MIR lowering：alloca→栈槽、GEP 偏移、load/store、int/float 运算、分支、call、`i32` 规范化 | MIR 表示/不变量测试；IR dump 对照 |
| C2 | block 参数 → 边 parallel copy；帧布局分配；序言/尾声；MIR → Asm（暂可用全栈化/简单映射） | 小型 int 程序可运行 |
| C3 | 寄存器分配（朴素 → linear scan）、窥孔优化 | performance 用例 |
| C4 | 与官方 `libsysy`/qemu 端到端、float 官方用例 | 官方 int/float 用例 |

## 测试策略

- 单元测试：寄存器 ABI 名/类、操作数格式、指令助记符、帧布局槽、MIR 构造；
- printer 快照：完整 Asm 模块（含 `.data/.rodata/.bss`、函数、分支/调用/浮点）；
- 真实汇编器校验：`riscv64-linux-gnu-as`（或 `llvm-mc`）汇编 printer 输出，
  工具缺失时 skip；覆盖 AsmInst 全部变体；
- 后续 C1+：MIR 不变量检查、与 IR snapshot 对照、qemu 运行对比。

## 当前状态（C0）

已完成：上述表示层与 printer；`cargo test -p sysyust_codegen` 覆盖单元、快照和
真实汇编器校验。

未实现：IR → MIR、MIR → Asm、帧布局/寄存器分配/序言尾声、优化。
