//! The associated namespaces, classes and enumerations of a type
//! ([basic.lookup.argdep]/3), on the finished unit (spec/ast.md §29.2;
//! WP-3851). Sema's argument-dependent lookup calls the same functions
//! after instantiating the associated class template specializations it
//! needs; tooling clients call [`associated_entities`] on the `Ast` alone.

use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::{ArgListId, DeclId, QualType};
use crate::names::DeclName;
use crate::types::{ArgView, BuiltinType, TypeView};

/// The associated namespaces, classes and enumerations of one or more
/// types ([basic.lookup.argdep]/3), each a primary context / first
/// declaration, in discovery order.
#[derive(Default, Debug, Clone)]
pub struct AssocSet {
    /// Associated namespaces (primary contexts; the translation unit for
    /// the global namespace).
    pub namespaces: Vec<DeclId>,
    /// Associated classes (first declarations).
    pub classes: Vec<DeclId>,
    /// Associated enumerations (first declarations; /3.3, and
    /// `std::meta::operators` for `std::meta::info`, /3.1).
    pub enums: Vec<DeclId>,
    /// Classes whose direct enclosing class and (for specializations) own
    /// template arguments have been expanded (/3.2, WP-3730). Kept apart
    /// from `classes`, which also holds classes added only as enclosing
    /// classes or bases.
    expanded: Vec<DeclId>,
    /// Classes whose direct and indirect bases have been walked (WP-3730).
    bases_expanded: Vec<DeclId>,
    /// Whether per-namespace bringers are tracked (spec/ast.md §18.7.4,
    /// WP-3885). False by default so hot-path ADL pays nothing.
    track_bringers: bool,
    /// `(namespace_index, bringer_decl)` pairs in discovery order, deduplicated
    /// per pair; empty when `!track_bringers`.
    ns_bringers: Vec<(u32, DeclId)>,
}

impl AssocSet {
    /// Creates an empty set that also tracks, for each associated namespace,
    /// the associated entities that brought it ([basic.lookup.argdep]/3,
    /// spec/ast.md §18.7.4).
    pub fn with_bringers() -> AssocSet {
        AssocSet { track_bringers: true, ..AssocSet::default() }
    }

    /// True when per-namespace bringers are tracked on this set.
    #[inline]
    pub fn tracks_bringers(&self) -> bool {
        self.track_bringers
    }

    /// Returns the bringers for each namespace in [`Self::namespaces`], in
    /// discovery order (empty outer vector when `!self.tracks_bringers()`).
    pub fn bringers_by_namespace(&self) -> Vec<Vec<DeclId>> {
        if !self.track_bringers {
            return Vec::new();
        }
        let mut out = vec![Vec::new(); self.namespaces.len()];
        for &(idx, b) in &self.ns_bringers {
            if let Some(slot) = out.get_mut(idx as usize) {
                slot.push(b);
            }
        }
        out
    }
}

/// Bound on the type recursion (template arguments of template arguments
/// …); deeper parts add nothing. `add_type` with `depth` above it returns
/// at once, and each step into a component type or template argument adds
/// one.
pub const MAX_ASSOC_DEPTH: u32 = 64;

/// What `std::meta::info` associates ([basic.lookup.argdep]/3.1,
/// P2996R13): namespace `std::meta` (a primary context) and the
/// enumeration `std::meta::operators` when declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StdMeta {
    /// Namespace `std::meta` (primary context).
    pub ns: DeclId,
    /// `std::meta::operators`, if declared.
    pub operators: Option<DeclId>,
}

/// Whether `k` is a class kind (a class, a class template specialization
/// or partial specialization).
pub const fn is_class_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

/// The associated namespaces, classes and enumerations of type `t` on the
/// finished unit ([basic.lookup.argdep]/3).
///
/// What the finished unit cannot answer (spec/ast.md §29.2): an associated
/// class template specialization that was never instantiated has no
/// definition, so its bases, and what they associate, are missing (sema
/// instantiates it first; here it stays incomplete). `std::meta` is found
/// by the unit's lookup tables, which hold its inline namespaces' members
/// but do not follow using-directives.
pub fn associated_entities(ast: &Ast, t: QualType) -> AssocSet {
    let mut out = AssocSet::default();
    let meta = || std_meta(ast);
    Assoc { ast, meta: &meta }.add_type(t, &mut out, 0);
    out
}

