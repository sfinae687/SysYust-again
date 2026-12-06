//! SysY AST 节点定义。
//!
//! 本文件只描述数据结构，不负责解析与语义检查。节点与 SysY2022 文法的对应关系：
//! `Stmt` 对应 `Stmt`，`Decl` 对应 `ConstDecl`/`VarDecl`/`FuncDef`，
//! `Expr` 对应 `Exp`/`LVal`/`ConstExp` 等。

use crate::ast_type::{ConstValue, ExprType, ValueType};
use crate::ast_util::{Ident, NodeId, Scope, Span, P};

/// 编译单元：顶层声明与函数定义的列表（保持源码顺序）。
pub type TranslateUnit = Vec<P<Decl>>;

/// 语句。
#[derive(Debug, Clone)]
pub struct Stmt {
    pub id: NodeId,
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    /// 空语句 `;`。
    NullStmt,
    /// 表达式语句 `Exp;`。
    ExprStmt(P<Expr>),
    /// 赋值语句 `LVal = Exp;`。
    ///
    /// 注意：SysY 的赋值是语句而不是表达式，因此没有 `ExprKind::Assign`。
    Assign { target: P<Expr>, value: P<Expr> },
    /// 一条声明语句。
    ///
    /// 文法允许 `int a, b;` 一次声明多个变量，解析时拆成多条 `DeclStmt`。
    DeclStmt(P<Decl>),
    /// `return [Exp];`。
    ReturnStmt(Option<P<Expr>>),
    /// `if (cond) then [else]`。按文法，分支是 `Stmt` 而不是 `Block`。
    IfStmt {
        cond: P<Expr>,
        then_branch: P<Stmt>,
        else_branch: Option<P<Stmt>>,
    },
    /// `while (cond) body`。按文法，循环体是 `Stmt` 而不是 `Block`。
    WhileStmt { cond: P<Expr>, body: P<Stmt> },
    /// `break;`。
    BreakStmt,
    /// `continue;`。
    ContinueStmt,
    /// 语句块 `{ ... }`。
    BlockStmt(P<Block>),
}

/// 语句块，带块作用域。
#[derive(Debug, Clone)]
pub struct Block {
    /// 块作用域；声明在解析时写入。
    pub scope: P<Scope>,
    pub stmts: Vec<P<Stmt>>,
}

/// 表达式。
#[derive(Debug, Clone)]
pub struct Expr {
    pub id: NodeId,
    pub span: Span,
    pub kind: ExprKind,
    /// 表达式类型，解析/语义分析时填充。SysY2022 的 `Exp` 为 `int` 或 `float` 型。
    pub ty: ExprType,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    /// 整型字面量。`IntConst` 本身非负，负数由一元 `-` 表示。
    IntLiteral(i64),
    /// 浮点字面量。SysY2022 的浮点数按 32 位单精度处理。
    FloatLiteral(f32),
    /// 标识符引用；由语义分析链接到具体声明（见 `Context::ref_linked`）。
    Ref(Ident),
    BinaryOp {
        op: BinaryOpKind,
        lhs: P<Expr>,
        rhs: P<Expr>,
    },
    UnaryOp {
        op: UnaryOpKind,
        operand: P<Expr>,
    },
    /// 函数调用；`func` 是形如 `Ref(ident)` 的表达式。
    Call {
        func: P<Expr>,
        args: Vec<P<Expr>>,
    },
    /// 数组下标 `array[index]`。
    Index {
        array: P<Expr>,
        index: P<Expr>,
    },
    /// 隐式转换（左右值转换、数组退化、int/float 互转等）。
    Cast {
        cast_kind: CastKind,
        expr: P<Expr>,
    },
    /// 初始化列表，可嵌套；具体维数匹配与补零由语义分析处理。
    InitList(Vec<P<Expr>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOpKind {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Neq,
    Lt,
    Gt,
    Leq,
    Geq,
    /// 逻辑与 `&&`（短路求值，结果为 int）。
    And,
    /// 逻辑或 `||`（短路求值，结果为 int）。
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOpKind {
    Plus,
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastKind {
    /// 由上下文决定的隐式转换（例如数组到指针、左值到右值等）。
    Dependant,
    /// 左值转换为右值。
    LValueToRValue,
    /// 数组退化为指向首元素的指针。
    ArrayToPointer,
    /// int 隐式转换为 float。
    IntToFloat,
    /// float 隐式转换为 int（截断小数部分）。
    FloatToInt,
}

/// 声明。
#[derive(Debug, Clone)]
pub struct Decl {
    pub id: NodeId,
    pub ident: Ident,
    pub span: Span,
    pub kind: DeclKind,
    /// 声明类型：变量为变量自身类型，函数为函数类型。
    pub ty: P<ValueType>,
    /// 是否为 `const` 声明。SysY 的常量必须在编译期求值。
    pub is_const: bool,
    /// 常量声明在编译期求值后的结果；非 `const` 声明为 `None`。
    pub const_value: Option<ConstValue>,
}

#[derive(Debug, Clone)]
pub enum DeclKind {
    /// 函数声明/定义。内建函数通过 `Function::body == None` 表示。
    FunctionDecl(P<Function>),
    /// 变量声明，可带初始值；`None` 表示没有显式初始化。
    VariableDecl(Option<P<Expr>>),
}

/// 函数。
#[derive(Debug, Clone)]
pub struct Function {
    pub return_type: P<ValueType>,
    /// 形参声明；数组形参的类型表示为 `Pointer(数组元素类型)`。
    pub params: Vec<P<Decl>>,
    /// `None` 表示运行时库/内建函数（没有函数体）。
    pub body: Option<P<Block>>,
    /// 函数参数所在的作用域；内建函数没有。
    pub scope: Option<P<Scope>>,
}
