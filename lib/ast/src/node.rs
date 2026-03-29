use crate::ast_type::{ReferenceType, ExprType};
use crate::ast_util::{Ident, NodeId, Span, P, Scope};

pub type TranslateUnit = Vec<P<Decl>>;

pub struct Stmt {
    pub id: NodeId,
    pub span: Span,
    pub kind: StmtKind,
}

pub enum StmtKind {
    NullStmt,
    ExprStmt(P<Expr>),
    DeclStmt(P<Decl>),
    ReturnStmt(Option<P<Expr>>),
    IfStmt {
        cond: P<Expr>,
        then_branch: P<Block>,
        else_branch: Option<P<Block>>,
    },
    WhileStmt {
        cond: P<Expr>,
        body: P<Block>,
    },
    BlockStmt(P<Block>),
}

pub struct Block {
    pub scope: P<Scope>,

    pub stmts: Vec<P<Stmt>>,
}

pub struct Expr {
    pub id: NodeId,
    pub span: Span,
    pub kind: ExprKind,
    pub ty: ExprType,
}

pub enum ExprKind {
    IntLiteral(i64),
    FloatLiteral(f64),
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
    Call {
        func: P<Expr>,
        args: Vec<P<Expr>>,
    },
    Index {
        array: P<Expr>,
        index: P<Expr>,
    },
    Cast {
        cast_kind: CastKind,
        expr: P<Expr>,
    },
    InitList(Vec<P<Expr>>),
}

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
}

pub enum UnaryOpKind {
    Plus,
    Neg,
    Not,
}

pub enum CastKind {
    Dependant,
    LValueToRValue,
    ArrayToPointer,

    IntToFloat,
    FloatToInt,
    IntToBool,
    FloatToBool,
}

pub struct Decl {
    pub id: NodeId,
    pub ident: Ident,
    pub span: Span,
    pub kind: DeclKind,
    pub ty: ExprType,
}

pub enum DeclKind {
    FunctionDecl(Option<P<Function>>),
    VariableDecl(Option<P<Expr>>),
}

pub struct Function {
    pub return_type: ExprType,
    pub params: Vec<(Ident, ExprType)>,
    pub body: P<Block>,

    // 函数作用域，通常这个作用域只是额外包含了函数的参数声明。
    pub scope: P<Scope>,
}