/// Adds the associated entities of type `t` to `out`, at recursion depth
/// `depth` (0 for an argument's type; [`MAX_ASSOC_DEPTH`]). `meta`
/// resolves `std::meta` the first time a `std::meta::info` is met (it is
/// called again for each one).
pub fn add_type_associated(
    ast: &Ast,
    t: QualType,
    out: &mut AssocSet,
    depth: u32,
    meta: &dyn Fn() -> Option<StdMeta>,
) {
    Assoc { ast, meta }.add_type(t, out, depth);
}

/// `std::meta` and `std::meta::operators` as the unit's lookup tables
/// find them (members of inline namespaces included; using-directives not
/// followed).
pub fn std_meta(ast: &Ast) -> Option<StdMeta> {
    let syms = ast.symbols();
    let ns_named = |ctx: DeclId, name: &str| {
        let s = syms.get(name)?;
        ast.lookup_local(ctx, DeclName::ident(s))
            .iter()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace)
    };
    let std = ns_named(ast.tu, "std")?;
    let ns = ast.primary_context(ns_named(std, "meta")?);
    let operators = syms.get("operators").and_then(|s| {
        ast.lookup_local(ns, DeclName::ident(s))
            .iter()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Enum)
    });
    Some(StdMeta { ns, operators })
}

impl Ast {
    /// The innermost namespace (or the translation unit) enclosing `d`,
    /// as a primary context.
    pub fn innermost_namespace(&self, d: DeclId) -> Option<DeclId> {
        let mut cur = self.decls.get(d).ctx();
        while let Some(c) = cur {
            if matches!(self.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return Some(self.primary_context(c));
            }
            cur = self.decls.get(c).ctx();
        }
        None
    }
}

struct Assoc<'a> {
    ast: &'a Ast,
    meta: &'a dyn Fn() -> Option<StdMeta>,
}

