//! What code generation takes from the order in which it emits functions,
//! and no row holds: a caller is `nounwind` when every function it calls is
//! known not to throw, which the body of a callee says only once it has
//! been emitted; and `llvm.used` is ordered. Start-up lists are in `init_order`.

use kiln_abi::emission::{Always, Elsewhere, Emission, Emit, NoSymbol, OnUse, Unknown};
use kiln_ast::attr::AttrKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::FxHashMap;

use super::UnknownReason;
use super::rows::has_attr;
use super::stream::{Stream, fact};

/// A function with a digest.
#[derive(Debug)]
pub(super) struct Emitted {
    /// Its first declaration, and the one with the body.
    pub(super) first: DeclId,
    pub(super) def: DeclId,
    pub(super) key: u128,
    /// The first declarations of the functions and variables it names.
    pub(super) refs: Vec<DeclId>,
    pub(super) place: Place,
    /// Whether its declaration says that it does not throw.
    pub(super) nothrow: bool,
}

/// When code generation emits a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// Where its definition stands in the unit.
    Defined,
    /// After all of those, in the order of the first references.
    Used,
    /// Not at all: no caller reads more than its declaration.
    Never,
    /// Not known here: an explicit instantiation stands where its
    /// directive does, for one.
    Unsure,
}

impl Place {
    pub(super) fn of(ast: &Ast, first: DeclId, rules: &[Emit<'_>; 2]) -> Self {
        let [a, b] = [&rules[0], &rules[1]].map(|r| Self::from(ast, first, r.function(first)));
        if a == b { a } else { Self::Unsure }
    }

    fn from(ast: &Ast, first: DeclId, emission: Emission) -> Self {
        let kind = ast
            .spec_info(first)
            .map(|(_, s)| s.kind)
            .or_else(|| ast.member_spec_info(first).map(|(_, m)| m.kind));
        let written = kind.is_none_or(|k| k == SpecKind::ExplicitSpecialization);
        match emission {
            Emission::Always(Always::Strong | Always::Weak | Always::Retained) if written => {
                Self::Defined
            }
            Emission::OnUse(
                OnUse::WeakOdr
                | OnUse::Inline
                | OnUse::NotUserProvided
                | OnUse::ImplicitInstantiation
                | OnUse::Internal
                | OnUse::ModuleImplementation,
            ) => Self::Used,
            // At -O0 the body of a function that is defined elsewhere is
            // kept only for the always-inliner, emitted on use
            // (`Cg::keeps_available_externally`). Of any other its callers
            // read the declaration alone. An attribute that this does not
            // honor (`noinline` beside it) makes the order stricter.
            Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration | Elsewhere::GnuInline)
                if has_attr(ast, first, AttrKind::ALWAYS_INLINE) =>
            {
                Self::Used
            }
            Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration | Elsewhere::GnuInline)
            | Emission::NoSymbol(NoSymbol::Immediate | NoSymbol::Deleted) => Self::Never,
            Emission::Always(
                Always::Strong | Always::Weak | Always::Retained | Always::WeakOdr,
            )
            | Emission::Elsewhere(
                Elsewhere::NoDefinition
                | Elsewhere::PureNoBody
                | Elsewhere::CInlineDefinition
                | Elsewhere::ImportedModuleUnit
                | Elsewhere::KeyFunctionElsewhere,
            )
            | Emission::NoSymbol(
                NoSymbol::FailedSubstitution
                | NoSymbol::DeclarationOnly
                | NoSymbol::Dependent
                | NoSymbol::Builtin
                | NoSymbol::NotDynamic
                | NoSymbol::Incomplete,
            )
            | Emission::Unknown(
                Unknown::Invalid
                | Unknown::NoTemplateLink
                | Unknown::Attribute
                | Unknown::Module
                | Unknown::AnonymousSubobject,
            ) => Self::Unsure,
        }
    }
}

/// Writes the order of the functions whose code can depend on it. Nothing
/// is written for functions that have no such relation.
pub(super) fn order(ast: &Ast, all: &[Emitted], out: &mut Stream) -> Result<(), UnknownReason> {
    let unsure = || Err(fact("place where a function is emitted"));
    // Instantiations made at the end of the unit follow everything else.
    let late: FxHashMap<DeclId, usize> = ast
        .templates
        .end_of_tu_defs()
        .iter()
        .enumerate()
        .map(|(i, &d)| (ast.first(d), i))
        .collect();
    let rank = |i: usize| match late.get(&all[i].first) {
        Some(&at) => (1_u8, at),
        None => (0, all[i].def.index() as usize),
    };
    let sequence = |mut group: Vec<usize>| {
        group.sort_unstable_by_key(|&i| rank(i));
        group.dedup();
        let mut s = Stream::new();
        for i in group {
            s.byte(rank(i).0);
            s.u128(all[i].key);
        }
        s.finish()
    };

    let at: FxHashMap<DeclId, usize> = all.iter().enumerate().map(|(i, f)| (f.first, i)).collect();
    let mut pairs = Vec::new();
    let mut roots = Vec::new();
    let mut groups = Groups((0..all.len()).collect());
    let mut chained = vec![false; all.len()];
    for (caller, f) in all.iter().enumerate() {
        for callee in f.refs.iter().filter_map(|d| at.get(d).copied()) {
            if caller == callee {
                continue;
            }
            match (f.place, all[callee].place) {
                (Place::Never, Place::Never | Place::Unsure | Place::Used | Place::Defined)
                | (Place::Unsure | Place::Used | Place::Defined, Place::Never)
                | (Place::Used, Place::Defined) => {}
                (Place::Defined, Place::Defined) if all[callee].nothrow => {}
                (Place::Unsure, Place::Unsure | Place::Used | Place::Defined)
                | (Place::Used | Place::Defined, Place::Unsure) => return unsure(),
                (Place::Defined, Place::Defined) => {
                    pairs.push((f.key, all[callee].key, rank(callee) < rank(caller)));
                }
                (Place::Defined, Place::Used) => roots.push((caller, callee)),
                (Place::Used, Place::Used) => {
                    groups.join(caller, callee);
                    chained[caller] = true;
                    chained[callee] = true;
                }
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    for (caller, callee, before) in pairs {
        out.byte(1);
        out.u128(caller);
        out.u128(callee);
        out.byte(u8::from(before));
    }

    // Functions emitted on use that name each other: which is first depends
    // on the first reference to each, so on the order of their callers too.
    let mut members: FxHashMap<usize, Vec<usize>> = FxHashMap::default();
    for i in (0..all.len()).filter(|&i| chained[i]) {
        members.entry(groups.root(i)).or_default().push(i);
    }
    for (caller, callee) in roots {
        if chained[callee] {
            members.entry(groups.root(callee)).or_default().push(caller);
        }
    }
    let mut chains: Vec<u128> = members.into_values().map(sequence).collect();
    chains.sort_unstable();
    for c in chains {
        out.byte(2);
        out.u128(c);
    }

    let listed = |i: usize, kind| {
        has_attr(ast, all[i].first, kind) || ast.inherited_attr(all[i].def, kind).is_some()
    };
    let list: Vec<usize> = (0..all.len())
        .filter(|&i| listed(i, AttrKind::USED) || listed(i, AttrKind::RETAIN))
        .collect();
    if list.len() >= 2 {
        if list.iter().any(|&i| all[i].place != Place::Defined) {
            return unsure();
        }
        out.byte(3);
        out.u128(sequence(list));
    }
    Ok(())
}

/// Sets that are joined, each with the index of one member as its name.
struct Groups(Vec<usize>);

impl Groups {
    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a] = b;
    }
}
