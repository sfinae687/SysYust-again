//! AST 公共工具：位置信息与标识符。

/// 标识符。
pub type Ident = String;

/// 共享指针别名。
pub type P<T> = std::rc::Rc<T>;

/// 源码位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Loc {
    /// 行号，从 1 开始。
    pub line: usize,
    /// 列号，从 1 开始。
    pub column: usize,
    /// 从文件开头开始的字节偏移。
    pub offset: usize,
}

impl Loc {
    pub const fn new(line: usize, column: usize, offset: usize) -> Self {
        Self {
            line,
            column,
            offset,
        }
    }
}

/// 源码区间 `[start, end)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: Loc,
    pub end: Loc,
}

impl Span {
    pub const fn new(start: Loc, end: Loc) -> Self {
        Self { start, end }
    }

    /// 合并两个区间（第一个在前）。
    pub fn join(self, other: Span) -> Span {
        Span {
            start: self.start,
            end: other.end,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_join_covers_both_spans() {
        let first = Span::new(Loc::new(1, 1, 0), Loc::new(1, 5, 4));
        let second = Span::new(Loc::new(1, 6, 5), Loc::new(1, 8, 7));
        let span = first.join(second);
        assert_eq!(span.start, Loc::new(1, 1, 0));
        assert_eq!(span.end, Loc::new(1, 8, 7));
    }
}