impl Assoc<'_> {
    fn kind_of(&self, d: DeclId) -> DeclKind {
        self.ast.decls.get(d).kind()
    }

    fn add_namespace(&self, ns: DeclId, bringer: Option<DeclId>, out: &mut AssocSet) {
        if out.track_bringers {
            let idx = if let Some(i) = out.namespaces.iter().position(|&n| n == ns) {
                i
            } else {
                let i = out.namespaces.len();
                out.namespaces.push(ns);
                i
            };
            let b = bringer.unwrap_or(ns);
            let pair = (idx as u32, b);
            if out.ns_bringers.contains(&pair) {
                return;
            }
            out.ns_bringers.push(pair);
        } else {
            if out.namespaces.contains(&ns) {
                return;
            }
            out.namespaces.push(ns);
        }
        // /3: an inline namespace adds its enclosing namespace, and a
        // namespace its inline namespaces.
        let ast = self.ast;
        if self.kind_of(ns) == DeclKind::Namespace
            && ast.decls.namespace(ast.first(ns)).is_some_and(crate::decl::NamespaceData::is_inline)
            && let Some(p) = ast.decls.get(ns).ctx()
            && matches!(self.kind_of(p), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            self.add_namespace(ast.primary_context(p), bringer, out);
        }
        for &c in ast.lookup.inline_children(ns) {
            self.add_namespace(c, bringer, out);
        }
    }

    fn add_entity_ns(&self, d: DeclId, bringer: DeclId, out: &mut AssocSet) {
        if let Some(ns) = self.ast.innermost_namespace(d) {
            self.add_namespace(ns, Some(bringer), out);
        }
    }

    /// Adds class `c` (and its innermost enclosing namespace, nothing
    /// else) as an associated class.
    fn add_class_only(&self, c: DeclId, out: &mut AssocSet) {
        let f = self.ast.first(c);
        if out.classes.contains(&f) {
            return;
        }
        out.classes.push(f);
        self.add_entity_ns(c, f, out);
    }

    /// /3.2: the class, the class it is a member of, its bases; a
    /// specialization's template arguments (its own only: not a base's or
    /// the enclosing class's, as clang `addAssociatedClassesAndNamespaces`).
    ///
    /// Presence in `out.classes` is tracked apart from `out.expanded`
    /// (enclosing class and template arguments) and `out.bases_expanded`
    /// (base-class walk), so a class first added only as an enclosing class
    /// or a base is still fully expanded when later reached as an
    /// associated class itself, and has its bases walked when later reached
    /// as a base (WP-3730).
    fn add_class(&self, c: DeclId, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        let f = ast.first(c);
        self.add_class_only(c, out);
        if out.expanded.contains(&f) {
            return;
        }
        out.expanded.push(f);
        if let Some(p) = ast.decls.get(c).ctx()
            && is_class_kind(self.kind_of(p))
        {
            self.add_class_only(p, out);
        }
        if let Some((_, s)) = ast.spec_info(c) {
            self.add_args(s.args, out, depth + 1);
        }
        let mut stack = Vec::new();
        if !out.bases_expanded.contains(&f) {
            out.bases_expanded.push(f);
            stack.push(ast.definition(c).unwrap_or(c));
        }
        while let Some(x) = stack.pop() {
            for b in ast.decls.bases(x, &ast.lists) {
                if let Some(b) = ast.types.as_record(b.ty) {
                    self.add_class_only(b, out);
                    let bf = ast.first(b);
                    if !out.bases_expanded.contains(&bf) {
                        out.bases_expanded.push(bf);
                        stack.push(ast.definition(b).unwrap_or(b));
                    }
                }
            }
        }
    }

    fn add_args(&self, l: ArgListId, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let ast = self.ast;
        for a in ast.types.args(l) {
            match a.view() {
                ArgView::Type(t) => self.add_type(t, out, depth + 1),
                ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                    // /3.2: a template template argument's template: its
                    // namespace, and its class if a member.
                    if let Some(d) = ast.types.template_decl(n) {
                        if let Some(p) = ast.decls.get(d).ctx()
                            && is_class_kind(self.kind_of(p))
                        {
                            self.add_class_only(p, out);
                        }
                        self.add_entity_ns(d, ast.first(d), out);
                    }
                }
                ArgView::Pack(p) => self.add_args(p, out, depth + 1),
                _ => {}
            }
        }
    }

    fn add_type(&self, t: QualType, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let ast = self.ast;
        match ast.types.canonical_view(t) {
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::IncompleteArray(p)
            | TypeView::Atomic(p) => self.add_type(p, out, depth + 1),
            TypeView::ConstantArray(a) => self.add_type(a.elem, out, depth + 1),
            TypeView::Function(f) => {
                for &p in ast.types.params(&f) {
                    self.add_type(p, out, depth + 1);
                }
                self.add_type(f.ret(), out, depth + 1);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.add_type(QualType::from(class), out, depth + 1);
                self.add_type(pointee, out, depth + 1);
            }
            TypeView::Record(d) => self.add_class(d, out, depth),
            TypeView::Enum(d) => {
                // /3.3: the innermost enclosing namespace; the class of
                // which it is a member.
                if let Some(p) = ast.decls.get(d).ctx()
                    && is_class_kind(self.kind_of(p))
                {
                    self.add_class_only(p, out);
                }
                let f = ast.first(d);
                if !out.enums.contains(&f) {
                    out.enums.push(f);
                }
                self.add_entity_ns(d, f, out);
            }
            // /3.1 (P2996R13): the associated set of std::meta::info is the
            // enumeration std::meta::operators, so std::meta is its
            // associated namespace and an unqualified `type_of(r)` finds
            // std::meta::type_of.
            TypeView::Builtin(_)
                if ast.types.canonical(t).without_quals() == BuiltinType::MetaInfo.qual_type() =>
            {
                if let Some(m) = (self.meta)() {
                    let bringer = m.operators.map(|e| ast.first(e));
                    if let Some(f) = bringer
                        && !out.enums.contains(&f)
                    {
                        out.enums.push(f);
                    }
                    self.add_namespace(m.ns, bringer, out);
                }
            }
            _ => {}
        }
    }
}
