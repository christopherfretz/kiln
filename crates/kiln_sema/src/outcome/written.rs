//! What code generation reads from a type as it is written and the
//! canonical type does not hold: the alignment and the attributes that
//! typedef-names carry, and before C++17 whether a function type can
//! throw. Each fact is asked of the function that code generation asks.

use kiln_ast::attr::AttrNode;
use kiln_ast::{Ast, QualType, TypeId};
use kiln_source::fx::FxHashMap;

use super::UnknownReason;
use super::stream::{Stream, fact};
use crate::layout::WrittenLayouts;
use crate::target::Target;

/// The digest of a type's written facts, `None` when its canonical type
/// says all.
type Facts = Option<u128>;

/// The written facts of the types of one run.
#[derive(Debug)]
pub(super) struct WrittenTypes<'a> {
    ast: &'a Ast,
    layouts: WrittenLayouts<'a>,
    /// Per type as written. Qualifiers are in the canonical type.
    memo: FxHashMap<TypeId, Facts>,
    /// The types that [`Self::facts`] took apart.
    pub(super) steps: u64,
}

impl<'a> WrittenTypes<'a> {
    pub(super) fn new(ast: &'a Ast, target: &'a Target) -> Self {
        Self {
            ast,
            layouts: WrittenLayouts::new(ast, target),
            memo: FxHashMap::default(),
            steps: 0,
        }
    }

    /// The facts of `q` and of every type it is made of.
    pub(super) fn facts(&mut self, q: QualType) -> Result<Facts, UnknownReason> {
        let ast = self.ast;
        let mut stack = vec![(q, false)];
        while let Some((t, parts_done)) = stack.pop() {
            if ast.types.is_canonical(t.ty()) || self.memo.contains_key(&t.ty()) {
                continue;
            }
            self.steps += 1;
            let Some(parts) = ast.written_parts(t) else {
                return Err(fact("type as written"));
            };
            if parts_done {
                let parts: Vec<Facts> = parts.iter().map(|&p| self.known(p)).collect();
                let own = self.own(t, &parts);
                self.memo.insert(t.ty(), own);
            } else {
                stack.push((t, true));
                stack.extend(parts.into_iter().map(|p| (p, false)));
            }
        }
        Ok(self.known(q))
    }

    fn known(&self, q: QualType) -> Facts {
        self.memo.get(&q.ty()).copied().flatten()
    }

    /// The facts of `q` itself, then those of its parts by their position.
    fn own(&mut self, q: QualType, parts: &[Facts]) -> Facts {
        let ast = self.ast;
        let canonical = ast.types.canonical(q);
        let mut out = Stream::new();
        let mut any = false;
        let mut add = |what: u8, value: u128| {
            out.byte(what);
            out.u128(value);
            any = true;
        };
        // A part can only change the layout of an array, a vector, a
        // complex or an atomic type of it.
        if ast.layout_attributed_typedef(q) || parts.iter().any(Option::is_some) {
            // The size follows: an array's is a multiple of the alignment of
            // its element, which is a part.
            let own = self.layouts.align(q);
            if own != self.layouts.align(canonical) {
                add(1, u128::from(own));
            }
            // Also when it asks for the alignment the type has.
            if let Some(align) = self.layouts.typedef_align(q) {
                add(2, u128::from(align));
            }
        }
        if ast.type_may_alias(q) && !ast.type_may_alias(canonical) {
            add(3, 1);
        }
        if let Some(n) = ast.typedef_align_value(q)
            && n.flags & AttrNode::ALIGN_VALUE_DEPENDENT == 0
        {
            add(4, u128::from(n.a));
        }
        let nothrow = |t| ast.types.proto(t).is_some_and(|p| ast.types.exc_spec(p).is_nothrow());
        if nothrow(q) && !nothrow(canonical) {
            add(5, 1);
        }
        for (i, &part) in parts.iter().enumerate() {
            if let Some(part) = part {
                add(6, i as u128);
                add(7, part);
            }
        }
        any.then(|| out.finish())
    }
}
