use lsp_types::{Position, Range};

/// Converts byte offsets to LSP positions, which count UTF-16 code units.
/// Minified files keep everything on one line, so no lookup may scan a line.
pub(super) struct Lines {
    starts: Vec<usize>,
    /// Offset after each non-ASCII character, with the surplus of bytes over code units so far.
    surplus: Vec<(usize, usize)>,
    origin: Position,
}

impl Lines {
    pub fn new(text: &str, origin: Position) -> Self {
        let mut total = 0;
        Self {
            starts: std::iter::once(0)
                .chain(text.match_indices('\n').map(|(index, _)| index + 1))
                .collect(),
            surplus: text
                .char_indices()
                .filter(|(_, c)| !c.is_ascii())
                .map(|(index, c)| {
                    total += c.len_utf8() - c.len_utf16();
                    (index + c.len_utf8(), total)
                })
                .collect(),
            origin,
        }
    }

    fn surplus(&self, offset: usize) -> usize {
        self.surplus
            .partition_point(|(end, _)| *end <= offset)
            .checked_sub(1)
            .map_or(0, |index| self.surplus[index].1)
    }

    pub fn position(&self, offset: usize) -> Position {
        let row = self.starts.partition_point(|start| *start <= offset) - 1;
        let start = self.starts[row];
        let column = offset - start - (self.surplus(offset) - self.surplus(start));
        let shift = if row == 0 { self.origin.character } else { 0 };
        Position::new(self.origin.line + row as u32, shift + column as u32)
    }

    pub fn range(&self, span: std::ops::Range<usize>) -> Range {
        Range::new(self.position(span.start), self.position(span.end))
    }
}
