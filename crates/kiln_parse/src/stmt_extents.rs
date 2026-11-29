//! Statement extents for tooling clients (spec/ast.md §26, WP-3702):
//! [`kiln_ast::stmt_extent::StmtExtents`] mapped to bytes of one file by the
//! rule of `kiln_lex::token_range_split` (spec/lex.md "Token ranges"), and the
//! `-fkiln-dump-stmt-extents` dump.

use std::fmt::Write as _;

use kiln_ast::Ast;
use kiln_ast::ids::StmtId;
use kiln_ast::stmt_extent::StmtExtents as TreeStmtExtents;
use kiln_lex::LexOptions;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

/// The written extents of a finished unit's statements: the tree view, the
/// source manager its locations are in, and the lexer options of the unit (to
/// measure the last token).
pub struct StmtExtents<'a> {
    ast: &'a Ast,
    tree: TreeStmtExtents<'a>,
    sm: &'a SourceManager,
    interner: &'a Interner,
    opts: LexOptions,
}

impl std::fmt::Debug for StmtExtents<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StmtExtents").finish_non_exhaustive()
    }
}

impl<'a> StmtExtents<'a> {
    /// The extents of `ast`'s statements, whose locations are in `sm` and
    /// whose identifiers `interner` holds, lexed with `opts` (the
    /// preprocessor's lexer options).
    pub fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        interner: &'a Interner,
        opts: LexOptions,
    ) -> Self {
        StmtExtents { ast, tree: TreeStmtExtents::new(ast), sm, interner, opts }
    }

    /// The first and the last token of `s` as written (spec/ast.md §26),
    /// including the terminating `;` where the grammar ends in one, or `None`:
    /// [`TreeStmtExtents::get`] when the two tokens are the bytes of one file
    /// by the rule of `kiln_lex::token_range_split`, so a `Some` is always
    /// [`Self::written_range`]'s `Some`.
    pub fn written_extent(&self, s: StmtId) -> Option<(Loc, Loc)> {
        let (first, last) = self.tree.get(s)?;
        self.range(first, last).map(|_| (first, last))
    }

    /// [`Self::written_extent`] as bytes of one file: `(file, begin, end)`,
    /// `end` exclusive.
    pub fn written_range(&self, s: StmtId) -> Option<(FileId, u32, u32)> {
        let (first, last) = self.tree.get(s)?;
        self.range(first, last)
    }

    fn range(&self, first: Loc, last: Loc) -> Option<(FileId, u32, u32)> {
        let r = kiln_lex::token_range_split(
            self.sm,
            self.interner,
            first,
            last,
            self.opts,
            &self.ast.split_greaters,
        )?;
        // A paste or stringizing buffer is no file a client can edit.
        (!self.sm.is_written_in_scratch_space(self.sm.loc(r.0, r.1))).then_some(r)
    }

    /// The `-fkiln-dump-stmt-extents` dump (spec/ast.md §26.5): one line per
    /// statement node of every written body ([`kiln_ast::dump::written_stmts`]),
    /// in the walk's order, `<kind> TAB <file> TAB <begin> TAB <end>` with byte
    /// offsets, `end` exclusive (matching `-fkiln-dump-expr-extents`, §21.4).
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for s in kiln_ast::dump::written_stmts(self.ast) {
            let kind = self.ast.stmts.get(s).kind();
            let _ = write!(out, "{kind:?}\t");
            if self.written_extent(s).is_some() {
                match self.written_range(s) {
                    Some((f, b, x)) => {
                        let _ = writeln!(out, "{}\t{b}\t{x}", self.sm.file_name(f));
                    }
                    None => out.push_str("!\tunmapped\t-\n"),
                }
            } else {
                let loc = self.ast.stmts.get(s).loc();
                match self.sm.offset_of(loc).filter(|_| loc.is_file()) {
                    Some((f, b)) => {
                        let _ = writeln!(out, "{}\t{b}\t-", self.sm.file_name(f));
                    }
                    None => out.push_str("-\t-\t-\n"),
                }
            }
        }
        out
    }
}
