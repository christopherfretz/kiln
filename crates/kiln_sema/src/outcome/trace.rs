//! The first difference of two rows: one row's stream with the node that
//! wrote each byte.

use std::fmt;

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, ExprId, StmtId};
use kiln_source::SourceManager;

use super::UnknownReason;
use super::place::{Place, Places};
use super::stream::{IndexedNode, SideIndex};

/// A node of a parse that writes a part of a row's stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StreamNode {
    /// An expression.
    Expr(ExprId),
    /// A statement.
    Stmt(StmtId),
    /// A declaration: the row's own entity, one met in a statement, or one
    /// that is referred to.
    Decl(DeclId),
}

/// The kind of a [`StreamNode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// Of an expression.
    Expr(ExprKind),
    /// Of a statement.
    Stmt(StmtKind),
    /// Of a declaration.
    Decl(DeclKind),
}

/// A node with what can be read without its parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeInfo {
    /// The node, for a caller whose parse is alive.
    pub node: StreamNode,
    /// Its kind.
    pub kind: NodeKind,
    /// Its location; `None` when no file holds it.
    pub place: Option<Place>,
}

/// One row's stream, the bytes the `core` of its digest is the hash of, with
/// the node that wrote each part. Owned data, for [`first_difference`].
#[derive(Clone, Debug)]
pub struct RowStream {
    bytes: Vec<u8>,
    nodes: Vec<StreamPart>,
}

#[derive(Clone, Debug)]
struct StreamPart {
    offset: usize,
    depth: usize,
    /// [`IndexedNode::node`].
    info: Option<NodeInfo>,
}

/// Why a row has no [`RowStream`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRowStream {
    /// The unit has no row of this key.
    NoRow,
    /// The unit or the row is unknown.
    Unknown(UnknownReason),
}

impl fmt::Display for NoRowStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRow => f.write_str("no such row"),
            Self::Unknown(r) => write!(f, "unknown: {r}"),
        }
    }
}

impl std::error::Error for NoRowStream {}

/// Where two streams differ first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamDifference {
    /// The offset of the first byte that differs, or the length of the
    /// shorter stream when the other one continues it.
    pub offset: usize,
    /// The nodes that write that byte before the edit, the innermost
    /// first, each inside the next, the row's own entity last.
    pub before: Vec<NodeInfo>,
    /// The same after the edit.
    pub after: Vec<NodeInfo>,
}

impl RowStream {
    pub(super) fn new(ast: &Ast, sm: &SourceManager, side: SideIndex) -> Self {
        let SideIndex { bytes, nodes } = side;
        let mut places = Places::new(sm);
        let nodes = nodes
            .into_iter()
            .map(|IndexedNode { offset, depth, node }| {
                let info = node.map(|node| {
                    let (kind, loc) = match node {
                        StreamNode::Expr(e) => {
                            let n = ast.exprs.get(e);
                            (NodeKind::Expr(n.kind()), n.loc())
                        }
                        StreamNode::Stmt(s) => {
                            let n = ast.stmts.get(s);
                            (NodeKind::Stmt(n.kind()), n.loc())
                        }
                        StreamNode::Decl(d) => {
                            let n = ast.decls.get(d);
                            (NodeKind::Decl(n.kind()), n.loc())
                        }
                    };
                    NodeInfo { node, kind, place: places.of(loc) }
                });
                StreamPart { offset, depth, info }
            })
            .collect();
        Self { bytes, nodes }
    }

    /// The nodes whose part of the stream holds `offset`, the innermost
    /// first. A node is inside an earlier one when no part from there on
    /// was taken up with fewer items deferred. A part without a node ends
    /// the earlier children of the node it belongs to.
    fn nodes_at(&self, offset: usize) -> Vec<NodeInfo> {
        let mut found = Vec::new();
        let mut least = usize::MAX;
        for part in self.nodes.iter().rev().skip_while(|p| p.offset > offset) {
            if part.depth <= least {
                found.extend(part.info.clone());
                least = part.depth;
            }
        }
        found
    }
}

/// The first place where the streams of one row before and after an edit
/// differ; `None` when they are equal. Neither parse is read: the kinds
/// and places of the result stand alone. Its [`StreamNode`]s are ids of
/// the two trees, for a caller that keeps both parses alive.
#[must_use]
pub fn first_difference(before: &RowStream, after: &RowStream) -> Option<StreamDifference> {
    let (b, a) = (&before.bytes, &after.bytes);
    let offset = b
        .iter()
        .zip(a)
        .position(|(b, a)| b != a)
        .or_else(|| (b.len() != a.len()).then(|| b.len().min(a.len())))?;
    Some(StreamDifference {
        offset,
        before: before.nodes_at(offset),
        after: after.nodes_at(offset),
    })
}
