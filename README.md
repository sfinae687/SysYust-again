# SysYust-again

上一世，我们手搓编译器，中道崩殂。这一世，我们携三十分钟静态分析功力重生归来，定要教那 CPU 流水线为我们倒转（这次真的 Rust 了。）

## 项目结构概述

项目组织为一个 Cargo Workspace，位于顶层的 package 是编译器的驱动程序，其余辅助库位于 `lib` 目录下。

- `util` 通用工具
- `ast` AST 表示（类型、节点、作用域）
- `parser` 解析器
- `interpreter` 解释器
- `ir` IR 表示
- `ir_emitter` AST → IR 转换
- `codegen` 代码生成器

## 语言规范

目标语言为国赛 **SysY2022**（支持 `int`/`float` 基本类型、多维数组、`const` 常量以及隐式 int/float 转换）。

- [SysY2022 语言定义（官方 V1）](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/raw/main/SysY2022%E8%AF%AD%E8%A8%80%E5%AE%9A%E4%B9%89-V1.pdf)
- [SysY2022 运行时库（官方 V1）](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/raw/main/SysY2022%E8%BF%90%E8%A1%8C%E6%97%B6%E5%BA%93-V1.pdf)
- [官方公开样例与运行时库](https://gitlab.eduxiji.net/csc1/nscscc/compiler2022/-/tree/main/%E5%85%AC%E5%BC%80%E6%A0%B7%E4%BE%8B%E4%B8%8E%E8%BF%90%E8%A1%8C%E6%97%B6%E5%BA%93)

运行时库函数已在 `Context` 中预声明（`getfloat`/`putfloat`/`getfarray`/`putfarray` 等）。
`putf` 是带格式字符串的可变参数函数，而 SysY 文法本身没有字符串字面量，因此暂不预声明。
