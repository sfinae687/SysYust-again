//! AST 节点标识。

use std::fmt;

/// 在 AST 中唯一标识一个节点。
///
/// 用 newtype 而不是裸 `usize`，避免和其它 ID/偏移量混用。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct NodeId(u32);

impl NodeId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// 声明在 [`crate::Program`] 声明表中的标识。
///
/// 与 `NodeId` 区分开，避免把"节点"和"声明"两种 ID 混用。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct DeclId(NodeId);

impl DeclId {
    pub const fn new(node: NodeId) -> Self {
        Self(node)
    }

    pub const fn node_id(self) -> NodeId {
        self.0
    }
}

impl fmt::Display for DeclId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "decl#{}", self.0)
    }
}
