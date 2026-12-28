//! What the mangler writes otherwise when it names a symbol as `g++` does
//! ([`AnonIds::with_gnu_names`], for [`crate::unit_symbols`] only).

use kiln_ast::Ast;
use kiln_ast::ids::{DeclId, NnsId};
use kiln_ast::types::Nns;
use kiln_source::fx::FxHashMap;

use super::{AnonIds, Mangler, StructorSpelling, constrained_friend_class};

/// How `g++` tells a closure type from the others.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GnuClosure {
    /// The place among the closure types of one signature in what holds the
    /// lambda-expression, from 1.
    pub(crate) number: u32,
    /// The variable or data member whose initializer holds it: `None` in the
    /// body of a function.
    pub(crate) owner: Option<DeclId>,
}

/// The names `g++` gives: its version and its closure types.
#[derive(Default, Debug)]
pub(crate) struct GnuNames {
    version: u32,
    closures: FxHashMap<DeclId, GnuClosure>,
}

impl AnonIds {
    /// This table, naming as `g++` `version` does where a form is modelled
    /// (spec/abi.md "Unit symbols"), its closure types as `closures` tells.
    /// For [`crate::unit_symbols`] only: the names kiln emits are clang's.
    #[must_use]
    pub(crate) fn with_gnu_names(
        self,
        version: u32,
        closures: FxHashMap<DeclId, GnuClosure>,
    ) -> Self {
        AnonIds { gnu: Some(Box::new(GnuNames { version, closures })), ..self }
    }

    /// How `g++` tells closure type `d` apart, when names are its own.
    pub(crate) fn gnu_closure(&self, ast: &Ast, d: DeclId) -> Option<GnuClosure> {
        self.gnu.as_ref()?.closures.get(&ast.first(d)).copied()
    }

    /// Whether some compiler or version numbers closure type `d` otherwise
    /// than the others.
    pub(crate) fn is_counted_apart(&self, ast: &Ast, d: DeclId) -> bool {
        self.doubts.as_ref().is_some_and(|x| x.apart.contains(&ast.first(d)))
    }

    /// Whether names are those of `g++`.
    pub(super) fn is_gnu(&self) -> bool {
        self.gnu.is_some()
    }
}

impl Mangler<'_, '_> {
    /// Whether names hold no constraint: g++ writes neither a
    /// requires-clause nor a type-constraint before 14, and no template
    /// parameter declaration that tells two templates apart.
    pub(super) fn unconstrained(&self) -> bool {
        self.anon.gnu.as_ref().is_some_and(|g| g.version < 14)
    }

    /// The class whose scope constrained friend `d` is named in. g++ names
    /// it in its namespace before 14, as any friend.
    pub(super) fn constrained_friend_scope(&self, d: DeclId) -> Option<DeclId> {
        if self.unconstrained() {
            return None;
        }
        constrained_friend_class(self.ast, d)
    }

    /// How the function around a local entity is spelled: g++ names a
    /// constructor or destructor there without its variant (`C4`, `D4`),
    /// clang the complete one.
    pub(super) fn scope_structors(&self) -> StructorSpelling {
        if self.anon.is_gnu() { StructorSpelling::Unified } else { self.structors }
    }

    /// `M`, which ends the prefix `c` of a closure type: g++ leaves it out
    /// behind a variable template specialization.
    pub(super) fn closure_prefix_end(&mut self, c: DeclId) {
        if !(self.anon.is_gnu() && self.ast.spec_info(c).is_some()) {
            self.out.push('M');
        }
    }
}

/// The signature g++ counts a closure type with call operator `op` by: that
/// of the name, without its constraints. `None` when it names a closure type
/// or an unnamed class.
pub(crate) fn closure_signature(ast: &Ast, op: DeclId) -> Option<String> {
    let mut anon = AnonIds::new().with_gnu_names(13, FxHashMap::default());
    let mut m = Mangler::new_unsuppressed(ast, &mut anon, "");
    m.lambda_sig(Some(op));
    let out = m.out;
    (!out.contains("Ul") && !out.contains("Ut") && !out.contains('$')).then_some(out)
}

/// Whether `n` names a namespace: g++ writes the name of a function a call
/// of a dependent type looks up there without it.
pub(crate) fn names_namespace(ast: &Ast, n: NnsId) -> bool {
    matches!(
        ast.types.nns_view(n),
        Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. }
    )
}
