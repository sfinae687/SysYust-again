//! IR 实体标识。
//!
//! 所有 ID 都是 newtype（内部 `u32` 索引），避免把不同实体的 ID 混用。
//! 它们是“arena 下标”而不是指针：`GlobalId` 索引 `Module::globals`，
//! `FunctionId` 索引 `Module::functions`，`BlockId` 索引 `Function::blocks`，
//! `ValueId` 索引 `Function::values`。

use std::fmt;

macro_rules! entity_id {
    ($name:ident, $prefix:literal) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(transparent)]
        pub struct $name(u32);

        impl $name {
            /// 由 arena 下标构造。
            pub const fn new(raw: u32) -> Self {
                Self(raw)
            }

            /// 返回 arena 下标。
            pub const fn raw(self) -> u32 {
                self.0
            }

            /// 返回 arena 下标（`usize`，便于直接索引 `Vec`）。
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($prefix, "{}"), self.0)
            }
        }
    };
}

entity_id!(GlobalId, "g");
entity_id!(FunctionId, "f");
entity_id!(BlockId, "b");
entity_id!(ValueId, "v");

/// 指令在块内的位置。
///
/// 注意：删除/重排指令会使 `(block, index)` 失效；执行这类变换的 pass 必须同时
/// 更新引用该指令结果的值（或提供 remap 表）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstructionId {
    /// 指令所在的基本块。
    pub block: BlockId,
    /// 指令在该块 `instructions` 中的下标。
    pub index: u32,
}

impl InstructionId {
    pub const fn new(block: BlockId, index: u32) -> Self {
        Self { block, index }
    }
}

impl fmt::Display for InstructionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "inst({}, {})", self.block, self.index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_distinct_newtypes_with_stable_prefixes() {
        assert_eq!(GlobalId::new(3).to_string(), "g3");
        assert_eq!(FunctionId::new(4).to_string(), "f4");
        assert_eq!(BlockId::new(5).to_string(), "b5");
        assert_eq!(ValueId::new(6).to_string(), "v6");
        assert_eq!(ValueId::new(6).index(), 6);
        assert_eq!(
            InstructionId::new(BlockId::new(1), 2).to_string(),
            "inst(b1, 2)"
        );
    }
}
