//! Itanium C++ name mangling ([abi:mangling]): functions, variables and
//! static data members in namespaces and classes, member functions with
//! cv- and ref-qualifiers, constructors and destructors (`C1`/`C2`,
//! `D0`/`D1`/`D2`), conversion functions, class, function and variable
//! template specializations (type, integral, enumeration, `nullptr`,
//! declaration and template template arguments, packs), local entities
//! (`Z...E`), member pointers, guard variables (`_ZGV`) and reference
//! temporaries (`_ZGR`), with substitutions as clang 19 makes them. See
//! spec/abi.md §"Mangling".

use kiln_ast::Ast;
use kiln_ast::RawId;
use kiln_ast::attr::AttrKind;
use kiln_ast::consts::{ByteImage, ConstValue, Member, PrintEnv, PtrBase, Scalar, Shape};
use kiln_ast::decl::{DeclFlags, DeclKind, FnStorage, TemplLinkKind, VarStorage};
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::ids::{
    ArgListId, ConstValueId, DeclId, ExprId, QualType, ReflectionId, TemplateNameId,
    TemplateParamListId,
};
use kiln_ast::names::{DeclNameView, OverloadedOperator};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{
    ArgView, BuiltinType, ExcSpec, ExprOperand, FuncProto, NoexceptValue, Quals, RefQual,
    TemplateName, TypeFlags, TypeOfOperand, TypeView, VectorKind,
};
use kiln_source::fx::{FxHashMap, FxHashSet};

mod constraint;
mod dep;
pub(crate) mod gnu;
pub use dep::{
    CallSpellingContext, call_spelling_is_adl_open, call_spelling_uses_dependent_lookup,
    call_spelling_uses_dependent_lookup_in,
};
mod reflect;

pub use reflect::ReflectionMangling;

/// The enclosing portion of the encoding responsible for a visit.
/// Nested types retain their outer position (e.g. a template-id inside
/// a parameter is written at the parameter, not at the declarator-id).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NamePosition {
    /// The named declaration and its enclosing scopes.
    #[default]
    Name,
    /// An argument of the declared specialization.
    TemplateArgument,
    /// A parameter of the encoded signature.
    Parameter,
    /// An encoded function template result.
    Result,
    /// A result searched for implicit ABI tags.
    ResultTags,
    /// A variable type searched for implicit ABI tags.
    VariableTags,
}

impl NamePosition {
    /// True for a type trial whose contribution depends on its ABI tags.
    #[must_use]
    pub fn tag_conditional(self) -> bool {
        matches!(self, Self::ResultTags | Self::VariableTags)
    }
}

/// Origins visited while spelling one linkage name. Compound substitutions
/// refer back to the first encoding in this same symbol. Keeping that
/// encoding's visits therefore resolves them without replaying a type.
#[derive(Debug, Default)]
pub struct NameTrace {
    /// Named declarations in walk order, possibly repeated.
    pub declarations: Vec<(DeclId, NamePosition)>,
    // An explicit Name (a class prefix or conversion-type-id) must
    // protect its nested template arguments just as a parameter does.
    // None means a top-level specialization can start its own role.
    position: Option<NamePosition>,
    /// Some source name had no resolved declaration.
    pub unresolved: bool,
}

const ANONYMOUS_PREFIX: &str = "$_";
const CONST_OBJECT_PREFIX: &str = "__kiln_const_";

/// The ids of unnamed classes that have no mangling number (`$_N`; clang
/// `getAnonymousStructId`), handed out in first-mangle order: per function
/// for a class whose context is a function, else from one module-wide
/// counter whose next id is the number of ids handed out so far (the
/// per-function ones included). One table per module, shared by every
/// symbol mangled for it (spec/abi.md §"Mangling").
#[derive(Default, Debug)]
pub struct AnonIds {
    trace: Option<Box<NameTrace>>,
    ids: FxHashMap<DeclId, u32>,
    per_fn: FxHashMap<DeclId, u32>,
    /// Ids the unit itself settles, whatever is mangled first
    /// ([`crate::unit_symbols`]); empty in code generation.
    settled: FxHashMap<DeclId, u32>,
    /// What clang may write otherwise, noted for [`crate::unit_symbols`];
    /// `None` in code generation.
    doubts: Option<Box<Doubts>>,
    /// The qualifier of a dependent name in an expression is written as
    /// `g++` writes it ([`AnonIds::with_gnu_qualifiers`]).
    gnu_qualifiers: bool,
    /// Names are those of a `g++` ([`AnonIds::with_gnu_names`]).
    gnu: Option<Box<gnu::GnuNames>>,
    /// Local-tag discriminators (built on first use): the index of each
    /// named class or enumeration directly in a function among those of
    /// the same name there, in declaration order.
    local_tags: Option<FxHashMap<DeclId, u32>>,
    /// Unnamed-type discriminators (built on first use): the index of
    /// each unnamed class or enumeration without a typedef name for
    /// linkage among those of its class or function, in declaration
    /// order.
    unnamed_tags: Option<FxHashMap<DeclId, u32>>,
    /// Whether the module has any `abi_tag` attribute (computed on first
    /// use): without one no name carries implicit tags.
    abi_tags: Option<bool>,
    /// Reflection literals written (`L <info> <reflection> E`,
    /// spec/reflection.md §8.3), over every symbol mangled for the module.
    refl_literals: u64,
    /// How reflections mangle (`-fkiln-reflection-mangling=`).
    refl_mode: ReflectionMangling,
    /// Expressions with no encoding met in a requires-clause (the
    /// innermost unsupported subexpression), for a hard error
    /// ([`AnonIds::take_unmangleable`]; WP-818).
    unmangleable: Vec<ExprId>,
    /// Members of member pointer values whose `this` adjustment could not
    /// be computed (a class on the conversion path without a layout), for
    /// an internal error ([`AnonIds::take_unlaid_member_pointers`];
    /// WP-3903): a silent 0 would be a wrong symbol.
    unlaid_mptrs: Vec<DeclId>,
    /// `-fclang-compat=19` (any version before 20): a member-like
    /// constrained friend template's name has no class prefix
    /// ([`Mangler::member_like_friend_class`]).
    compat19: bool,
    /// Names carry no `abi_tag`, explicit or implicit
    /// ([`AnonIds::without_abi_tags`]).
    untagged: bool,
    /// TU-local synthetic ids for unmangleable or over-cap frozen constant
    /// objects (`PtrBase::Const`, WP-4293), keeping distinct internal
    /// specializations apart within a TU without colliding.
    const_objects: FxHashMap<ConstValueId, u32>,
    /// What the name being written holds ([`name_facts`]); `None`
    /// everywhere else.
    facts: Option<Box<NameFacts>>,
}

/// What a linkage name holds that is a fact of no canonical type in it
/// ([`name_facts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameFacts {
    /// The ABI tags in the order they are written, each with the number of
    /// entity names (namespaces are not counted) begun before its own.
    pub abi_tags: Vec<(u32, String)>,
    /// A function type in the name has an exception specification written.
    pub exception_spec: bool,
    /// The entity names begun so far.
    names: u32,
}

/// What the linkage name of function or variable `d` holds beside the
/// identities it is made of: the ABI tags of the entities it names, its own
/// implicit ones included, and whether an exception specification is
/// written in it. Before C++17 a canonical function type has none, but the
/// signature of a function template keeps the one that depends on a
/// template parameter.
pub fn name_facts(ast: &Ast, d: DeclId) -> NameFacts {
    let mut anon = AnonIds { facts: Some(Box::default()), ..AnonIds::default() };
    mangle_decl(ast, &mut anon, d);
    anon.facts.map(|f| *f).unwrap_or_default()
}

/// Where the names mangled with a table differ from clang's, or may:
/// kiln keeps some names independent of the order of a unit (spec/abi.md
/// "Unit symbols"). Noted while a name is written; no name depends on it.
#[derive(Default, Debug)]
pub(crate) struct Doubts {
    /// Local declarations clang numbers together, by first use.
    pub(crate) shared: FxHashSet<DeclId>,
    /// Local classes, enumerations and closure types clang numbers
    /// otherwise than kiln.
    pub(crate) apart: FxHashSet<DeclId>,
    /// clang's name depends on what the unit does not record, such as the
    /// order clang names things in.
    pub(crate) unsettled: bool,
    /// clang writes this form otherwise.
    pub(crate) diverges: bool,
}

impl AnonIds {
    /// This table, noting its [`Doubts`].
    #[must_use]
    pub(crate) fn with_doubts(self, shared: FxHashSet<DeclId>, apart: FxHashSet<DeclId>) -> Self {
        AnonIds { doubts: Some(Box::new(Doubts { shared, apart, ..Doubts::default() })), ..self }
    }

    /// This table, writing the qualifier of a dependent name in an
    /// expression (`X<T>::value`) as `g++` does: `sr` and the type, where
    /// clang writes the qualifier as spelled. For [`crate::unit_symbols`]
    /// only: the names kiln emits are clang's.
    #[must_use]
    pub(crate) fn with_gnu_qualifiers(self) -> Self {
        AnonIds { gnu_qualifiers: true, ..self }
    }

    /// Ends one name: whether the unit does not settle clang's, and whether
    /// clang's is known to differ.
    pub(crate) fn take_doubts(&mut self) -> (bool, bool) {
        self.doubts.as_deref_mut().map_or((false, false), |d| {
            (std::mem::take(&mut d.unsettled), std::mem::take(&mut d.diverges))
        })
    }

    /// Notes a braced constructor call, `T{a}`, in the signature of a member
    /// template of a specialization: clang 19 writes it as `T(a)` once the
    /// enclosing class is instantiated.
    fn note_braced_construction(&mut self, ast: &Ast, root: Option<DeclId>) {
        if self.doubts.is_none() || !self.compat19 {
            return;
        }
        let mut c = root;
        while let Some(x) = c {
            c = effective_ctx(ast, x);
            if c.is_some_and(|c| ast.decls.record(c).is_some() && ast.spec_info(c).is_some()) {
                return self.note_divergence();
            }
        }
    }

    fn note_divergence(&mut self) {
        if let Some(doubts) = &mut self.doubts {
            doubts.diverges = true;
        }
    }

    fn note_unsettled(&mut self) {
        if let Some(doubts) = &mut self.doubts {
            doubts.unsettled = true;
        }
    }

    /// Notes the conversion of an object to a parameter's type (`converted`):
    /// clang writes it only where that type is not known from the template.
    fn note_conversion(&mut self, converted: bool, context: ValueContext) {
        if converted && matches!(context, ValueContext::TypedArgument) {
            self.note_divergence();
        }
    }

    /// Notes what clang writes otherwise in the name of function `d`.
    fn note_function(&mut self, ast: &Ast, d: DeclId) {
        if self.doubts.is_none() {
            return;
        }
        let first = ast.first(d);
        // An explicit specialization written without a qualifier in the
        // namespace around the template's inline namespace: clang names it
        // where it is written.
        let block = |c: DeclId| {
            let mut c = Some(c);
            while let Some(x) = c
                && matches!(ast.decls.get(x).kind(), DeclKind::LinkageSpec | DeclKind::Export)
            {
                c = ast.decls.get(x).ctx();
            }
            c.map(|x| ast.first(x))
        };
        let explicit =
            ast.spec_info(first).is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization);
        let moved = explicit
            && ast.decls.record(effective_ctx(ast, first).unwrap_or(first)).is_none()
            && ast.redecls_of(first).any(|r| {
                ast.decl_qualifier(r).is_none()
                    && ast.decls.lexical_ctx(r).and_then(block)
                        != ast.decls.get(r).ctx().and_then(block)
            });
        // An explicit specialization of a constrained member function: clang
        // leaves the constraint out.
        let member = ast
            .member_spec_info(first)
            .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
            && has_trailing_requires(ast, first);
        // The constructor a class inherits from a constrained template: kiln
        // leaves the constraint out.
        let inherited = ast
            .decls
            .inherited_ctor(first)
            .and_then(|c| ast.spec_info(c))
            .is_some_and(|(_, s)| is_constrained_template(ast, s.template));
        if moved || member || inherited {
            self.note_divergence();
        }
    }

    /// Notes what makes clang's name of class or enumeration `d` depend on
    /// the order it names things in.
    fn note_tag(&mut self, ast: &Ast, d: DeclId) {
        let Some(doubts) = &mut self.doubts else { return };
        let first = ast.first(d);
        if !matches!(ast.decls.get(first).kind(), DeclKind::CXXRecord | DeclKind::Enum) {
            return;
        }
        // A tag defined outside the inline namespace that declares it is
        // named under it until its definition.
        let declared = ast.decls.get(first).ctx().map(|c| ast.first(c));
        let named = effective_ctx(ast, first).map(|c| ast.first(c));
        let moved = ast.closure_lambda(first).is_none() && declared != named;
        // While a local class of an instantiation is completed, its typedef
        // name is not known yet.
        let late = ast.decls.typedef_for_anon(first).is_some() && {
            let mut f = enclosing_function(ast, first);
            while let Some(g) = f
                && !fn_is_template_instantiation(ast, g)
            {
                f = enclosing_function(ast, g);
            }
            f.is_some()
        };
        doubts.unsettled |= moved || late || doubts.shared.contains(&first);
        doubts.diverges |= doubts.apart.contains(&first);
    }

    /// Notes a closure type numbered after one of another block of its
    /// namespace: clang counts them apart.
    fn note_closure(&mut self, ast: &Ast, d: DeclId, number: u32) {
        let Some(doubts) = &mut self.doubts else { return };
        doubts.diverges |= doubts.apart.contains(&ast.first(d));
        let block = |x: DeclId| ast.decls.get(x).ctx().filter(|_| is_file_context(ast, x));
        let Some(mine) = block(d).filter(|_| number > 1) else { return };
        let ns = |mut c: DeclId| {
            while matches!(ast.decls.get(c).kind(), DeclKind::LinkageSpec | DeclKind::Export)
                && let Some(p) = ast.decls.get(c).ctx()
            {
                c = p;
            }
            ast.first(c)
        };
        doubts.diverges |= ast.decls.ids().any(|x| {
            ast.closure_lambda(x).is_some_and(|l| {
                let m = &ast.exprs.lambdas.get(l).mangling;
                m.context.is_none() && (1..number).contains(&m.number)
            }) && block(x).is_some_and(|c| c != mine && ns(c) == ns(mine))
        });
    }

    /// Collect declaration visits until each call to [`Self::take_name_trace`].
    pub fn enable_name_trace(&mut self) {
        self.trace = Some(Box::default());
    }

    /// Finish one symbol and start an empty trace for the next symbol.
    pub fn take_name_trace(&mut self) -> Option<NameTrace> {
        self.trace.as_deref_mut().map(std::mem::take)
    }

    fn visit(&mut self, d: DeclId) {
        if let Some(trace) = &mut self.trace {
            trace.declarations.push((d, trace.position.unwrap_or_default()));
        }
    }

    fn unresolved(&mut self) {
        if let Some(trace) = &mut self.trace {
            trace.unresolved = true;
        }
    }

    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of first-use assignments so far, including per-function ones.
    pub fn numbers_taken(&self) -> usize {
        self.ids.len() + self.const_objects.len()
    }

    /// End one independent linkage-name query. Return whether the query
    /// needed synthetic first-mangle-order identities, which cannot be
    /// predicted outside emission order. Retain declaration-order caches.
    /// Never reset the shared table during object generation.
    pub fn take_order_dependent_ids(&mut self) -> bool {
        let used = !self.ids.is_empty() || !self.const_objects.is_empty();
        self.ids.clear();
        self.per_fn.clear();
        self.const_objects.clear();
        used
    }

    /// An empty table whose reflections mangle in form `mode`
    /// (spec/reflection.md §8.3).
    pub fn with_reflection_mangling(mode: ReflectionMangling) -> Self {
        AnonIds { refl_mode: mode, ..Self::default() }
    }

    /// This table, mangling as clang `compat` (`-fclang-compat=`) does
    /// where the versions differ (spec/abi.md §"Member-like constrained
    /// friends").
    #[must_use]
    pub fn with_clang_compat(self, compat: u32) -> Self {
        AnonIds { compat19: compat < 20, ..self }
    }

    /// This table, mangling every name WITHOUT its abi tags (own,
    /// implicit, or from an enclosing class or namespace), and a
    /// global-scope variable that is mangled only for its tags under its
    /// plain name. For the definition hash (spec/abi.md §"Definition
    /// hash"): a tag is not part of an entity's identity there. Never
    /// for emitted symbols.
    #[must_use]
    pub fn without_abi_tags(self) -> Self {
        AnonIds { untagged: true, ..self }
    }

    /// Whether this table mangles without abi tags.
    pub fn is_untagged(&self) -> bool {
        self.untagged
    }

    /// The reflection mangling form of this table.
    pub fn reflection_mangling(&self) -> ReflectionMangling {
        self.refl_mode
    }

    /// How many reflection literals (`L <info> <reflection> E`) the
    /// symbols mangled with this table contain (spec/reflection.md §8.3),
    /// nested ones included.
    pub fn reflection_literals(&self) -> u64 {
        self.refl_literals
    }

    /// The expressions of requires-clauses mangled with this table that
    /// have no encoding (each the innermost unsupported subexpression),
    /// drained: each is a hard error (clang's "cannot yet mangle
    /// expression type", spec/abi.md §8.15).
    pub fn take_unmangleable(&mut self) -> Vec<ExprId> {
        std::mem::take(&mut self.unmangleable)
    }

    /// The members of member pointer template arguments mangled with this
    /// table whose base conversion path had a class without a layout,
    /// drained: each is an internal error, the symbol's `this` adjustment
    /// being unknown (spec/abi.md §8.15, WP-3903).
    pub fn take_unlaid_member_pointers(&mut self) -> Vec<DeclId> {
        std::mem::take(&mut self.unlaid_mptrs)
    }

    /// The TU-local synthetic id of an unmangleable or over-cap frozen
    /// constant object `c`, assigning the next dense index on first use so
    /// distinct objects never collide within a TU while repeated references
    /// to the same object get the same name (WP-4293).
    fn const_object_id(&mut self, c: ConstValueId) -> u32 {
        if let Some(&n) = self.const_objects.get(&c) {
            return n;
        }
        let n = u32::try_from(self.const_objects.len()).unwrap_or(u32::MAX);
        self.const_objects.insert(c, n);
        n
    }

    /// This table with the ids `settled` fixed beforehand: naming one of
    /// them is not order-dependent ([`Self::take_order_dependent_ids`]).
    #[must_use]
    pub(crate) fn with_settled_ids(self, settled: FxHashMap<DeclId, u32>) -> Self {
        AnonIds { settled, ..self }
    }

    /// The id of class `d` (first declaration), assigning the next one
    /// (of function `func`'s counter, if any) on first use.
    fn id(&mut self, d: DeclId, func: Option<DeclId>) -> u32 {
        if let Some(&n) = self.settled.get(&d).or_else(|| self.ids.get(&d)) {
            return n;
        }
        let n = match func {
            Some(f) => {
                let c = self.per_fn.entry(f).or_insert(0);
                *c += 1;
                *c - 1
            }
            None => u32::try_from(self.ids.len()).unwrap_or(u32::MAX),
        };
        self.ids.insert(d, n);
        n
    }

    /// The discriminator index of named local tag `d` (first
    /// declaration): how many tags of the same name its function declares
    /// before it (clang's mangling number less one,
    /// `ItaniumNumberingContext::getManglingNumber(const TagDecl *)`; the
    /// declaration order of an instantiated function follows its
    /// pattern's). One pass over the declarations builds the table.
    fn local_tag(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let table = self.local_tags.get_or_insert_with(|| {
            let mut counts: FxHashMap<(DeclId, kiln_source::symbol::Symbol), u32> =
                FxHashMap::default();
            let mut t = FxHashMap::default();
            for x in ast.decls.ids() {
                if let Some((f, s)) = local_tag_key(ast, x) {
                    let c = counts.entry((f, s)).or_insert(0);
                    t.insert(x, *c);
                    *c += 1;
                }
            }
            t
        });
        table.get(&d).copied().unwrap_or(0)
    }

    /// The `<unnamed-type-name>` discriminator index of unnamed class or
    /// enumeration `d` (first declaration): how many unnamed tags without
    /// a typedef name for linkage (anonymous unions and structs included,
    /// closure types not) its class or function declares before it, in
    /// any nested block (clang's mangling number less one,
    /// `ItaniumNumberingContext::getManglingNumber(const TagDecl *)`
    /// keyed by the null identifier; `Sema::handleTagNumbering`). An
    /// instantiated class declares its members in its pattern's order.
    fn unnamed_tag(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let table = self.unnamed_tags.get_or_insert_with(|| {
            let mut counts: FxHashMap<DeclId, u32> = FxHashMap::default();
            let mut t = FxHashMap::default();
            for x in ast.decls.ids() {
                if let Some(c) = unnamed_tag_ctx(ast, x) {
                    let c = counts.entry(c).or_insert(0);
                    t.insert(x, *c);
                    *c += 1;
                }
            }
            t
        });
        table.get(&ast.first(d)).copied().unwrap_or(0)
    }
}

/// The class or function an unnamed class or enumeration is numbered under
/// (`<unnamed-type-name>` / local discriminator); `None` for other
/// declarations, redeclarations, closure types, typedef-named class members,
/// and plain unnamed tags inside non-externally-visible functions (which use
/// `$_N` without advancing the function's unnamed-tag counter).
fn unnamed_tag_ctx(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let n = ast.decls.get(d);
    if !matches!(n.kind(), DeclKind::CXXRecord | DeclKind::Enum) || ast.first(d) != d {
        return None;
    }
    let c = n.ctx()?;
    let ck = ast.decls.get(c).kind();
    if !(is_function_kind(ck) || is_record_kind(ck)) {
        return None;
    }
    if !matches!(ast.names.view(n.name()), DeclNameView::Empty) {
        return None;
    }
    if ast.closure_lambda(d).is_some()
        || (is_record_kind(ck) && ast.decls.typedef_for_anon(d).is_some())
        || (is_function_kind(ck)
            && ast.decls.typedef_for_anon(d).is_none()
            && !tag_externally_visible(ast, d))
    {
        return None;
    }
    Some(c)
}

/// The (function, name) a named class or enumeration declared directly
/// in a function is numbered under; `None` for other declarations,
/// redeclarations, closure types and unnamed tags.
fn local_tag_key(ast: &Ast, d: DeclId) -> Option<(DeclId, kiln_source::symbol::Symbol)> {
    let n = ast.decls.get(d);
    if !matches!(n.kind(), DeclKind::CXXRecord | DeclKind::Enum) || ast.first(d) != d {
        return None;
    }
    let f = n.ctx().filter(|&c| is_function_kind(ast.decls.get(c).kind()))?;
    let DeclNameView::Identifier(s) = ast.names.view(n.name()) else {
        return None;
    };
    if ast.closure_lambda(d).is_some() {
        return None;
    }
    Some((f, s))
}

/// The semantic context of `d` as the mangler sees it (clang
/// `getEffectiveDeclContext`): a closure type created in a default
/// argument belongs to the parameter's function, a namespace definition
/// that extends a namespace of the enclosing namespace's inline
/// namespace set ([namespace.def.general]/3) mangles under the
/// namespace it is written in, its lexical context, as clang does
/// (`namespace A { inline namespace I { namespace R {} } namespace R {
/// int y; } }` gives `_ZN1A1R1yE`; spec/sema.md §4.6), a non-template
/// tag (`struct`/`union`/`enum`) with a definition mangles under its
/// definition's semantic context (clang `TagType::getDecl()` returns
/// the definition, so `namespace L { inline namespace v1 { struct C; } }
/// struct L::C {};` mangles types, vtables, RTTI and thunks under `L`;
/// WP-4292), and a block-scope `extern` declaration belongs to its
/// namespace ([`local_extern_ns`]).
pub(crate) fn effective_ctx(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if let Some(ns) = local_extern_ns(ast, d) {
        return Some(ns);
    }
    if ast.decls.get(d).kind() == DeclKind::Namespace
        && let Some(lex) = ast.decls.lexical_ctx(d)
    {
        return Some(lex);
    }
    if let Some(p) = closure_param_ctx(ast, d) {
        return ast.decls.get(p).ctx();
    }
    if let Some(f) = closure_signature_fn(ast, d) {
        return Some(f);
    }
    if let Some(c) = constrained_friend_class(ast, d) {
        return Some(c);
    }
    // For a non-template tag, resolve through `ast.definition(d)` to pick up an
    // out-of-line definition's semantic context. Note that `ast.definition(d)`
    // returns `Some(d)` when `d` has no redeclaration group (reducing to `d`'s
    // own context) and `None` when a redeclaration group has no definition.
    if matches!(ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum)
        && ast.described_template(d).is_none()
        && ast.spec_info(d).is_none()
        && let Some(def) = ast.definition(d)
    {
        return ast.decls.get(def).ctx();
    }
    ast.decls.get(d).ctx()
}

/// The class of a member-like constrained friend ([temp.friend]/9,
/// clang `isMemberLikeConstrainedFriend`): a non-template friend
/// function with a requires-clause mangles in its class's scope, its
/// name prefixed by `F` (`_ZN1XIiEF2frES0_Q1CIT_E`).
pub(crate) fn constrained_friend_class(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if !is_function_kind(ast.decls.get(d).kind()) || !ast.templates.trailing_requires.contains(d) {
        return None;
    }
    let lex = ast.decls.lexical_ctx(d)?;
    (is_record_kind(ast.decls.get(lex).kind()) && ast.decls.get(d).ctx() != Some(lex))
        .then_some(lex)
}

/// True if `d` is a closure type whose context is a class inside a
/// function (a local class, or the closure type of a lambda in the
/// function): clang (from its 19 ABI on; `-fclang-abi-compat=18` keeps the
/// <local-name>) mangles it as a <nested-name> whose prefix holds the
/// function as a plain <unqualified-name> (`_Z2tkIN1r1LUlvE_EEiv`; a
/// generic lambda's default template argument, `N2ilUlTnDavE_UlvE_E`).
fn in_local_class_closure(ast: &Ast, d: DeclId) -> bool {
    ast.closure_lambda(d).is_some()
        && effective_ctx(ast, d).is_some_and(|c| !is_function_kind(ast.decls.get(c).kind()))
}

/// Whether `d` is the function a lambda without captures converts to a
/// pointer to: clang names it `__invoke`, g++ `_FUN`.
pub(crate) fn is_closure_invoker(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).kind() == DeclKind::CXXMethod
        && ast.decls.get(d).ctx().is_some_and(|r| {
            ast.closure_lambda(r).is_some()
                && ast.closure_invoker(r).is_some_and(|i| ast.first(i) == ast.first(d))
        })
}

/// The parameter whose default argument created closure type `d`.
fn closure_param_ctx(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let l = ast.closure_lambda(d)?;
    let c = ast.exprs.lambdas.get(l).mangling.context?;
    (ast.decls.get(c).kind() == DeclKind::ParmVar).then_some(c)
}

/// The function template pattern in whose specialization's signature
/// closure type `d` was created (its context declaration is the function;
/// clang creates it with the templated declaration as its context,
/// spec/sema-lambda.md §3.5): it mangles as that function's local entity
/// (`_ZZ3retT_ENKUlvE_clEv`; WP-1077).
fn closure_signature_fn(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let l = ast.closure_lambda(d)?;
    let c = ast.exprs.lambdas.get(l).mangling.context?;
    is_function_kind(ast.decls.get(c).kind()).then_some(c)
}

/// True if `$_N` class `d` (semantic parent `parent`, not a function) is
/// one of the forms whose `type_info` GCC 16.1 marks unit-local and that
/// no other unit can name (WP-1679): an unnamed class (not an
/// enumeration) declared at namespace scope, or a closure type created by
/// the initializer of a namespace-scope variable with internal linkage
/// (`static`, `const`, or in an unnamed namespace) whose type it is. That
/// variable is declared before the closure; a later variable of the
/// closure type (`static auto c = l;`) is a copy, not its creator.
fn anon_marker_provable(ast: &Ast, d: DeclId, parent: Option<DeclId>) -> bool {
    let Some(ns) = parent else { return false };
    if !matches!(ast.decls.get(ns).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
        return false;
    }
    let first = ast.first(d);
    if ast.closure_lambda(first).is_none() {
        return ast.decls.get(first).kind() == DeclKind::CXXRecord;
    }
    let ctx = ast.decls.get(first).ctx();
    ctx.is_some_and(|c| {
        ast.members(c).any(|v| {
            v < first
                && ast.decls.get(v).kind() == DeclKind::Var
                && ast.decls.get(v).ty().and_then(|t| ast.types.as_record(t)) == Some(first)
                && has_internal_linkage(ast, v)
        })
    })
}

/// True if `r` is a closure type without a mangling number: it has no
/// linkage, and its members are internal.
fn is_unnumbered_closure(ast: &Ast, r: DeclId) -> bool {
    ast.closure_lambda(r).is_some_and(|l| ast.exprs.lambdas.get(l).mangling.number == 0)
}

/// A substitution candidate ([abi:mangling.compression]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sub {
    /// Lvalue reference introduced by the cast selecting a repeated base
    /// in GCC's frozen subobject expression. The referent includes its cv.
    FrozenBaseRef(QualType),
    /// A namespace, class or enumeration (also as a type).
    Decl(DeclId),
    /// A template (as a template prefix or template template argument).
    Template(DeclId),
    /// A (canonical, possibly qualified) type.
    Type(QualType),
    /// A canonical identifier nested-name-specifier (`T::type::`).
    Nns(kiln_ast::ids::NnsId),
    /// A dependent template name `nns::template name` (canonical `nns`).
    DepTemplate(kiln_ast::ids::NnsId, kiln_source::symbol::Symbol),
    /// A template template parameter `(depth, index)`, as a template
    /// argument or as the template of a dependent specialization.
    TemplateParm(u32, u32),
    /// A <module-name> prefix (`W1AW1B`), by index into
    /// `Mangler::modnames`.
    Module(u32),
    /// The injected-class-name of a class template pattern in Clang 19 mode.
    Injected(DeclId),
    /// A canonical `ConstantArray` type (`dims`, innermost element `QualType`),
    /// by index into `Mangler::const_arrays`, so `int[2]` and cv-stripped
    /// `const int[2]` share substitution entries (WP-4356).
    ConstArray(u32),
    /// A clang-dependent type or prefix inherited across a class with a
    /// dependent base (`typename D::NT`, `D::Nested::`, WP-4384), by index
    /// into `Mangler::dep_base_subs`.
    DepBase(u32),
    /// A non-canonical instantiation-dependent (non-dependent) type entry:
    /// occupies a substitution index without matching any later lookup
    /// (clang `mangleType` skips canonicalization for such types, WP-4211).
    Opaque,
}

/// The constructor or destructor variant of a symbol ([abi:mangling]
/// <ctor-dtor-name>).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Structor {
    /// `C1` / `D1`: the complete-object constructor or destructor.
    Complete,
    /// `C2` / `D2`: the base-object constructor or destructor.
    Base,
    /// `D0`: the deleting destructor.
    Deleting,
}

/// The innermost enclosing namespace (or the translation unit) of a
/// block-scope function or `extern` variable declaration, which names
/// the namespace-scope entity ([basic.link]/6; clang
/// `mangleNameWithAbiTags` walks a local container out to its namespace
/// for an entity with linkage): `void f() { extern void g(int); }`
/// declares `_Z1gi`, not `_ZZ1fvE1gi`, also in an instantiation of a
/// function template.
pub fn local_extern_ns(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let n = ast.decls.get(d);
    let extern_var = match n.kind() {
        DeclKind::Function => false,
        DeclKind::Var => true,
        _ => return None,
    };
    let c = n.ctx()?;
    if !is_function_kind(ast.decls.get(c).kind()) {
        return None;
    }
    if extern_var && ast.decls.var(d).is_none_or(|v| v.spec.storage() != VarStorage::Extern) {
        return None;
    }
    let mut c = Some(c);
    for _ in 0..10_000 {
        let ctx = c?;
        if matches!(ast.decls.get(ctx).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return Some(ctx);
        }
        c = ast.decls.get(ctx).ctx();
    }
    None
}

/// True if the function or variable `d` has C language linkage
/// ([dcl.link]/4-6): [`Ast::is_extern_c`], which owns the rule (spec/ast.md
/// §4.5). An entity with internal linkage (`extern "C" { static int x;
/// }`, a `const` variable in a braced specification) or a local variable
/// has none, and is mangled (`_ZL1x`).
pub fn is_extern_c(ast: &Ast, d: DeclId) -> bool {
    ast.is_extern_c(d)
}

/// True if `d` is lexically inside an `extern "C"` linkage
/// specification, the innermost one deciding ([`Ast::in_extern_c_context`]).
pub fn in_extern_c_context(ast: &Ast, d: DeclId) -> bool {
    ast.in_extern_c_context(d)
}

fn is_record_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

pub(crate) fn is_function_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
    )
}

/// True if `ns` is an unnamed namespace.
fn is_anon_ns(ast: &Ast, ns: DeclId) -> bool {
    ast.is_anonymous_namespace(ns)
}

/// True if some enclosing namespace of `d` is unnamed.
#[must_use]
pub fn in_anon_ns(ast: &Ast, d: DeclId) -> bool {
    ast.in_anonymous_namespace(d)
}

/// True if the namespace-scope function or variable `d` has internal
/// linkage by its own declaration ([basic.link]/3; [`Ast::internal_by_storage`]).
fn internal_by_storage(ast: &Ast, d: DeclId) -> bool {
    ast.internal_by_storage(d)
}

/// True if `d` is emitted with internal linkage: it has internal linkage
/// ([`has_internal_linkage`]) or is unique-external (clang
/// `getLVForNamespaceScopeDecl`, `getLVForClassMember`: a variable whose
/// type, or a function whose type as written, has no linkage or internal
/// linkage, or a specialization whose template arguments do, [basic.link]/8;
/// such an entity keeps its unmangled or `_Z` name).
pub fn is_internal_symbol(ast: &Ast, d: DeclId) -> bool {
    Vis::new(ast).is_internal_symbol(d)
}

/// O(1) check whether template `t`'s own declaration/pattern has internal
/// linkage at namespace scope (`static` or `[[clang::internal_linkage]]`,
/// excluding `const` variable templates per CWG 2387). Enclosing unnamed
/// namespaces and internal classes are checked separately by
/// [`has_internal_linkage`].
pub(super) fn template_pattern_is_internal(ast: &Ast, t: DeclId) -> bool {
    let t = ast.first(t);
    if ast.has_internal_linkage_attr(t) {
        return true;
    }
    let Some(p) = ast.template_info(t).and_then(|i| i.pattern) else {
        return false;
    };
    let p = ast.first(p);
    if ast.has_internal_linkage_attr(p) {
        return true;
    }
    if !is_file_context(ast, p) {
        return false;
    }
    match ast.decls.get(p).kind() {
        k if is_function_kind(k) => {
            ast.decls.function(p).is_some_and(|f| f.spec.storage() == FnStorage::Static)
        }
        DeclKind::Var => ast.decls.var(p).is_some_and(|v| v.spec.storage() == VarStorage::Static),
        _ => false,
    }
}

/// O(1) check whether variable template specialization pattern `from` carries
/// `[[clang::internal_linkage]]`.
fn var_spec_pattern_has_internal_attr(ast: &Ast, from: DeclId) -> bool {
    let f = ast.first(from);
    ast.has_internal_linkage_attr(f)
        || ast
            .template_info(f)
            .and_then(|i| i.pattern)
            .is_some_and(|p| ast.has_internal_linkage_attr(ast.first(p)))
}

/// Whether frozen constant object `c` (`PtrBase::Const`, e.g. P3491R3
/// `define_static_array` or `define_static_string`)
/// is externally visible: it is structurally mangleable and its type and
/// embedded values are externally visible (matching `Vis::param_object`,
/// WP-4293).
pub fn const_object_externally_visible(ast: &Ast, c: ConstValueId) -> bool {
    let mut v = Vis::new(ast);
    v.const_object_is_mangleable(c) && v.ty(ast.consts.ty(c)) && v.value(c)
}

/// Cap on the expanded `PtrBase::Const` / relocation tree size when
/// structurally mangling a frozen constant object as `_ZTA <value>`. A shared
/// DAG of nested `reflect_constant_array` pointers (`a_k = {p_{k-1}, p_{k-1}}`,
/// WP-4286) has exponentially many expanded leaves (`2^k`) because `_ZTA`
/// entities are not substitution candidates in Itanium mangling; capping the
/// expanded node count keeps `const_object_is_mangleable`,
/// `mangle_const_object`, and `pointer_value` bounded and linear in the DAG
/// size while allowing flat scalar arrays of arbitrary length (zero relocations
/// => 1 node).
const MAX_CONST_OBJECT_MANGLE_NODES: usize = 4096;

#[derive(Clone, Copy)]
enum ConstMangleMemo {
    InProgress,
    Done(Option<usize>),
}

/// Iterative, depth-independent expanded relocation-tree node count for frozen
/// constant object `root`: `Some(n)` when acyclic, all leaf bases are
/// mangleable, and `n <= MAX_CONST_OBJECT_MANGLE_NODES`; `None` otherwise.
/// Because the result depends only on the subgraph reachable from each node
/// (never on traversal depth), sharing `memo` across roots in [`Vis`] always
/// agrees with a fresh walk in [`const_object_is_mangleable`].
fn const_object_mangle_nodes(
    ast: &Ast,
    root: ConstValueId,
    memo: &mut FxHashMap<ConstValueId, ConstMangleMemo>,
) -> Option<usize> {
    struct Frame {
        val: ConstValueId,
        children: Vec<ConstValueId>,
        next: usize,
        total: usize,
    }
    let push_or_resolve = |v: ConstValueId,
                           memo: &mut FxHashMap<ConstValueId, ConstMangleMemo>,
                           stack: &mut Vec<Frame>|
     -> Option<Option<usize>> {
        if let Some(st) = memo.get(&v) {
            return Some(match *st {
                ConstMangleMemo::InProgress => None,
                ConstMangleMemo::Done(r) => r,
            });
        }
        match ast.consts.get(v) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(_) | PtrBase::Function(_) | PtrBase::TypeInfo(_) => {
                    memo.insert(v, ConstMangleMemo::Done(Some(1)));
                    Some(Some(1))
                }
                PtrBase::Temporary(t) => {
                    let r = ast.holding_object(t).is_some().then_some(1);
                    memo.insert(v, ConstMangleMemo::Done(r));
                    Some(r)
                }
                PtrBase::Const(inner) => {
                    memo.insert(v, ConstMangleMemo::InProgress);
                    stack.push(Frame { val: v, children: vec![inner], next: 0, total: 1 });
                    None
                }
                PtrBase::StringLit { .. }
                | PtrBase::Label { .. }
                | PtrBase::LabelDiff { .. }
                | PtrBase::Absolute => {
                    memo.insert(v, ConstMangleMemo::Done(None));
                    Some(None)
                }
            },
            ConstValue::Aggregate(img) if img.relocs.is_empty() => {
                memo.insert(v, ConstMangleMemo::Done(Some(1)));
                Some(Some(1))
            }
            ConstValue::Aggregate(img) => {
                memo.insert(v, ConstMangleMemo::InProgress);
                let children = img.relocs.iter().map(|r| r.value).collect();
                stack.push(Frame { val: v, children, next: 0, total: 1 });
                None
            }
            ConstValue::Scalar(_) => {
                memo.insert(v, ConstMangleMemo::Done(Some(1)));
                Some(Some(1))
            }
        }
    };
    let mut stack = Vec::new();
    if let Some(done) = push_or_resolve(root, memo, &mut stack) {
        return done;
    }
    let mut last_result = None;
    while let Some(top) = stack.last_mut() {
        if top.next < top.children.len() {
            let child = top.children[top.next];
            top.next += 1;
            if let Some(child_res) = push_or_resolve(child, memo, &mut stack) {
                let Some(frame) = stack.last_mut() else { break };
                match child_res {
                    Some(n) if frame.total.saturating_add(n) <= MAX_CONST_OBJECT_MANGLE_NODES => {
                        frame.total += n;
                    }
                    _ => {
                        while let Some(f) = stack.pop() {
                            memo.insert(f.val, ConstMangleMemo::Done(None));
                        }
                        last_result = None;
                        break;
                    }
                }
            }
        } else {
            let Some(frame) = stack.pop() else { break };
            let res = Some(frame.total);
            memo.insert(frame.val, ConstMangleMemo::Done(res));
            last_result = res;
            if let Some(parent) = stack.last_mut() {
                if parent.total.saturating_add(frame.total) <= MAX_CONST_OBJECT_MANGLE_NODES {
                    parent.total += frame.total;
                } else {
                    while let Some(p) = stack.pop() {
                        memo.insert(p.val, ConstMangleMemo::Done(None));
                    }
                    last_result = None;
                    break;
                }
            }
        }
    }
    last_result
}

/// Whether frozen constant object `c` (`PtrBase::Const`) can be mangled as an
/// Itanium `_ZTA` template parameter object: every embedded pointer has a
/// mangleable base (`Decl`, `Function`, `TypeInfo`, holding `Temporary`, or
/// recursively mangleable `Const`) and the expanded relocation tree stays
/// within [`MAX_CONST_OBJECT_MANGLE_NODES`]. Returns `false` for
/// compiler-internal constant objects whose relocations contain
/// non-template-argument pointers such as string literals (e.g.
/// `__builtin_source_location()`'s `__impl` struct, which lowers to a private
/// `.constant` global, WP-4293) or exponentially-expanding constant DAGs.
pub fn const_object_is_mangleable(ast: &Ast, c: ConstValueId) -> bool {
    let mut memo = FxHashMap::default();
    const_object_mangle_nodes(ast, c, &mut memo).is_some()
}
/// clang `Type::getLinkage` is externally visible, for the types kiln
/// distinguishes: a type built from a class or enumeration without linkage
/// (an unnamed one without a typedef name for linkage, a local one outside
/// an inline function, one in an unnamed namespace, a closure type
/// without a mangling number, or a class template specialization with
/// such a template argument) has none.
pub fn type_externally_visible(ast: &Ast, q: QualType) -> bool {
    Vis::new(ast).ty(q)
}

/// [basic.link]/15 "a type is said to have linkage" with external
/// linkage, the type test of clang `isExternalWithNoLinkageType`
/// (`err_undefined_internal_type`, [basic.link]/8): as
/// [`type_externally_visible`], except that a class template
/// specialization has linkage whatever its template arguments (its
/// template's, and its enclosing class's or function's, still count), and
/// so does a member of one. `W<Local>` has linkage, `Local` none.
pub fn type_has_external_linkage(ast: &Ast, q: QualType) -> bool {
    Vis { spec_has_linkage: true, ..Vis::new(ast) }.ty(q)
}

pub(crate) fn tag_externally_visible(ast: &Ast, first: DeclId) -> bool {
    Vis::new(ast).tag(first)
}

/// Cycle-safe memoization cell for [`Vis`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum VisMemo {
    InProgress,
    Done(bool),
}

/// One linkage query over declarations, types, template argument lists,
/// constant values, or reflections. Each type, tag, declaration, constant
/// value, and reflection is visited at most once per query, avoiding
/// exponential walks on shared template-argument DAGs (`A9 = F<A8, A8, …>`,
/// WP-1076), deeply nested local classes (`C1::f -> C2::f -> … -> Ck::f`,
/// WP-4244), and shared constant-relocation / template-parameter-object DAGs
/// (WP-4286).
pub(super) struct Vis<'a> {
    pub(super) ast: &'a Ast,
    memo: FxHashMap<QualType, VisMemo>,
    tag_memo: FxHashMap<DeclId, VisMemo>,
    decl_internal: FxHashMap<DeclId, VisMemo>,
    sym_internal: FxHashMap<DeclId, VisMemo>,
    value_memo: FxHashMap<ConstValueId, VisMemo>,
    refl_memo: FxHashMap<ReflectionId, VisMemo>,
    mangle_memo: FxHashMap<ConstValueId, ConstMangleMemo>,
    /// A class template specialization's template arguments are not
    /// consulted ([`type_has_external_linkage`]).
    spec_has_linkage: bool,
    saw_cycle: bool,
    /// Lazily-created non-spec `Vis` shared across `spec_has_linkage`
    /// delegations (`is_internal_symbol`, `has_internal_linkage`,
    /// `reflection`; WP-4354). Because the inner `Vis` has
    /// `spec_has_linkage == false`, it never calls back into the outer `Vis`
    /// and retains only completed `VisMemo::Done` entries between delegations
    /// (cycle-tainted `InProgress` entries are removed on unwind, and
    /// `inner.saw_cycle` is reset at each entry).
    inner: Option<Box<Vis<'a>>>,
    #[cfg(test)]
    value_visits: usize,
}

impl<'a> Vis<'a> {
    fn new(ast: &'a Ast) -> Self {
        Vis {
            ast,
            memo: FxHashMap::default(),
            tag_memo: FxHashMap::default(),
            decl_internal: FxHashMap::default(),
            sym_internal: FxHashMap::default(),
            value_memo: FxHashMap::default(),
            refl_memo: FxHashMap::default(),
            mangle_memo: FxHashMap::default(),
            spec_has_linkage: false,
            saw_cycle: false,
            inner: None,
            #[cfg(test)]
            value_visits: 0,
        }
    }

    fn inner_non_spec(&mut self) -> &mut Vis<'a> {
        let ast = self.ast;
        let inner = self.inner.get_or_insert_with(|| Box::new(Vis::new(ast)));
        debug_assert!(!inner.spec_has_linkage);
        inner.saw_cycle = false;
        inner
    }

    pub(super) fn is_internal_symbol(&mut self, d: DeclId) -> bool {
        if self.spec_has_linkage {
            return self.inner_non_spec().is_internal_symbol(d);
        }
        let first = self.ast.first(d);
        match self.sym_internal.get(&first).copied() {
            Some(VisMemo::Done(r)) => return r,
            Some(VisMemo::InProgress) => {
                self.saw_cycle = true;
                return false;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.sym_internal.insert(first, VisMemo::InProgress);
        let r = self.has_internal_linkage(first) || self.is_unique_external(first);
        if self.saw_cycle {
            self.sym_internal.remove(&first);
        } else {
            self.sym_internal.insert(first, VisMemo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    pub(super) fn has_internal_linkage(&mut self, d: DeclId) -> bool {
        if self.spec_has_linkage {
            return self.inner_non_spec().has_internal_linkage(d);
        }
        let first = self.ast.first(d);
        match self.decl_internal.get(&first).copied() {
            Some(VisMemo::Done(r)) => return r,
            Some(VisMemo::InProgress) => {
                self.saw_cycle = true;
                return false;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.decl_internal.insert(first, VisMemo::InProgress);
        let r = self.compute_has_internal_linkage(first);
        if self.saw_cycle {
            self.decl_internal.remove(&first);
        } else {
            self.decl_internal.insert(first, VisMemo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_has_internal_linkage(&mut self, first: DeclId) -> bool {
        let ast = self.ast;
        if internal_by_storage(ast, first) || ast.has_internal_linkage_attr(first) {
            return true;
        }
        if in_anon_ns(ast, first) && !ast.extern_c_escapes_unnamed_namespace(first) {
            // A function or variable of an unnamed namespace (a block-scope
            // `extern` one included) first declared in an `extern "C"` context
            // keeps external linkage (clang `getLVForNamespaceScopeDecl`,
            // `getLVForLocalDecl`; `Ast::linkage` gives the same answer).
            return true;
        }
        if let Some(ctx) = effective_ctx(ast, first) {
            // A local entity has no linkage unless its function is inline or a
            // template instantiation (then it takes the function's); a member
            // of a class takes its enclosing class's visibility (`self.tag`
            // already walks the full enclosing class/function/namespace chain,
            // avoiding exponential re-walks on nested local classes; WP-4244).
            let k = ast.decls.get(ctx).kind();
            if is_function_kind(k) {
                !fn_shares_local_linkage(ast, ctx) || self.is_internal_symbol(ctx)
            } else if is_record_kind(k) {
                !self.tag(ast.first(ctx))
            } else {
                false
            }
        } else {
            false
        }
    }

    fn is_unique_external(&mut self, first: DeclId) -> bool {
        let ast = self.ast;
        if is_extern_c(ast, first) {
            return false;
        }
        // A member of a class without linkage already has internal linkage
        // (`has_internal_linkage`); one of an externally visible class is
        // checked like a namespace-scope entity (clang `getLVForClassMember`).
        let member =
            ast.decls.get(first).ctx().is_some_and(|c| is_record_kind(ast.decls.get(c).kind()));
        if !member && !is_file_context(ast, first) && !ast.is_block_scope_extern(first) {
            return false;
        }
        let n = ast.decls.get(first);
        let own = match n.kind() {
            DeclKind::TemplateParamObject => return !self.param_object(first),
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                n.ty().is_some_and(|t| !self.ty(t))
            }
            k if is_function_kind(k) => n.ty().is_some_and(|t| !self.fn_type(first, t)),
            _ => return false,
        };
        // The template and template arguments of a function or variable template
        // specialization (clang `mergeTemplateLV`); a member of a class
        // template specialization takes its class's (`tag`, already checked by
        // `has_internal_linkage`).
        own || ast.spec_info(first).is_some_and(|(_, s)| {
            let tmpl_internal =
                if matches!(n.kind(), DeclKind::Var | DeclKind::VarTemplateSpecialization) {
                    // Explicit specializations of a `static` / `internal_linkage`
                    // variable template keep external linkage (clang
                    // `getLVForNamespaceScopeDecl`); instantiations copy `static` from
                    // their matched pattern (`s.from`), so only `internal_linkage` on
                    // `s.from` needs checking here.
                    s.kind != SpecKind::ExplicitSpecialization
                        && var_spec_pattern_has_internal_attr(ast, s.from)
                } else {
                    template_pattern_is_internal(ast, s.template)
                };
            tmpl_internal || !self.args(s.args)
        })
    }

    /// clang's linkage of function `f`'s type as written: its parameter
    /// types and, unless deduced from a placeholder, its return type.
    fn fn_type(&mut self, f: DeclId, ty: QualType) -> bool {
        let ast = self.ast;
        let TypeView::Function(p) = ast.types.canonical_view(ast.types.canonical(ty)) else {
            return true;
        };
        let deduced = ast
            .redecls_of(f)
            .any(|r| ast.decls.function(r).is_some_and(|x| x.spec.return_deduced()));
        (deduced || self.ty(p.ret())) && ast.types.params(&p).iter().all(|&x| self.ty(x))
    }

    /// clang's linkage of a template parameter object (`getLVForDecl` of a
    /// `TemplateParamObjectDecl`): that of its type merged with its value's.
    fn param_object(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.decls.get(d).ty().is_none_or(|t| self.ty(t))
            && ast.templates.param_object_value(d).is_none_or(|x| self.value(x))
    }

    pub(super) fn ty(&mut self, q: QualType) -> bool {
        let ast = self.ast;
        let t = ast.types.canonical(q);
        let view = ast.types.canonical_view(t);
        match view {
            TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => {
                return self.ty(p);
            }
            TypeView::ConstantArray(_) | TypeView::IncompleteArray(_) => {
                return ast.types.element(t).is_none_or(|e| self.ty(e));
            }
            TypeView::MemberPointer { .. }
            | TypeView::Function(_)
            | TypeView::Record(_)
            | TypeView::Enum(_) => {}
            _ => return true,
        }
        match self.memo.get(&t).copied() {
            Some(VisMemo::Done(r)) => return r,
            Some(VisMemo::InProgress) => {
                self.saw_cycle = true;
                return true;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.memo.insert(t, VisMemo::InProgress);
        let r = match view {
            TypeView::MemberPointer { pointee, class } => {
                self.ty(pointee) && self.ty(QualType::unqual(class))
            }
            TypeView::Function(p) => {
                self.ty(p.ret()) && ast.types.params(&p).iter().all(|&x| self.ty(x))
            }
            TypeView::Record(d) | TypeView::Enum(d) => self.tag(ast.first(d)),
            _ => true,
        };
        if self.saw_cycle {
            self.memo.remove(&t);
        } else {
            self.memo.insert(t, VisMemo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    pub(super) fn args(&mut self, list: ArgListId) -> bool {
        let ast = self.ast;
        ast.types.args(list).iter().all(|a| match a.view() {
            ArgView::Type(q) => self.ty(q),
            ArgView::Value { ty, value } => self.ty(ty) && self.value(value),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                match ast.types.template_name_view(ast.types.canonical_template_name(n)) {
                    TemplateName::Template(t) => {
                        !self.has_internal_linkage(t) && !template_pattern_is_internal(ast, t)
                    }
                    _ => true,
                }
            }
            ArgView::Pack(l) => self.args(l),
            ArgView::Null | ArgView::Expr { .. } | ArgView::Profile(_) => true,
        })
    }

    /// clang `getLVForValue` is externally visible: a pointer or reference
    /// to, or a member pointer naming, an entity without external linkage is
    /// not, and an aggregate is not when any of its pointer-like subobjects
    /// is not — at any depth: members of members, array elements, base
    /// subobjects and a union's active member (the frozen image keeps them
    /// all as relocations, spec/ast.md "Constant values"). A pointer into a
    /// template parameter object takes the object's linkage (its type and
    /// value), one to a lifetime-extended temporary its extending
    /// declaration's, `&typeid(T)` the linkage of `T`; any other object
    /// without a declaration (a string literal, a frozen object) is internal,
    /// as clang's expression bases are.
    fn const_object_is_mangleable(&mut self, c: ConstValueId) -> bool {
        const_object_mangle_nodes(self.ast, c, &mut self.mangle_memo).is_some()
    }

    pub(super) fn value(&mut self, value: ConstValueId) -> bool {
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer {
                base:
                    PtrBase::StringLit { .. }
                    | PtrBase::Label { .. }
                    | PtrBase::LabelDiff { .. }
                    | PtrBase::Absolute,
                ..
            }) => return false,
            ConstValue::Scalar(
                Scalar::Int { .. }
                | Scalar::Bool { .. }
                | Scalar::Float { .. }
                | Scalar::Null { .. },
            ) => return true,
            _ => {}
        }
        match self.value_memo.get(&value).copied() {
            Some(VisMemo::Done(r)) => return r,
            Some(VisMemo::InProgress) => {
                self.saw_cycle = true;
                return true;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.value_memo.insert(value, VisMemo::InProgress);
        let r = self.compute_value(value);
        if self.saw_cycle {
            self.value_memo.remove(&value);
        } else {
            self.value_memo.insert(value, VisMemo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_value(&mut self, value: ConstValueId) -> bool {
        #[cfg(test)]
        {
            self.value_visits += 1;
        }
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(d) | PtrBase::Function(d) => !self.is_internal_symbol(d),
                PtrBase::Temporary(t) => ast
                    .decls
                    .lifetime_extended(t)
                    .is_none_or(|l| !self.is_internal_symbol(l.extending)),
                PtrBase::TypeInfo(t) => self.ty(t),
                // A frozen constant object (`reflect_constant_array` /
                // `reflect_constant_string`, P3491R3) mangles by its type and
                // value (`_ZTA <value>`) identically across TUs only when it is
                // structurally mangleable within `MAX_CONST_OBJECT_MANGLE_NODES`;
                // otherwise any specialization naming it stays internal (fails
                // closed, WP-4293).
                PtrBase::Const(c) => {
                    self.const_object_is_mangleable(c) && self.ty(ast.consts.ty(c)) && self.value(c)
                }
                PtrBase::StringLit { .. }
                | PtrBase::Label { .. }
                | PtrBase::LabelDiff { .. }
                | PtrBase::Absolute => false,
            },
            ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => {
                !self.is_internal_symbol(member)
            }
            // A reflection mangles as its reflectee (§8.3 of
            // spec/reflection.md) and has the reflectee's linkage.
            ConstValue::Scalar(Scalar::Reflection { id, .. }) => self.reflection(id),
            ConstValue::Scalar(_) => true,
            ConstValue::Aggregate(img) => img.relocs.iter().all(|r| self.value(r.value)),
        }
    }

    pub(super) fn reflection(&mut self, id: ReflectionId) -> bool {
        if self.spec_has_linkage {
            return self.inner_non_spec().reflection(id);
        }
        if id == ReflectionId::NULL {
            return true;
        }
        match self.refl_memo.get(&id).copied() {
            Some(VisMemo::Done(r)) => return r,
            Some(VisMemo::InProgress) => {
                self.saw_cycle = true;
                return true;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.refl_memo.insert(id, VisMemo::InProgress);
        let r = reflect::reflection_externally_visible_in(self, id);
        if self.saw_cycle {
            self.refl_memo.remove(&id);
        } else {
            self.refl_memo.insert(id, VisMemo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    pub(super) fn tag(&mut self, d: DeclId) -> bool {
        let d = self.ast.first(d);
        match self.tag_memo.get(&d).copied() {
            Some(VisMemo::Done(r)) => return r,
            Some(VisMemo::InProgress) => {
                self.saw_cycle = true;
                return true;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.tag_memo.insert(d, VisMemo::InProgress);
        let r = self.compute_tag(d);
        if self.saw_cycle {
            self.tag_memo.remove(&d);
        } else {
            self.tag_memo.insert(d, VisMemo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_tag(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        if let Some(l) = ast.closure_lambda(d) {
            if is_unnumbered_closure(ast, d) {
                return false;
            }
            // clang `getLVForClosureType`: a closure initializing a
            // variable (a `static` variable template's specialization) is
            // externally visible only if that variable is. The variable's
            // own type is the closure, so only its declared linkage is
            // consulted (`IgnoreVarTypeLinkage`).
            // A specialization's template arguments count too
            // (`mergeTemplateLV`): `vt<(anonymous)::X>`'s closure is
            // internal ([basic.link]/15; WP-3942).
            if let Some(c) = ast.exprs.lambdas.get(l).mangling.context
                && matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::Var | DeclKind::VarTemplateSpecialization
                )
                && (self.has_internal_linkage(c)
                    || ast.spec_info(c).is_some_and(|(_, s)| !self.args(s.args)))
            {
                return false;
            }
            // A closure created in a default argument (of a member
            // function, declared in its class) takes the function's
            // linkage, whether or not the function is inline (clang
            // `getLVForClosureType` with a `ParmVarDecl` context:
            // `_ZZN2DA1fEiEd_NKUlvE_clEv` is `linkonce_odr` for an
            // out-of-line `DA::f`; WP-3942).
            if let Some(p) = closure_param_ctx(ast, d) {
                return ast.decls.get(p).ctx().is_some_and(|f| !self.is_internal_symbol(f));
            }
            // A closure created in a function template specialization's
            // signature is externally visible if the template's pattern, its
            // owner, is (clang `getLVForClosureType` takes the owner's
            // linkage; the pattern is no inline function or instantiation,
            // so `fn_shares_local_linkage` does not apply; WP-1077).
            if let Some(f) = closure_signature_fn(ast, d) {
                return !self.is_internal_symbol(f);
            }
            // A numbered closure with no context declaration takes its
            // owner's linkage, its semantic context's; at file scope (a
            // default template argument there) it has none (clang
            // `getLVForClosureType`: the translation unit is not a
            // `NamedDecl`; WP-1062). Inside a function, clang takes the
            // function's own linkage directly (even when the function is
            // not inline, e.g. a variable template's `decltype` declared
            // type; WP-3956).
            if ast.exprs.lambdas.get(l).mangling.context.is_none() {
                let Some(mut c) = ast.decls.get(d).ctx() else { return false };
                while matches!(ast.decls.get(c).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
                    let Some(p) = ast.decls.get(c).ctx() else { return false };
                    c = p;
                }
                let ck = ast.decls.get(c).kind();
                if ck == DeclKind::TranslationUnit {
                    return false;
                }
                if is_function_kind(ck) {
                    return !in_anon_ns(ast, d)
                        && !ast.has_internal_linkage_attr(d)
                        && !self.is_internal_symbol(c);
                }
            }
        } else if decl_name(ast, d).is_empty()
            && ast.decls.typedef_for_anon(d).is_none()
            && effective_ctx(ast, d).is_none_or(|c| {
                let k = ast.decls.get(c).kind();
                !is_function_kind(k) && !is_record_kind(k)
            })
        {
            // Only a namespace-scope unnamed class lacks linkage outright
            // (clang `getLVForNamespaceScopeDecl` `hasNameForLinkage`); a
            // member or local one takes its enclosing class's or
            // function's (`getLVForClassMember`, `getLVForLocalDecl`).
            return false;
        }
        if in_anon_ns(ast, d) || ast.has_internal_linkage_attr(d) {
            return false;
        }
        // A class template specialization takes the linkage of its
        // template arguments (clang `getLVForDecl` → `mergeTemplateLV`).
        if let Some((_, s)) = ast.spec_info(d)
            && !self.spec_has_linkage
            && !self.args(s.args)
        {
            return false;
        }
        match effective_ctx(ast, d) {
            Some(c) if is_function_kind(ast.decls.get(c).kind()) => {
                fn_shares_local_linkage(ast, c) && !self.is_internal_symbol(c)
            }
            Some(c) if is_record_kind(ast.decls.get(c).kind()) => self.tag(ast.first(c)),
            _ => true,
        }
    }
}

/// True if `d`'s semantic context is a namespace (or the translation
/// unit), looking through linkage specifications and `export` blocks.
fn is_file_context(ast: &Ast, d: DeclId) -> bool {
    ast.is_file_context(d)
}

/// True if `d` (a function, member function, variable or static data
/// member) has internal linkage ([basic.link]/4): `static` or `const` at
/// namespace scope, a member of an unnamed namespace (or of a class in
/// one), or a member of a local class of a function with internal
/// linkage.
pub fn has_internal_linkage(ast: &Ast, d: DeclId) -> bool {
    Vis::new(ast).has_internal_linkage(d)
}

/// True if class `rd` is not externally visible: it has internal linkage
/// or no linkage (clang `getTypeInfoLinkage`, `getVTableLinkage`).
pub fn class_is_internal(ast: &Ast, rd: DeclId) -> bool {
    let first = ast.first(rd);
    let mut v = Vis::new(ast);
    v.has_internal_linkage(first) || !v.tag(first)
}

/// True if the local entities of function `f` take its linkage (clang
/// `getLVForLocalDecl`): `f` is inline or a template instantiation (an
/// implicit or explicit instantiation of a function template, or a
/// member function of a class template specialization that is not
/// explicitly specialized).
fn fn_shares_local_linkage(ast: &Ast, f: DeclId) -> bool {
    fn_is_inline(ast, f) || fn_is_template_instantiation(ast, f)
}

/// True if `f` is an instantiated function (clang
/// `isTemplateInstantiation(getTemplateSpecializationKind())`).
pub(crate) fn fn_is_template_instantiation(ast: &Ast, f: DeclId) -> bool {
    let first = ast.first(f);
    match ast.templ_link(first).get() {
        Some((TemplLinkKind::MemberOfSpecialization, i)) => {
            ast.templates.member_spec(i).is_some_and(|m| m.kind != SpecKind::ExplicitSpecialization)
                && !ast.has_written_out_of_class_member_def(first)
        }
        Some((TemplLinkKind::Specialization, _)) => ast.spec_info(first).is_some_and(|(_, s)| {
            matches!(
                s.kind,
                SpecKind::ImplicitInstantiation
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            ) || ast.class_scope_specialization_pattern(first).is_some()
        }),
        _ => false,
    }
}

/// An inline (or constexpr, or implicitly inline) function.
fn fn_is_inline(ast: &Ast, f: DeclId) -> bool {
    ast.redecls_of(f).any(|r| {
        ast.decls.function(r).is_some_and(|x| {
            x.spec.is_inline()
                || x.spec.implicit_inline()
                || x.spec.constexpr_kind() != kiln_ast::decl::ConstexprKind::None
        })
    })
}

/// The spelling of `d`'s name (empty for unnamed entities).
pub fn decl_name(ast: &Ast, d: DeclId) -> String {
    let n = ast.decls.get(d);
    if let DeclNameView::Identifier(s) = ast.names.view(n.name()) {
        ast.symbols().as_str(s).to_owned()
    } else {
        if let Some(td) = ast.decls.typedef_for_anon(d) {
            return decl_name(ast, td);
        }
        ast.names.simple_spelling(n.name(), ast.symbols()).unwrap_or_default()
    }
}

/// True if `d` is a function whose type has the `regcall` convention
/// (only ever set on x86-64; clang `CC_X86RegCall`), whose name gets the
/// `__regcall3__` prefix (WP-808).
pub fn is_regcall_fn(ast: &Ast, d: DeclId) -> bool {
    // clang `getAsFunction`: a function template is its pattern.
    let d = match ast.decls.get(d).kind() {
        DeclKind::FunctionTemplate => match ast.template_info(d).and_then(|i| i.pattern) {
            Some(p) => p,
            None => return false,
        },
        _ => d,
    };
    let n = ast.decls.get(d);
    n.kind().is_function()
        && n.ty()
            .and_then(|t| ast.types.proto(ast.types.canonical(t)))
            .is_some_and(|p| p.info().cc() == kiln_ast::types::CallConv::RegCall)
}

/// Whether function `d` has the `vectorcall` calling convention.
pub(crate) fn is_vectorcall_fn(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    n.kind().is_function()
        && n.ty()
            .and_then(|t| ast.types.proto(ast.types.canonical(t)))
            .is_some_and(|p| p.info().cc() == kiln_ast::types::CallConv::VectorCall)
}

/// Whether function `d` is the global `main` of a hosted implementation
/// (clang `FunctionDecl::isMain`: a freestanding one has no `main`, so
/// `const char *main()` there is `_Z4mainv`).
fn is_main_name(ast: &Ast, d: DeclId) -> bool {
    !ast.freestanding && decl_name(ast, d) == "main" && in_global_ns(ast, d)
}

/// True if the function or variable `d` is emitted under its plain
/// source name: `main`, `extern "C"` entities, and variables at global
/// scope.
pub fn is_unmangled(ast: &Ast, d: DeclId) -> bool {
    unmangled(ast, d, true)
}

/// True if `d` is a specialization of a function template that takes C
/// language linkage from an explicit instantiation written in an `extern
/// "C"` block. A template has C++ linkage ([temp.pre]/6), and clang mangles
/// its specializations.
pub(crate) fn is_c_specialization(ast: &Ast, d: DeclId) -> bool {
    is_function_kind(ast.decls.get(d).kind()) && ast.spec_info(d).is_some() && is_extern_c(ast, d)
}

/// [`effective_ctx`] of `d`, looking through linkage specifications and
/// `export`.
fn enclosing_scope(ast: &Ast, d: DeclId) -> Option<DeclId> {
    skip_linkage_scopes(ast, effective_ctx(ast, d))
}

/// The first context outside any linkage specifications and exports.
fn skip_linkage_scopes(ast: &Ast, mut c: Option<DeclId>) -> Option<DeclId> {
    while let Some(ctx) = c
        && matches!(ast.decls.get(ctx).kind(), DeclKind::LinkageSpec | DeclKind::Export)
    {
        c = ast.decls.get(ctx).ctx();
    }
    c
}

/// Whether `ns` is the namespace `::std`.
fn is_std_namespace(ast: &Ast, ns: DeclId) -> bool {
    ast.decls.get(ns).kind() == DeclKind::Namespace
        && decl_name(ast, ns) == "std"
        && enclosing_scope(ast, ns)
            .is_none_or(|p| ast.decls.get(p).kind() == DeclKind::TranslationUnit)
}

/// Whether `t` is the class template `::std::allocator`, abbreviated `Sa`.
pub(crate) fn is_std_allocator(ast: &Ast, t: DeclId) -> bool {
    ast.decls.get(t).kind() == DeclKind::ClassTemplate
        && decl_name(ast, t) == "allocator"
        && enclosing_scope(ast, t).is_some_and(|n| is_std_namespace(ast, n))
}

/// Whether template `t` has constraints that its specializations' names
/// hold: a requires-clause, of the head or trailing, or a constrained
/// parameter.
pub(crate) fn is_constrained_template(ast: &Ast, t: DeclId) -> bool {
    let Some(info) = ast.template_info(t) else { return false };
    let list = ast.templates.param_list(info.params);
    list.requires.is_some()
        || info.pattern.is_some_and(|p| has_trailing_requires(ast, p))
        || ast
            .lists
            .iter::<DeclId>(list.params)
            .any(|p| ast.template_parm(p).is_some_and(|x| x.constraint.is_some()))
}

/// Whether function `d`, or what it was instantiated from, has a trailing
/// requires-clause.
pub(crate) fn has_trailing_requires(ast: &Ast, d: DeclId) -> bool {
    let mut at = Some(d);
    for _ in 0..64 {
        let Some(f) = at else { return false };
        if ast.redecls_of(f).any(|r| ast.templates.trailing_requires.contains(r)) {
            return true;
        }
        at = ast.instantiated_from(f);
    }
    true
}

/// [`is_unmangled`], ignoring abi tags when `tags` is false.
fn unmangled(ast: &Ast, d: DeclId, tags: bool) -> bool {
    let n = ast.decls.get(d);
    if ast.decls.decomp_bindings(d).is_some() {
        return false;
    }
    // An `overloadable` function is always mangled (clang
    // `shouldMangleCXXName`), even with C language linkage.
    if is_extern_c(ast, d) && !ast.is_overloadable(d) {
        return true;
    }
    // C has no mangling (clang `shouldMangleCXXName` is false outside
    // C++): an internal-linkage `static int s;` is plain `s` too.
    if ast.lang_c {
        return !ast.is_overloadable(d);
    }
    match n.kind() {
        DeclKind::Function => is_main_name(ast, d),
        // Only variables with internal linkage are mangled at global scope
        // (clang `shouldMangleCXXName`): `static int h;` is `_ZL1h`.
        // A variable template specialization is `_Z1vIiE`.
        // A variable with tags, its own or implicit from its type, is
        // mangled (clang `shouldHaveAbiTags`): `std::string s;` with
        // libstdc++ is `_Z1sB5cxx11`.
        DeclKind::Var => {
            in_global_ns(ast, d)
                && (!tags || abi_tags(ast, d).is_none())
                && !is_local(ast, d)
                && !has_internal_linkage(ast, d)
                && ast.spec_info(ast.first(d)).is_none()
                && (!ast.modules.active || ast.module_attachment(ast.first(d)).is_none())
                && (!tags || !var_type_has_tags(ast, d))
        }
        _ => false,
    }
}

/// Whether variable `d` has abi tags, its own or implicit from its type.
pub(crate) fn var_has_tags(ast: &Ast, d: DeclId) -> bool {
    abi_tags(ast, d).is_some() || var_type_has_tags(ast, d)
}

/// Whether the type of variable `d` mentions an abi-tagged entity.
fn var_type_has_tags(ast: &Ast, d: DeclId) -> bool {
    let Some(ty) = ast.decls.get(d).ty() else { return false };
    if matches!(ast.types.canonical_view(ty), TypeView::Builtin(_)) {
        return false;
    }
    let mut anon = AnonIds::new();
    let mut m = Mangler::new_unsuppressed(ast, &mut anon, "");
    !m.variable_type_tags(d).is_empty()
}

fn in_global_ns(ast: &Ast, d: DeclId) -> bool {
    let mut c = local_extern_ns(ast, d).or_else(|| ast.decls.get(d).ctx());
    while let Some(ctx) = c {
        match ast.decls.get(ctx).kind() {
            DeclKind::TranslationUnit => return true,
            DeclKind::LinkageSpec | DeclKind::Export => c = ast.decls.get(ctx).ctx(),
            _ => return false,
        }
    }
    true
}

fn is_local(ast: &Ast, d: DeclId) -> bool {
    enclosing_function(ast, d).is_some()
}

/// The function whose body declares `d` (directly or in a local class),
/// if any.
pub fn enclosing_function(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut c = effective_ctx(ast, d);
    while let Some(ctx) = c {
        if is_function_kind(ast.decls.get(ctx).kind()) {
            return Some(ctx);
        }
        c = effective_ctx(ast, ctx);
    }
    None
}

/// The GNU asm label of `d`'s entity (recorded on its first declaration),
/// which replaces its linkage name. clang's `MangleContext::mangleName`
/// prefixes LLVM's `\x01` "no global prefix" marker when the target's
/// user-label prefix is non-empty (Mach-O's `_`); every kiln target is
/// ELF, whose prefix is empty, so the label is the symbol verbatim (a
/// `\x01` the user wrote stays: LLVM strips it when emitting).
///
/// An instantiated function or variable has the label of its pattern:
/// sema copies the pattern's `AsmLabel` attribute onto the
/// instantiation (clang `InstantiateAttrs`), so the attribute is read
/// when no label is recorded.
pub fn asm_label(ast: &Ast, d: DeclId) -> Option<String> {
    asm_label_bytes(ast, d).map(|l| String::from_utf8_lossy(l).into_owned())
}

/// The bytes of [`asm_label`] as written: a label need not be UTF-8.
pub(crate) fn asm_label_bytes(ast: &Ast, d: DeclId) -> Option<&[u8]> {
    let f = ast.first(d);
    let l = match ast.decls.cold.asm_label.get(f) {
        Some(l) => *l,
        None if ast.instantiated_from(f).is_some() || ast.spec_info(f).is_some() => {
            let a = ast.redecls_of(f).find_map(|r| {
                crate::layout::props::attrs(ast, r).find(|a| a.kind == AttrKind::ASM_LABEL)
            })?;
            <kiln_ast::StringLitId as RawId>::from_raw(a.a)?
        }
        None => return None,
    };
    Some(ast.strings.bytes(l))
}

/// The `abi_tag` tags of `d` (sorted, unique, `,`-separated), from any
/// redeclaration or, for an instantiation, its pattern (clang instantiates
/// `AbiTagAttr` and clones it onto redeclarations). Once the walk crosses
/// a class-template member instantiation, a function pattern whose
/// definition was seen before the member was instantiated contributes only
/// that definition's tags: clang 19 instantiates the member declaration's
/// attributes from the pattern's most recent declaration at the point the
/// class specialization is instantiated, so an out-of-line definition seen
/// earlier that does not repeat the tag drops it, while one seen later does
/// not (spec/abi.md §8.15). Declaration ids are allocated in creation
/// order, so the instantiated member and the pattern definition compare by
/// id.
pub(crate) fn abi_tags(ast: &Ast, d: DeclId) -> Option<&str> {
    let mut work: Vec<(DeclId, Option<DeclId>)> = vec![(d, None)];
    let mut steps = 0;
    while let Some((cur, member)) = work.pop() {
        steps += 1;
        if steps > 16 {
            break;
        }
        let def_only = member.is_some_and(|inst| {
            is_function_kind(ast.decls.get(cur).kind())
                && ast.definition(cur).is_some_and(|def| def < inst)
        });
        let tag_of = |r: DeclId| {
            crate::layout::props::attrs(ast, r)
                .find(|a| a.kind == AttrKind::ABI_TAG)
                .map(|a| ast.symbols().as_str(kiln_source::symbol::Symbol::from_index(a.a)))
        };
        let f = ast.first(cur);
        // An instantiated function carries its pattern's attributes
        // (sema `InstantiateAttrs`), but its tags are the pattern's as
        // found below, so its own are not consulted. That includes the
        // pattern of a member template instantiated with its class,
        // whose tags are those of the original member's definition.
        let member_tmpl = ast
            .described_template(f)
            .and_then(|t| ast.instantiated_from(t))
            .and_then(|t| ast.template_info(t))
            .and_then(|i| i.pattern);
        let instantiated = is_function_kind(ast.decls.get(cur).kind())
            && (ast.instantiated_from(f).is_some()
                || member_tmpl.is_some()
                || ast
                    .spec_info(f)
                    .is_some_and(|(_, s)| s.kind != SpecKind::ExplicitSpecialization));
        if instantiated {
        } else if def_only {
            if let Some(t) = ast.definition(cur).and_then(tag_of) {
                return Some(t);
            }
        } else if let Some(t) = ast.redecls_of(cur).find_map(tag_of) {
            return Some(t);
        }
        if let Some(p) = ast.template_info(f).and_then(|i| i.pattern) {
            work.push((p, member));
        }
        if let Some((_, s)) = ast.spec_info(f)
            && let Some(p) = ast.template_info(s.template).and_then(|i| i.pattern)
        {
            work.push((p, member));
        }
        if let Some(p) = ast.instantiated_from(f) {
            work.push((p, Some(f)));
        }
        if let Some(p) = member_tmpl {
            work.push((p, Some(f)));
        }
    }
    None
}

/// Unnamed local classes (canonical first `DeclId::raw` values) whose
/// typedef/alias linkage name is suppressed while mangling eligible symbols of
/// `d` (WP-4263). O(1) fast path when the TU has no entries.
fn suppressed_tags(ast: &Ast, d: DeclId) -> &[u32] {
    if ast.templates.anon_window_tags_empty() {
        return &[];
    }
    match ast.templates.anon_window_tags_of(ast.first(d)) {
        Some(list) => ast.lists.get(list),
        None => &[],
    }
}

/// The name code generation reserves before it emits the definition.
pub fn reserved_name(ast: &Ast, anon: &mut AnonIds, first: DeclId) -> String {
    if matches!(ast.decls.get(first).kind(), DeclKind::CXXConstructor | DeclKind::CXXDestructor) {
        mangle_structor(ast, anon, first, Structor::Base)
    } else {
        mangle_decl(ast, anon, first)
    }
}

/// Whether reserving this name can assign a first-use number. Use a scratch
/// table, never the table used for emission. Only declaration-order caches
/// survive from one query to the next.
pub fn takes_first_use_number(ast: &Ast, scratch: &mut AnonIds, first: DeclId) -> bool {
    let _ = reserved_name(ast, scratch, first);
    scratch.take_order_dependent_ids()
}

/// The linkage name of a function, variable or static data member (a
/// constructor or destructor gets its complete-object variant).
pub fn mangle_decl(ast: &Ast, anon: &mut AnonIds, d: DeclId) -> String {
    mangle_structor(ast, anon, d, Structor::Complete)
}

// When ordinary mangling would not run a trial, use a scratch
// mangler. Neither anonymous numbers nor diagnostics from a hypothetical
// tag can affect this symbol or any subsequent name.
fn trace_type_tags(ast: &Ast, anon: &mut AnonIds, ty: QualType, result: bool) {
    if matches!(ast.types.canonical_view(ty), TypeView::Builtin(_)) {
        return;
    }
    let mut scratch = AnonIds {
        trace: anon.trace.take(),
        compat19: anon.compat19,
        refl_mode: anon.refl_mode,
        ..AnonIds::default()
    };
    Mangler::new_unsuppressed(ast, &mut scratch, "").type_tags(ty, result);
    anon.trace = scratch.trace;
}

/// The linkage name of `d` with constructor/destructor variant `v`
/// (ignored for other functions).
pub fn mangle_structor(ast: &Ast, anon: &mut AnonIds, d: DeclId, v: Structor) -> String {
    let suppressed = suppressed_tags(ast, d);
    mangle_structor_impl(ast, anon, d, v, suppressed)
}

fn mangle_structor_impl(
    ast: &Ast,
    anon: &mut AnonIds,
    d: DeclId,
    v: Structor,
    suppressed: &[u32],
) -> String {
    if let Some(l) = asm_label(ast, d) {
        return l;
    }
    if unmangled(ast, d, !anon.untagged) {
        anon.visit(d);
        // A global C++ variable can start requiring a mangled name
        // when its type moves into a tagged scope.
        if anon.trace.is_some()
            && !ast.lang_c
            && !is_extern_c(ast, d)
            && ast.decls.get(d).kind() == DeclKind::Var
            && let Some(ty) = ast.decls.get(d).ty()
        {
            trace_type_tags(ast, anon, ty, false);
        }
        // clang `getMangledNameImpl`: an unmangled `regcall` function is
        // still prefixed `__regcall3__` (WP-808).
        if is_regcall_fn(ast, d) {
            return format!("__regcall3__{}", decl_name(ast, d));
        }
        return decl_name(ast, d);
    }
    let mut m = Mangler::new_with_suppressed(ast, anon, "_Z", suppressed);
    m.root_decl = Some(d);
    m.encoding(d, v);
    m.out
}

/// The `<template-args>` of argument list `list` on its own (`I ... E`,
/// substitutions numbered within it): the definition hash's name of a
/// function template specialization's arguments (`odr_def`).
pub fn mangle_template_args(ast: &Ast, anon: &mut AnonIds, list: ArgListId) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "");
    m.template_args(list);
    m.out
}

/// The <lambda-sig> of a lambda with call operator `call_op` (clang
/// `mangleLambdaSig`), mangled afresh: the key that numbers closure types
/// within a context (clang `ItaniumNumberingContext::getManglingNumber`).
pub fn lambda_sig(ast: &Ast, call_op: DeclId) -> String {
    let mut anon = AnonIds::default();
    let mut m = Mangler::new_unsuppressed(ast, &mut anon, "");
    m.lambda_sig(Some(call_op));
    m.out
}

/// The name of the comdat shared by the variants of structor `d`
/// (Itanium 5.1.4.4 `C5`/`D5`, clang `mangleCXXCtorComdat` /
/// `mangleCXXDtorComdat`): the base-object mangling with `5` for `2`.
/// Named late without `anon_window_tags` suppression (verified against
/// clang++-19 and clang++-22, WP-4263).
pub fn mangle_structor_comdat(ast: &Ast, anon: &mut AnonIds, d: DeclId) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "_Z");
    m.root_decl = Some(d);
    m.structors = StructorSpelling::Comdat;
    m.encoding(d, Structor::Base);
    m.out
}

/// The linkage name of template parameter object `d` ([temp.param]/8):
/// `_ZTA` and its value as a template argument. Named late without
/// `anon_window_tags` suppression (WP-4263).
pub fn mangle_param_object(ast: &Ast, anon: &mut AnonIds, d: DeclId) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "_ZTA");
    m.root_decl = Some(d);
    if let Some(v) = ast.templates.param_object_value(d) {
        let ty = ast.decls.get(d).ty().unwrap_or(QualType::INT);
        m.value_arg(ast.types.canonical(ty).without_quals(), v);
    }
    m.out
}

/// The linkage name of frozen constant object `c` (`PtrBase::Const`, e.g.
/// P3491R3 `define_static_array` or `define_static_string`,
/// [meta.reflection.array], [temp.param]/8, WP-4293):
/// `_ZTA` and its value as a template argument in a fresh substitution table.
/// Constant arrays carry `const` on their element type (`A<N>_K<T>`), and
/// 1-byte character arrays (`char`, `signed char`, `unsigned char`, `char8_t`)
/// — top-level or nested inside class/array members, NUL-terminated or not —
/// write unsigned-byte literals using the element's qualified type (`LS_<u8>E`
/// when `const`-qualified, `La<u8>E`/`Lc<u8>E`/`Lh<u8>E`/`LDu<u8>E` when
/// unqualified, WP-4355, WP-4398) to match GCC 16.1's COMDAT symbols and
/// `LDmvr...` reflection literals byte-for-byte on both `-fsigned-char` and
/// `-funsigned-char`.
pub fn mangle_const_object(ast: &Ast, anon: &mut AnonIds, c: ConstValueId) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "_ZTA");
    m.const_char_lits = true;
    m.in_mangleable_const = true;
    let ty = const_object_type(ast, ast.consts.ty(c));
    m.value_arg(ty, c);
    m.out
}

/// The type written in `_ZTA <value>` for a frozen constant object
/// (`PtrBase::Const`, WP-4293): arrays keep `const` on their element type
/// (`const T[N]`, matching C++ [dcl.array] and GCC 16.1's `A<N>_K<T>`),
/// while non-array types (such as empty `reflect_constant_array`'s
/// `std::array<T, 0>`) drop top-level cv-qualifiers as for class-type
/// template parameter objects (`mangle_param_object`).
fn const_object_type(ast: &Ast, ty: QualType) -> QualType {
    let c = ast.types.canonical(ty);
    if matches!(ast.types.canonical_view(c), TypeView::ConstantArray(_)) {
        QualType::new(c.ty(), c.quals_bits() | Quals::CONST.bits())
    } else {
        c.without_quals()
    }
}

/// The discriminator indices of the static locals of a unit: each static
/// local handed in is numbered among those of the same name in the same
/// function that were handed in before it. Code generation hands them in as
/// it emits them, [`crate::unit_symbols`] as they are declared.
#[derive(Default, Debug)]
pub struct StaticLocalNumbers {
    counts: FxHashMap<(Option<DeclId>, String), u32>,
}

impl StaticLocalNumbers {
    /// The index of static local `d` (first declaration), the next of its
    /// name in its function. Ask once for each.
    pub fn number(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let n = self.counts.entry((enclosing_function(ast, d), decl_name(ast, d))).or_insert(0);
        *n += 1;
        *n - 1
    }
}

/// The linkage name of a static local `d`, the `index`-th (0-based)
/// static local of its function with the same name.
pub fn mangle_static_local(ast: &Ast, anon: &mut AnonIds, d: DeclId, index: u32) -> String {
    if let Some(l) = asm_label(ast, d) {
        return l;
    }
    // C: `<function's linkage name>.<name>` (clang `getStaticDeclName`);
    // a same-named one is uniqued by the module (`.1`), as LLVM does.
    if ast.lang_c
        && let Some(f) = enclosing_function(ast, d)
    {
        return format!("{}.{}", mangle_decl(ast, anon, f), decl_name(ast, d));
    }
    let mut s = mangle_decl(ast, anon, d);
    push_discriminator(&mut s, index);
    s
}

/// <discriminator> := _ <number> (< 10) | __ <number> _ ; the first
/// occurrence has none, the second is number 0.
fn push_discriminator(s: &mut String, index: u32) {
    use std::fmt::Write as _;
    if let Some(n) = index.checked_sub(1) {
        if n < 10 {
            let _ = write!(s, "_{n}");
        } else {
            let _ = write!(s, "__{n}_");
        }
    }
}

/// The guard variable of static-storage variable `d` (`_ZGV <name>`);
/// `index` is the static-local discriminator index (0 elsewhere).
pub fn mangle_guard(ast: &Ast, anon: &mut AnonIds, d: DeclId, index: u32) -> String {
    let name = mangle_static_local(ast, anon, d, index);
    match name.strip_prefix("_Z") {
        Some(rest) => format!("_ZGV{rest}"),
        None => format!("_ZGV{}{name}", name.len()),
    }
}

/// The thread-local wrapper (`_ZTW`) or initialization function
/// (`_ZTH`) of `thread_local` variable `d`: `prefix <name>` (clang
/// `mangleItaniumThreadLocalWrapper` / `mangleItaniumThreadLocalInit`;
/// Itanium ABI §3.4.3, [abi:mangling] <special-name>). Named late without
/// `anon_window_tags` suppression (WP-4263).
pub fn mangle_thread_local(ast: &Ast, anon: &mut AnonIds, d: DeclId, prefix: &str) -> String {
    let name = mangle_structor_impl(ast, anon, d, Structor::Complete, &[]);
    match name.strip_prefix("_Z") {
        Some(rest) => format!("{prefix}{rest}"),
        None => format!("{prefix}{}{name}", name.len()),
    }
}

/// The initializer function of module `name` (partition `partition`):
/// `_ZGI <module-name>` (clang `mangleModuleInitializer`; a partition
/// adds `WP <source-name>`); defined by an interface or partition unit
/// and called by its importers (spec/modules.md §7).
pub fn mangle_module_initializer(ast: &Ast, name: &str, partition: Option<&str>) -> String {
    let mut anon = AnonIds::new();
    let mut m = Mangler::new_unsuppressed(ast, &mut anon, "_ZGI");
    m.module_name(name);
    if let Some(p) = partition {
        m.out.push_str("WP");
        m.source_name(p);
    }
    m.out
}

/// The reference temporary `index` (clang's mangling number) extended by
/// variable `d`: `_ZGR <name> [<seq-id>] _` ([abi:mangling]
/// <special-name>).
pub fn mangle_ref_temporary(
    ast: &Ast,
    anon: &mut AnonIds,
    d: DeclId,
    local_index: u32,
    index: u32,
) -> String {
    let name = mangle_static_local(ast, anon, d, local_index);
    let mut s = match name.strip_prefix("_Z") {
        Some(rest) => format!("_ZGR{rest}"),
        None => format!("_ZGR{}{name}", name.len()),
    };
    if let Some(n) = index.checked_sub(1) {
        s.push_str(&base36(n as usize));
    }
    s.push('_');
    s
}

/// The <type> mangling of `q` on its own (no substitutions shared with
/// an enclosing symbol).
pub fn mangle_type(ast: &Ast, anon: &mut AnonIds, q: QualType) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "");
    m.ty(q);
    m.out
}

/// The <type> of a declaration's type `q` as the link-time metadata's
/// declaration rows hash it (spec/codegen.md "Link-time metadata
/// (`.mason.meta`)", kind 5; WP-1564): [`mangle_type`]'s encoding, except
/// that a top-level array type has its major bound erased (`A_`, so that
/// `int[4]` and `int[]` agree, [basic.link]/11) and a top-level function
/// type has no exception specification (`noexcept` is the row's own flag).
pub fn mangle_declared_type(ast: &Ast, anon: &mut AnonIds, q: QualType) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "");
    let c = ast.types.canonical(q);
    match ast.types.canonical_view(c) {
        TypeView::ConstantArray(_)
        | TypeView::IncompleteArray(_)
        | TypeView::VariableArray { .. }
        | TypeView::DependentSizedArray { .. } => {
            m.out.push_str("A_");
            if let Some(e) = ast.types.element(c) {
                m.ty(e);
            }
        }
        TypeView::Function(p) if c.quals().is_empty() => m.function_type(c, &p, true, false),
        _ => m.ty(c),
    }
    m.out
}

/// `<special-name>` of a type: `prefix` (`_ZTI` / `_ZTS`) followed by its
/// <type> (WP-080).
pub fn mangle_rtti(ast: &Ast, anon: &mut AnonIds, q: QualType, prefix: &str) -> String {
    mangle_rtti_with_marker_check(ast, anon, q, prefix).0
}

/// [`mangle_rtti`], and whether the mangling names a class without
/// linkage outside a function by clang's `$_N` (a closure type without a
/// mangling number, or an unnamed class or enumeration without a typedef
/// name for linkage at namespace or class scope), or an entity that has
/// internal linkage only by clang's `internal_linkage` attribute. GCC
/// 16.1 names the first differently and marks only some of them
/// unit-local, and ignores the attribute, so kiln never writes the `*`
/// marker of a `type_info` name that contains one (spec/abi.md "RTTI
/// names of unit-local types", WP-1651).
pub fn mangle_rtti_with_marker_check(
    ast: &Ast,
    anon: &mut AnonIds,
    q: QualType,
    prefix: &str,
) -> (String, bool) {
    let mut m = Mangler::new_unsuppressed(ast, anon, prefix);
    m.marker_check = true;
    m.ty(q);
    (m.out, m.no_marker)
}

/// `prefix` followed by the pointer to member type `M <class> <pointee>`
/// (WP-873: clang `CreateMetadataIdentifierForVirtualMemPtrType`'s
/// `_ZTS` name of a virtual function's member pointer type).
pub fn mangle_member_pointer_rtti(
    ast: &Ast,
    anon: &mut AnonIds,
    pointee: QualType,
    class: kiln_ast::ids::TypeId,
    prefix: &str,
) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, prefix);
    m.member_pointer(pointee, class);
    m.out
}

/// `<special-name>` of a class: `prefix` followed by the class's <type>
/// (`_ZTV` vtable, `_ZTT` VTT, `_ZTI` `type_info`, `_ZTS` `type_info` name;
/// WP-080).
pub fn mangle_class_special(ast: &Ast, anon: &mut AnonIds, prefix: &str, class: DeclId) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, prefix);
    m.root_decl = Some(class);
    m.tag(class);
    m.out
}

/// The construction vtable of base `base` at byte `offset` in
/// `most_derived` (`_ZTC <type> <offset> _ <type>`, one substitution
/// table for both types, as clang's `mangleCXXCtorVTable`).
pub fn mangle_ctor_vtable(
    ast: &Ast,
    anon: &mut AnonIds,
    most_derived: DeclId,
    offset: i64,
    base: DeclId,
) -> String {
    use std::fmt::Write as _;
    let mut m = Mangler::new_unsuppressed(ast, anon, "_ZTC");
    m.tag(most_derived);
    let _ = write!(m.out, "{offset}_");
    m.tag(base);
    m.out
}

/// A thunk of `method` (variant `v` for a destructor): `this` adjustment
/// `this` = (non-virtual, vcall offset offset) and return adjustment
/// `ret` = (non-virtual, vbase offset offset) (Itanium §5.1.4
/// <special-name> `T <call-offset> <encoding>` / `Tc <call-offset>
/// <call-offset> <encoding>`).
pub fn mangle_thunk(
    ast: &Ast,
    anon: &mut AnonIds,
    method: DeclId,
    v: Structor,
    this: (i64, i64),
    ret: (i64, i64),
) -> String {
    let mut m = Mangler::new_unsuppressed(ast, anon, "_ZT");
    let covariant = ret != (0, 0);
    if covariant {
        m.out.push('c');
    }
    push_call_offset(&mut m.out, this);
    if covariant {
        push_call_offset(&mut m.out, ret);
    }
    m.encoding(method, v);
    m.out
}

/// <call-offset> ::= h <nv-offset> _ | v <offset number> _ <virtual offset number> _
fn push_call_offset(s: &mut String, (nv, virt): (i64, i64)) {
    use std::fmt::Write as _;
    let num = |n: i64| if n < 0 { format!("n{}", n.unsigned_abs()) } else { n.to_string() };
    if virt == 0 {
        let _ = write!(s, "h{}_", num(nv));
    } else {
        let _ = write!(s, "v{}_{}_", num(nv), num(virt));
    }
}

/// One enclosing class template (or partial specialization) whose
/// injected-class-name (`X` / `X<P...>`) is an `InjectedClassNameType`
/// in uninstantiated signatures and constraints of its members (WP-818,
/// WP-4303, WP-4384).
#[derive(Clone, Copy)]
pub(super) struct ClassScopeEntry {
    pub(super) template: DeclId,
    pub(super) partial_args: Option<ArgListId>,
    pub(super) key: DeclId,
}

/// How much of a constant's type the containing encoding already names.
#[derive(Clone, Copy)]
enum ValueContext {
    DeducedArgument,
    TypedArgument,
    Subvalue,
    Reflection,
}

impl ValueContext {
    fn top(self) -> bool {
        matches!(self, Self::DeducedArgument | Self::TypedArgument)
    }

    fn needs_exact_type(self) -> bool {
        matches!(self, Self::DeducedArgument | Self::Reflection)
    }
}

/// The Itanium mangler state for one symbol.
#[allow(clippy::struct_excessive_bools, reason = "independent per-run flags")]
struct Mangler<'a, 'b> {
    ast: &'a Ast,
    anon: &'b mut AnonIds,
    out: String,
    subs: Vec<Sub>,
    /// The module-name prefixes seen (`A`, `A.B`), for [`Sub::Module`].
    modnames: Vec<&'a str>,
    /// Canonical `(dims, innermost element)` entries for [`Sub::ConstArray`].
    const_arrays: Vec<(Vec<u64>, QualType)>,
    /// Interned keys for [`Sub::DepBase`] (WP-4384).
    dep_base_subs: Vec<dep::DepBaseSub>,
    /// How constructor and destructor variants are spelled.
    structors: StructorSpelling,
    /// Template parameters mangle with their declared depth (`TL0__`):
    /// inside type-constraints and requires-clauses (constraint.rs).
    real_depth: bool,
    /// Comparing template-heads (constraint.rs): depths are ignored.
    head_only: bool,
    /// clang's `FunctionTypeDepth`: the number of function types being
    /// mangled (the encoded function's bare function type, a
    /// requires-clause and a requires-expression's parameter list
    /// included) and whether the innermost one's result type is (`fp`/`fL`
    /// nesting of a parameter reference, [abi] <function-param>).
    fn_depth: (u32, bool),
    /// clang's `AbiTagState`: every ABI tag mangled so far, explicitly
    /// (`B <source-name>`) or implicitly (an abi-tagged namespace in a
    /// prefix), in mangling order with repeats.
    used_tags: Vec<&'a str>,
    /// The tags written as `B <source-name>` so far.
    emitted_tags: Vec<&'a str>,
    /// The number of [`Mangler::trial_tags`] runs in progress; clang's
    /// `DisableDerivedAbiTags` while non-zero: collecting the tags of a
    /// return or variable type, or of a name, derives no implicit tags
    /// for the functions and variables mangled inside it.
    trials: u32,
    /// The innermost expression [`Mangler::expression`] found no
    /// encoding for, since last cleared.
    failed: Option<ExprId>,
    /// The implicit tags of the function or variable whose encoding is
    /// being mangled, written after the unqualified name of the
    /// declarations listed (the entity and, for a function template
    /// specialization, its template).
    extra_tags: Option<([DeclId; 2], Vec<&'a str>)>,
    /// The template template parameters of the function template whose
    /// bare function type is being mangled: a canonical specialization
    /// of one names it only by position, but its arguments group as its
    /// own template head says (`T_IJilEE`, WP-818).
    ttp_scope: Vec<DeclId>,
    /// The class templates (or partial specializations) enclosing the function
    /// being mangled, for [`Mangler::matching_class_scope`].
    class_scope: Vec<ClassScopeEntry>,
    /// The `CXXRecord`s enclosing the function currently being mangled (their
    /// first declarations, together with any template pattern each enclosing
    /// specialization or member class was instantiated from), used to tell an
    /// unentered dependent tag qualifier (`In::Q`, `C::In::Q`, `C::E::e1`)
    /// apart from an enclosing class (`C::sv`, `In::Q` inside `In`).
    enclosing_records: Vec<DeclId>,
    /// A class template named as a template to deduce, whose own
    /// <abi-tags> are not written (clang mangles the `TemplateDecl`,
    /// which carries no `abi_tag`; the attribute is on its pattern).
    untagged: Option<DeclId>,
    /// A name GCC 16.1 does not mark unit-local, or one whose marking
    /// cannot be established, was written: a `$_N` class without linkage
    /// whose context is not a function, or an entity with internal
    /// linkage only by clang's `internal_linkage` attribute, which GCC
    /// ignores ([`mangle_rtti_with_marker_check`]).
    no_marker: bool,
    /// The run decides [`Self::no_marker`] ([`mangle_rtti_with_marker_check`]):
    /// only then is a `$_N` class tested for the forms GCC marks.
    marker_check: bool,
    /// Declarations whose `<encoding>` is currently being mangled (first
    /// declaration ids), used to detect cycles and identify a lambda's own
    /// init-captures named in its trailing requires-clause (WP-3926).
    encoding_stack: Vec<DeclId>,
    /// In the template head and signature of a direct specialization, dependent
    /// type members are fixed tokens of the keyed template pattern.
    /// Nested encodings must establish their own binding.
    bound_signature: Option<DeclId>,
    /// Requires-clause expressions currently being mangled, so an
    /// instantiated lambda sharing its pattern's unsubstituted requires-clause
    /// immediately recognizes references to its pattern's own init-captures
    /// (WP-3926).
    active_requires: Vec<ExprId>,
    /// True if a cyclic `<encoding>` was cut short so the enclosing
    /// expression can fail closed instead of overflowing the stack (WP-3926).
    cycle_hit: bool,
    /// Emit unsigned-byte element literals using the element's qualified type
    /// (`LS_<u8>E` when `const`-qualified, `La`/`Lc`/`Lh`/`LDu` otherwise) for
    /// 1-byte character arrays (`char`, `signed char`, `unsigned char`,
    /// `char8_t`, top-level or nested) inside standalone `_ZTA` frozen
    /// constant objects (`@_ZTA` COMDAT globals and `LDmvr` reflection
    /// literals, matching GCC 16.1 `STRING_CST` mangling byte-for-byte,
    /// WP-4293, WP-4355, WP-4398).
    const_char_lits: bool,
    /// Already inside a `const_entity` whose root passed
    /// `const_object_is_mangleable`, so nested `PtrBase::Const` children do not
    /// need to re-walk the relocation graph.
    in_mangleable_const: bool,
    /// Root declaration being mangled (for `debug_assert!` verifying that
    /// synthetic TU-local const-object fallback names are only emitted for
    /// internal-linkage entities, WP-4293).
    root_decl: Option<DeclId>,
    /// Unnamed local classes (canonical first `DeclId::raw` values) whose
    /// typedef/alias linkage name is suppressed while mangling this symbol
    /// (WP-4263): populated once from `ast.templates.anon_window_tags` for
    /// eligible entities, empty otherwise.
    suppressed: &'a [u32],
}

/// The structor-variant spelling of one [`Mangler`] run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StructorSpelling {
    /// The variant asked for (`C1`/`C2`, `D0`/`D1`/`D2`).
    Itanium,
    /// A structor comdat name: the base-object variant is `C5`/`D5`.
    Comdat,
    /// A constructor or destructor reflection (`fn <encoding>`) names the
    /// unified structor (`C4`/`D4`, as GCC).
    Unified,
}

/// The mangler state a trial mangling restores (clang copies the
/// outer mangler, substitutions included, into a throwaway one).
struct Snapshot {
    out: usize,
    subs: usize,
    modnames: usize,
    const_arrays: usize,
    used: usize,
    emitted: usize,
    fn_depth: (u32, bool),
}

impl<'a, 'b> Mangler<'a, 'b> {
    fn unknown_type(&mut self) {
        self.anon.unresolved();
        self.out.push_str("u7unknown");
    }

    /// A builtin's code. `__bf16` is the vendor type `u6__bf16` on
    /// `AArch64` (clang and GCC; not a substitution candidate there, unlike
    /// the SVE types) and `DF16b` on x86-64.
    fn builtin_str(&self, b: BuiltinType) -> &'static str {
        if b == BuiltinType::BFloat16
            && self.ast.types.target().long_double == kiln_ast::types::FloatFormat::IeeeQuad
        {
            "u6__bf16"
        } else if b == BuiltinType::MetaInfo && self.anon.refl_mode == ReflectionMangling::Gcc {
            // GCC's builtin `Dm` (not a substitution candidate).
            "Dm"
        } else {
            builtin_code(b)
        }
    }

    /// The source name of a Neon vector (WP-558): `AArch64` mangles it as
    /// its ACLE type `__<Elt>x<N>_t` (clang `mangleAArch64NeonVectorType`),
    /// other targets as `__simd64_<elt>` / `__simd128_<elt>` (clang
    /// `mangleNeonVectorType`).
    fn neon_vector_name(&self, elem: QualType, count: u32, poly: bool) -> String {
        use BuiltinType as B;
        let b = self.ast.types.builtin(elem);
        if self.ast.types.target().long_double == kiln_ast::types::FloatFormat::IeeeQuad {
            let base = match (poly, b) {
                (true, Some(B::UChar | B::SChar)) => "Poly8",
                (true, Some(B::UShort | B::Short)) => "Poly16",
                (true, _) => "Poly64",
                (false, Some(B::SChar)) => "Int8",
                (false, Some(B::Short)) => "Int16",
                (false, Some(B::Int)) => "Int32",
                (false, Some(B::Long | B::LongLong)) => "Int64",
                (false, Some(B::UChar)) => "Uint8",
                (false, Some(B::UShort)) => "Uint16",
                (false, Some(B::UInt)) => "Uint32",
                (false, Some(B::ULong | B::ULongLong)) => "Uint64",
                (false, Some(B::Half)) => "Float16",
                (false, Some(B::Double)) => "Float64",
                (false, Some(B::BFloat16)) => "Bfloat16",
                (false, Some(B::MFloat8)) => "Mfloat8",
                (false, _) => "Float32",
            };
            return format!("__{base}x{count}_t");
        }
        let elt = match (poly, b) {
            (true, Some(B::UChar | B::SChar)) => "poly8_t",
            (true, Some(B::UShort | B::Short)) => "poly16_t",
            (true, _) => "poly64_t",
            (false, Some(B::SChar)) => "int8_t",
            (false, Some(B::UChar)) => "uint8_t",
            (false, Some(B::Short)) => "int16_t",
            (false, Some(B::UShort)) => "uint16_t",
            (false, Some(B::Int)) => "int32_t",
            (false, Some(B::UInt)) => "uint32_t",
            (false, Some(B::Long | B::LongLong)) => "int64_t",
            (false, Some(B::ULong | B::ULongLong)) => "uint64_t",
            (false, Some(B::Double)) => "float64_t",
            (false, Some(B::Half)) => "float16_t",
            (false, Some(B::BFloat16)) => "bfloat16_t",
            (false, _) => "float32_t",
        };
        let esize: u32 = match b {
            Some(B::SChar | B::UChar | B::Char) => 1,
            Some(B::Short | B::UShort | B::Half | B::BFloat16) => 2,
            Some(B::Int | B::UInt | B::Float) => 4,
            _ => 8,
        };
        let bits = esize * 8 * count;
        format!("{}{elt}", if bits == 64 { "__simd64_" } else { "__simd128_" })
    }

    /// Top-level unsuppressed mangler (for late-named or standalone symbols
    /// that must never suppress unnamed local class typedefs, WP-4263).
    /// Nested partial mangling inside an active [`Mangler`] MUST use
    /// [`Self::sub_mangler`] so `suppressed` is never dropped.
    fn new_unsuppressed(ast: &'a Ast, anon: &'b mut AnonIds, prefix: &str) -> Self {
        Self::new_with_suppressed(ast, anon, prefix, &[])
    }

    fn new_with_suppressed(
        ast: &'a Ast,
        anon: &'b mut AnonIds,
        prefix: &str,
        suppressed: &'a [u32],
    ) -> Self {
        Mangler {
            ast,
            anon,
            out: String::from(prefix),
            subs: Vec::new(),
            modnames: Vec::new(),
            const_arrays: Vec::new(),
            dep_base_subs: Vec::new(),
            structors: StructorSpelling::Itanium,
            real_depth: false,
            head_only: false,
            fn_depth: (0, false),
            used_tags: Vec::new(),
            emitted_tags: Vec::new(),
            trials: 0,
            failed: None,
            extra_tags: None,
            ttp_scope: Vec::new(),
            class_scope: Vec::new(),
            enclosing_records: Vec::new(),
            untagged: None,
            no_marker: false,
            marker_check: false,
            encoding_stack: Vec::new(),
            bound_signature: None,
            active_requires: Vec::new(),
            cycle_hit: false,
            const_char_lits: false,
            in_mangleable_const: false,
            root_decl: None,
            suppressed,
        }
    }

    /// Creates a nested fresh-substitution [`Mangler`] that inherits this
    /// symbol's `suppressed` local-class tags (WP-4263). Use this whenever
    /// mangling a partial component inside an active [`Mangler`] run.
    pub(super) fn sub_mangler<'c>(&'c mut self, prefix: &str) -> Mangler<'a, 'c> {
        Mangler::new_with_suppressed(self.ast, &mut *self.anon, prefix, self.suppressed)
    }

    /// True if `d` is an unnamed local class whose typedef/alias linkage name
    /// is suppressed for this symbol (WP-4263).
    fn is_suppressed_anon_tag(&self, d: DeclId) -> bool {
        !self.suppressed.is_empty() && self.suppressed.contains(&self.ast.first(d).raw())
    }

    /// The semantic parent of `d`, looking through linkage
    /// specifications and `export`.
    fn parent(&self, d: DeclId) -> Option<DeclId> {
        // A concept template parameter's parent is the entity its
        // template-head templates (clang 22's DeclContext, P2841R7).
        if let Some(&o) = self.ast.templates.ttp_owner.get(d) {
            return Some(o);
        }
        if !self.anon.compat19
            && let Some(c) = self.member_like_friend_class(d)
        {
            return Some(c);
        }
        if self.unconstrained() && constrained_friend_class(self.ast, d).is_some() {
            return skip_linkage_scopes(self.ast, self.ast.decls.get(d).ctx());
        }
        enclosing_scope(self.ast, d)
    }

    /// The class of member-like constrained friend template `t`, one
    /// whose constraints name a parameter of the enclosing class template
    /// ([temp.friend]/9; clang `FriendConstraintRefersToEnclosingTemplate`):
    /// its name is `F`-prefixed, and from clang 20 on its template prefix
    /// is that class's (`_ZN1AIiEF1gIiEEiS0_T_Q1CIS2_E`; clang 19's is
    /// empty, `_ZNF1gIiEEi1AIiET_Q1CIS2_E`; WP-1146).
    fn member_like_friend_class(&self, t: DeclId) -> Option<DeclId> {
        if self.unconstrained() {
            return None;
        }
        let m = &self.ast.templates.member_like_friend;
        m.get(t).or_else(|| m.get(self.ast.first(t))).copied()
    }

    /// True if the specializations of function template `t` are
    /// member-like constrained friends ([temp.friend]/9; clang
    /// `isMemberLikeConstrainedFriend` of the specialization): the
    /// declaration they are instantiated from (the definition, else the
    /// latest declaration) is a friend with a trailing requires-clause.
    /// They take a nested name, even at namespace scope
    /// (`_ZN1gIiEEiT_1SQ1CIS0_E`). From clang 20 on the template's first
    /// declaration must be that friend too: a template declared at
    /// namespace scope first is not (WP-1146).
    fn member_like_spec(&self, t: DeclId) -> bool {
        let ast = self.ast;
        if self.unconstrained() {
            return false;
        }
        let Some(p) = ast.template_info(t).and_then(|i| i.pattern) else { return false };
        if !is_function_kind(ast.decls.get(p).kind()) {
            return false;
        }
        let pat = ast
            .definition(p)
            .filter(|&d| ast.decls.get(d).misc().is_definition())
            .unwrap_or_else(|| ast.latest(p));
        let friend = |d: DeclId| {
            ast.decls.lexical_ctx(d).is_some_and(|l| {
                is_record_kind(ast.decls.get(l).kind()) && ast.decls.get(d).ctx() != Some(l)
            })
        };
        friend(pat)
            && ast.templates.trailing_requires.contains(pat)
            && (self.anon.compat19 || friend(ast.first(p)))
    }

    /// The template and arguments of `d` when it is a class, function or
    /// variable template specialization.
    fn spec_of(&self, d: DeclId) -> Option<(DeclId, ArgListId)> {
        let (_, s) = self.ast.spec_info(d)?;
        Some((s.template, s.args))
    }

    /// The template and arguments of `d` when it is a template
    /// specialization or partial specialization (clang's `isTemplate`
    /// treats `ClassTemplatePartialSpecializationDecl` as a specialization
    /// of its primary template with its pattern arguments; WP-4383).
    fn spec_or_partial_of(&self, d: DeclId) -> Option<(DeclId, ArgListId)> {
        if let Some(s) = self.spec_of(d) {
            return Some(s);
        }
        let (_, p) = self.ast.partial_spec_info(d)?;
        Some((p.template, p.args))
    }

    fn is_std(&self, ns: DeclId) -> bool {
        is_std_namespace(self.ast, ns)
    }

    /// The Itanium standard abbreviation of `d` ([abi:mangling.compression],
    /// clang `mangleStandardSubstitution`), never itself a substitution
    /// candidate: the class templates `::std::allocator` (`Sa`) and
    /// `::std::basic_string` (`Sb`), and the specializations
    /// `::std::basic_string<char, ::std::char_traits<char>,
    /// ::std::allocator<char>>` (`Ss`), `::std::basic_{i,o,io}stream<char,
    /// ::std::char_traits<char>>` (`Si`, `So`, `Sd`). Only entities declared
    /// directly in `::std` qualify: libstdc++'s `std::__cxx11::basic_string`
    /// is `NSt7__cxx1112basic_string...E`. A template attached to a named
    /// module gets none (clang's `getOwningModuleForLinkage` check):
    /// `StS_9allocatorIiE` in module `M`, not `SaIiE`.
    fn std_abbrev(&self, d: DeclId) -> Option<&'static str> {
        let ast = self.ast;
        if !self.parent(d).is_some_and(|p| self.is_std(p)) {
            return None;
        }
        let module_attached =
            |t: DeclId| ast.modules.active && ast.module_attachment(ast.first(t)).is_some();
        if ast.decls.get(d).kind() == DeclKind::ClassTemplate {
            if module_attached(d) {
                return None;
            }
            return match decl_name(ast, d).as_str() {
                "allocator" => Some("Sa"),
                "basic_string" => Some("Sb"),
                _ => None,
            };
        }
        let (t, args) = self.spec_of(d)?;
        if ast.decls.get(t).kind() != DeclKind::ClassTemplate || module_attached(t) {
            return None;
        }
        let (code, with_alloc) = match decl_name(ast, t).as_str() {
            "basic_string" => ("Ss", true),
            "basic_istream" => ("Si", false),
            "basic_ostream" => ("So", false),
            "basic_iostream" => ("Sd", false),
            _ => return None,
        };
        let args = ast.types.args(args);
        let ok = args.len() == if with_alloc { 3 } else { 2 }
            && self.is_char_arg(args[0].view())
            && self.is_std_char_spec(args[1].view(), "char_traits")
            && (!with_alloc || self.is_std_char_spec(args[2].view(), "allocator"));
        ok.then_some(code)
    }

    /// True if `a` is the type `char` (clang `isCharType`).
    fn is_char_arg(&self, a: ArgView) -> bool {
        let ArgView::Type(q) = a else { return false };
        matches!(
            self.ast.types.canonical_view(self.ast.types.canonical(q)),
            TypeView::Builtin(BuiltinType::Char)
        )
    }

    /// True if `a` is `::std::<name><char>` (clang `isCharSpecialization`).
    fn is_std_char_spec(&self, a: ArgView, name: &str) -> bool {
        let ArgView::Type(ty) = a else { return false };
        let Some(rec) = self.ast.types.as_record(ty) else { return false };
        let Some((tmpl, args)) = self.spec_of(rec) else { return false };
        self.parent(rec).is_some_and(|p| self.is_std(p))
            && !(self.ast.modules.active
                && self.ast.module_attachment(self.ast.first(tmpl)).is_some())
            && decl_name(self.ast, tmpl) == name
            && matches!(self.ast.types.args(args), [c] if self.is_char_arg(c.view()))
    }

    // Standard abbreviations still name the namespace. Ss/Si/So/Sd
    // additionally encode the template and its fixed class arguments
    // without sending those through the ordinary template argument walk.
    fn visit_std(&mut self, d: DeclId, abbreviated: bool) {
        if self.anon.trace.is_none() {
            return;
        }
        if let Some(ns) = self.parent(d) {
            self.anon.visit(ns);
        }
        if abbreviated && let Some((t, args)) = self.spec_of(d) {
            self.anon.visit(t);
            for arg in self.ast.types.args(args) {
                if let ArgView::Type(q) = arg.view()
                    && let Some(r) = self.ast.types.as_record(q)
                {
                    self.anon.visit(r);
                    if let Some((template, _)) = self.spec_of(r) {
                        self.anon.visit(template);
                    }
                }
            }
        }
    }

    /// Writes `d`'s standard abbreviation, if it has one.
    fn try_std_abbrev(&mut self, d: DeclId) -> bool {
        self.anon.visit(d);
        match self.std_abbrev(d) {
            Some(code) => {
                self.visit_std(d, true);
                self.out.push_str(code);
                true
            }
            None => false,
        }
    }

    // ---- encodings -----------------------------------------------------

    /// <encoding> ::= <name> <bare-function-type> | <name>
    fn encoding(&mut self, d: DeclId, v: Structor) {
        self.anon.visit(d);
        let ast = self.ast;
        let n = ast.decls.get(d);
        let is_fn = is_function_kind(n.kind());
        if is_fn && ((is_extern_c(ast, d) && !ast.is_overloadable(d)) || is_main_name(ast, d)) {
            // Unmangled functions appear in local names by source name only.
            if is_c_specialization(ast, d) {
                self.anon.note_divergence();
            }
            self.source_name(&decl_name(ast, d));
            return;
        }
        let first = ast.first(d);
        if self.encoding_stack.contains(&first) || self.encoding_stack.len() >= 128 {
            self.anon.unresolved();
            self.cycle_hit = true;
            return;
        }
        self.encoding_stack.push(first);
        if is_fn {
            self.anon.note_function(ast, d);
        }
        let saved_extra = self.extra_tags.take();
        if is_fn {
            // Implicit tags: those of the return type that the name and
            // bare function type do not mention (clang
            // `mangleFunctionEncoding`, `makeFunctionReturnTypeTags`).
            let ret = self.return_type_tags(d);
            if !ret.is_empty() {
                let used = self.trial_tags(|m| m.function_encoding(d, v));
                self.set_extra_tags(d, &ret, &used);
            }
            self.function_encoding(d, v);
        } else {
            // A variable's implicit tags come from its type (clang
            // `mangleName(GlobalDecl)`, `makeVariableTypeTags`).
            let tys = self.variable_type_tags(d);
            if !tys.is_empty() {
                let used = self.trial_tags(|m| m.name(d, v));
                self.set_extra_tags(d, &tys, &used);
            }
            self.name(d, v);
        }
        self.extra_tags = saved_extra;
        self.encoding_stack.pop();
    }

    /// True if `d` is an init-capture variable of a lambda whose call
    /// operator is currently being encoded on [`Self::encoding_stack`].
    ///
    /// An init-capture's semantic context is its lambda's `operator()`, so
    /// encoding a reference to it inside that same `operator()`'s trailing
    /// requires-clause via `L <entity(d)> E` would re-enter `encoding`
    /// forever (WP-3926). It names the closure's member (`dtdefpT <name>`)
    /// instead, matching implicit-object member access.
    pub(super) fn is_own_init_capture(&self, d: DeclId) -> bool {
        if self.active_requires.is_empty() {
            return false;
        }
        let ast = self.ast;
        if ast.decls.get(d).kind() != DeclKind::Var {
            return false;
        }
        let Some(f) = ast.decls.get(d).ctx() else { return false };
        let f_first = ast.first(f);
        let in_active_requires = ast
            .templates
            .trailing_requires
            .get(f)
            .or_else(|| ast.templates.trailing_requires.get(f_first))
            .is_some_and(|r| self.active_requires.contains(r))
            || ast
                .described_template(f)
                .and_then(|t| self.head_requires(t))
                .is_some_and(|r| self.active_requires.contains(&r));
        if !in_active_requires
            && !self.encoding_stack.iter().any(|&enc| self.encodes_fn(enc, f_first))
        {
            return false;
        }
        let Some(c) = ast.decls.get(f).ctx() else { return false };
        let Some(l) = ast.closure_lambda(c) else { return false };
        ast.exprs.lambdas.get(l).captures.iter().any(|cap| cap.init && cap.var == Some(d))
    }

    /// Whether active encoding `enc` (a first declaration) is `target` (a
    /// first declaration), a specialization of `target`'s template, or
    /// instantiated from `target`.
    fn encodes_fn(&self, enc: DeclId, target: DeclId) -> bool {
        let ast = self.ast;
        let matches_chain = |mut cur: DeclId| {
            for _ in 0..64 {
                if cur == target {
                    return true;
                }
                let Some(next) = ast.instantiated_from(cur) else { break };
                let next = ast.first(next);
                if next == cur {
                    break;
                }
                cur = next;
            }
            false
        };
        if matches_chain(enc) {
            return true;
        }
        if let Some((t, _)) = self.spec_of(enc)
            && let Some(p) = ast.template_info(t).and_then(|i| i.pattern)
            && matches_chain(ast.first(p))
        {
            return true;
        }
        false
    }

    /// <name> <bare-function-type> of function `d`.
    fn function_encoding(&mut self, d: DeclId, v: Structor) {
        // The name is mangled inside the function's prototype scope:
        // its template arguments, template-head requires-clause and
        // lambda signatures may name its parameters one function type
        // deep (clang `mangleFunctionEncoding`).
        let saved = self.fn_depth;
        self.fn_depth = (saved.0 + 1, false);
        let scope = self.class_scope_of(d);
        let saved_scope = std::mem::replace(&mut self.class_scope, scope);
        let enclosing = self.enclosing_records_of(d);
        let saved_enclosing = std::mem::replace(&mut self.enclosing_records, enclosing);
        let outer = self.bound_signature.take();
        if self.anon.trace.is_some()
            && self.ast.decls.get(d).ty().is_some_and(|q| !self.ast.types.is_dependent(q))
        {
            if let Some((t, _)) = self.spec_of(d) {
                if self.ast.template_info(t).is_some_and(|i| i.pattern.is_some()) {
                    self.anon.visit(t);
                    self.bound_signature = Some(self.ast.first(d));
                }
            } else if self.ast.instantiated_from(d).is_some() {
                // Only a singleton variable-template lookup may use this
                // path, after checking the originating member and class.
                self.bound_signature = Some(self.ast.first(d));
            }
        }
        self.name(d, v);
        self.fn_depth = saved;
        self.enable_if_conds(d);
        let scope = self.ttp_scope_of(d);
        let saved = std::mem::replace(&mut self.ttp_scope, scope);
        self.bare_function_type(d);
        self.bound_signature = outer;
        self.ttp_scope = saved;
        self.enclosing_records = saved_enclosing;
        self.class_scope = saved_scope;
    }

    /// The template template parameters of `d`'s template and of the
    /// templates enclosing it, innermost first.
    fn ttp_scope_of(&self, d: DeclId) -> Vec<DeclId> {
        let ast = self.ast;
        let mut out = Vec::new();
        let mut cur = self.spec_of(d).map(|(t, _)| t);
        while let Some(t) = cur {
            if let Some(i) = ast.template_info(ast.first(t)) {
                let params = ast.templates.param_list(i.params).params;
                out.extend(
                    ast.lists
                        .iter::<DeclId>(params)
                        .filter(|&p| ast.decls.get(p).kind() == DeclKind::TemplateTemplateParm),
                );
            }
            cur = self.parent(t).filter(|&p| ast.template_info(ast.first(p)).is_some());
        }
        out
    }

    /// The class templates (and partial specializations) enclosing `d`,
    /// including pattern ancestors of instantiated member class templates.
    fn class_scope_of(&self, d: DeclId) -> Vec<ClassScopeEntry> {
        let ast = self.ast;
        let mut out = Vec::new();
        let mut cur = self.parent(d);
        while let Some(c) = cur {
            if ast.decls.get(c).kind() == DeclKind::CXXRecord {
                let first = ast.first(c);
                let partial = ast.partial_spec_info(first).or_else(|| {
                    ast.instantiated_from(first).and_then(|o| ast.partial_spec_info(ast.first(o)))
                });
                if let Some((_, ps)) = partial {
                    let key = ast.first(ps.partial);
                    let mut tmpl = ast.first(ps.template);
                    loop {
                        out.push(ClassScopeEntry {
                            template: tmpl,
                            partial_args: Some(ps.canonical),
                            key,
                        });
                        let Some(orig) = ast.instantiated_from(tmpl) else { break };
                        let orig = ast.first(orig);
                        if orig == tmpl {
                            break;
                        }
                        tmpl = orig;
                    }
                } else if let Some(t) =
                    self.spec_of(first).map(|s| s.0).or(ast.described_template(first))
                {
                    let mut tmpl = ast.first(t);
                    loop {
                        out.push(ClassScopeEntry { template: tmpl, partial_args: None, key: tmpl });
                        let Some(orig) = ast.instantiated_from(tmpl) else { break };
                        let orig = ast.first(orig);
                        if orig == tmpl {
                            break;
                        }
                        tmpl = orig;
                    }
                }
            }
            cur = self.parent(c);
        }
        out
    }

    /// The `CXXRecord`s enclosing `d` (their first declarations), along with
    /// any template pattern each enclosing specialization or member class was
    /// instantiated from. Includes the lexical enclosing class of a friend
    /// function (or friend function template specialization) whose semantic
    /// parent is a namespace, because clang's `computeDeclContext` sees the
    /// enclosing class while parsing the friend's constraints (WP-4303,
    /// WP-4351).
    fn enclosing_records_of(&self, d: DeclId) -> Vec<DeclId> {
        let ast = self.ast;
        let mut out = Vec::new();
        let mut push_chain = |start: Option<DeclId>| {
            let mut cur = start;
            while let Some(c) = cur {
                if ast.decls.get(c).kind() == DeclKind::CXXRecord {
                    let mut r = ast.first(c);
                    loop {
                        if !out.contains(&r) {
                            out.push(r);
                        }
                        let next = ast.instantiated_from(r).or_else(|| {
                            self.spec_of(r)
                                .and_then(|(t, _)| ast.template_info(ast.first(t)))
                                .and_then(|i| i.pattern)
                        });
                        let Some(p) = next.map(|x| ast.first(x)).filter(|&x| x != r) else {
                            break;
                        };
                        r = p;
                    }
                }
                cur = self.parent(c);
            }
        };
        push_chain(self.parent(d));
        let friend_lex = |decl: DeclId| {
            ast.decls.lexical_ctx(decl).filter(|&l| ast.decls.get(l).kind() == DeclKind::CXXRecord)
        };
        let lex = friend_lex(d).or_else(|| ast.definition(d).and_then(friend_lex)).or_else(|| {
            let (t, _) = self.spec_of(d)?;
            let pat = ast.template_info(t).and_then(|i| i.pattern);
            pat.and_then(|p| {
                let def = ast
                    .definition(p)
                    .filter(|&x| ast.decls.get(x).misc().is_definition())
                    .unwrap_or_else(|| ast.latest(p));
                friend_lex(def).or_else(|| friend_lex(p))
            })
            .or_else(|| friend_lex(t))
        });
        if lex.is_some() {
            push_chain(lex);
        }
        out
    }

    /// The enclosing [`ClassScopeEntry`] whose current instantiation `q` is:
    /// `X<P...>` for `X`'s own parameters `P` (or a partial specialization's
    /// own canonical arguments). Single injected-class-name detection path
    /// shared by constraints, dependent template names, and dependent-base
    /// qualifier checks (WP-4303, WP-4384).
    pub(super) fn matching_class_scope(&self, q: QualType) -> Option<ClassScopeEntry> {
        if self.class_scope.is_empty() {
            return None;
        }
        let ast = self.ast;
        if !ast.types.effective_quals(q).is_empty() {
            return None;
        }
        let TypeView::TemplateSpecialization { name, args, .. } = ast.types.canonical_view(q)
        else {
            return None;
        };
        let n = ast.types.canonical_template_name(name);
        let TemplateName::Template(t) = ast.types.template_name_view(n) else { return None };
        let t = ast.first(t);
        for &entry in &self.class_scope {
            if entry.template != t {
                continue;
            }
            if let Some(pa) = entry.partial_args {
                if ast.types.canonical_args(args) == pa {
                    return Some(entry);
                }
                continue;
            }
            let Some(info) = ast.template_info(t) else { continue };
            let params: Vec<DeclId> =
                ast.lists.iter::<DeclId>(ast.templates.param_list(info.params).params).collect();
            let arg_slice = ast.types.args(args);
            if params.len() == arg_slice.len()
                && params.iter().zip(arg_slice).all(|(&p, a)| self.is_own_param_arg(p, a.view()))
            {
                return Some(entry);
            }
        }
        None
    }

    /// The class template `t` enclosing the current function when `q` is
    /// `t<P...>` for `t`'s own parameters `P` (the current instantiation).
    fn enclosing_injected_template(&self, q: QualType) -> Option<DeclId> {
        self.matching_class_scope(q).map(|e| e.template)
    }

    /// The class template (or partial specialization) in
    /// [`Mangler::class_scope`] whose injected-class-name `q` is: `X<P...>`
    /// for its own parameters `P` (or a partial specialization's own
    /// arguments), inside a constraint.
    pub(super) fn injected_template(&self, q: QualType) -> Option<DeclId> {
        if !self.real_depth {
            return None;
        }
        self.matching_class_scope(q).map(|e| e.key)
    }

    /// Whether `a` is template parameter `p` itself (`T...` for a pack).
    fn is_own_param_arg(&self, p: DeclId, arg: ArgView) -> bool {
        let ast = self.ast;
        let Some(parm) = ast.template_parm(p) else { return false };
        let (depth, index) = (u32::from(parm.depth), u32::from(parm.index));
        let is_parm = |q: QualType| match ast.types.canonical_view(q) {
            TypeView::CanonTemplateTypeParm { depth: dd, index: ii, .. } => {
                dd == depth && ii == index
            }
            _ => false,
        };
        let expansion = |q: QualType| match ast.types.canonical_view(q) {
            TypeView::PackExpansion { pattern, .. } => is_parm(pattern),
            _ => false,
        };
        match arg {
            ArgView::Type(q) if parm.pack => expansion(q),
            ArgView::Type(q) => is_parm(q),
            ArgView::Pack(list) => {
                parm.pack
                    && matches!(ast.types.args(list), [one]
                        if !matches!(one.view(), ArgView::Pack(_))
                            && self.is_own_param_arg(p, one.view()))
            }
            ArgView::Template(name) => matches!(
                ast.types.template_name_view(ast.types.canonical_template_name(name)),
                TemplateName::CanonTemplateTemplateParm { depth: dd, index: ii, .. }
                    if dd == depth && ii == index
            ),
            ArgView::Profile(pr) | ArgView::Expr { profile: Some(pr), .. } => ast
                .types
                .profile_expr(pr)
                .is_some_and(|e| self.is_nttp_ref(e, depth, index, parm.pack)),
            ArgView::Expr { expr, profile: None } => {
                self.is_nttp_ref(expr, depth, index, parm.pack)
            }
            _ => false,
        }
    }

    /// Whether `e` names the non-type template parameter at `(d, i)`
    /// (`N`), or expands it when `pack` (`N...`).
    fn is_nttp_ref(&self, e: ExprId, d: u32, i: u32, pack: bool) -> bool {
        let ex = &self.ast.exprs;
        let mut e = e;
        let mut expanded = false;
        for _ in 0..16 {
            match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                    e = ex.operand(e);
                }
                ExprKind::PackExpansionExpr if pack && !expanded => {
                    expanded = true;
                    e = ex.operand(e);
                }
                ExprKind::DeclRefExpr => {
                    let r = ex.decl(e);
                    return expanded == pack
                        && self.ast.decls.get(r).kind() == DeclKind::NonTypeTemplateParm
                        && self
                            .ast
                            .template_parm(r)
                            .is_some_and(|y| u32::from(y.depth) == d && u32::from(y.index) == i);
                }
                _ => return false,
            }
        }
        false
    }

    /// The template head of the template template parameter at
    /// `(depth, index)` in [`Mangler::ttp_scope`].
    fn ttp_head(&self, depth: u32, index: u32) -> Option<TemplateParamListId> {
        let ast = self.ast;
        self.ttp_scope.iter().find_map(|&p| {
            let x = ast.template_parm(p)?;
            (u32::from(x.depth) == depth && u32::from(x.index) == index)
                .then_some(x.params)
                .flatten()
        })
    }

    /// `Ua9enable_ifI <template-arg>* E`: the conditions of the
    /// `enable_if` attributes of function `d` in declaration order, each
    /// mangled as a template argument inside the function's prototype
    /// scope, so overloads distinguished only by them get distinct names
    /// (clang `mangleFunctionEncodingBareType`; spec/sema-overload.md
    /// §4.3). The diagnostic message is not mangled.
    fn enable_if_conds(&mut self, d: DeclId) {
        let conds: Vec<ExprId> = crate::layout::props::attrs(self.ast, d)
            .filter(|a| a.kind == AttrKind::ENABLE_IF)
            .filter_map(|a| ExprId::from_raw(a.a))
            .collect();
        if conds.is_empty() {
            return;
        }
        let saved = self.fn_depth;
        self.fn_depth = (saved.0 + 1, false);
        self.out.push_str("Ua9enable_ifI");
        for c in conds {
            self.template_arg_expr(Some(c));
        }
        self.out.push('E');
        self.fn_depth = saved;
    }

    // ---- implicit ABI tags -----------------------------------------------

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            out: self.out.len(),
            subs: self.subs.len(),
            modnames: self.modnames.len(),
            const_arrays: self.const_arrays.len(),
            used: self.used_tags.len(),
            emitted: self.emitted_tags.len(),
            fn_depth: self.fn_depth,
        }
    }

    fn restore(&mut self, s: &Snapshot) {
        self.out.truncate(s.out);
        self.subs.truncate(s.subs);
        self.modnames.truncate(s.modnames);
        self.const_arrays.truncate(s.const_arrays);
        self.used_tags.truncate(s.used);
        self.emitted_tags.truncate(s.emitted);
        self.fn_depth = s.fn_depth;
    }

    /// Runs `f` as a trial with derived tags disabled and returns the
    /// sorted, unique tags it used; the mangler's state is restored
    /// afterwards (clang mangles into a copy of itself whose
    /// `AbiTagsRoot` starts empty).
    fn trial_tags(&mut self, f: impl FnOnce(&mut Self)) -> Vec<&'a str> {
        let snap = self.snapshot();
        // Keep even an empty trial's visits. A later move can add an
        // implicit tag to a previously untagged type.
        self.trials += 1;
        let extra = self.extra_tags.take();
        f(self);
        let mut tags = self.used_tags[snap.used..].to_vec();
        self.restore(&snap);
        self.trials -= 1;
        self.extra_tags = extra;
        tags.sort_unstable();
        tags.dedup();
        tags
    }

    fn at_position(&mut self, position: NamePosition, encode: impl FnOnce(&mut Self)) {
        if let Some(trace) = &mut self.anon.trace
            && trace.position.is_none()
        {
            trace.position = Some(position);
            encode(self);
            if let Some(trace) = &mut self.anon.trace {
                trace.position = None;
            }
        } else {
            encode(self);
        }
    }

    /// The tags type `q` uses when mangled at this point (clang's
    /// throwaway `TrackReturnTypeTags` / `TrackVariableType` mangler).
    fn type_tags(&mut self, q: QualType, result: bool) -> Vec<&'a str> {
        self.trial_tags(|m| {
            if result {
                m.fn_depth = (m.fn_depth.0 + 1, true);
            }
            let role = if result { NamePosition::ResultTags } else { NamePosition::VariableTags };
            m.at_position(role, |m| m.ty(q));
        })
    }

    /// Whether the module has any `abi_tag` attribute.
    fn has_abi_tags(&mut self) -> bool {
        let ast = self.ast;
        !self.anon.untagged
            && *self.anon.abi_tags.get_or_insert_with(|| ast.attrs.has_kind(AttrKind::ABI_TAG))
    }

    /// The tags of the return type of function `d` (none while derived
    /// tags are disabled, and none for an unmangled function).
    fn return_type_tags(&mut self, d: DeclId) -> Vec<&'a str> {
        let ast = self.ast;
        if self.trials > 0 || (!self.has_abi_tags() && self.anon.trace.is_none()) {
            return Vec::new();
        }
        let Some(ty) = ast.decls.get(d).ty() else { return Vec::new() };
        let Some(ret) = ast.types.proto(ast.types.canonical(ty)).map(FuncProto::ret) else {
            return Vec::new();
        };
        if !self.has_abi_tags() {
            trace_type_tags(self.ast, self.anon, ret, true);
            return Vec::new();
        }
        self.type_tags(ret, true)
    }

    /// The tags of the type of variable `d`.
    fn variable_type_tags(&mut self, d: DeclId) -> Vec<&'a str> {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if self.trials > 0
            || n.kind() != DeclKind::Var
            || (!self.has_abi_tags() && self.anon.trace.is_none())
            || ast.decls.decomp_bindings(d).is_some()
        {
            return Vec::new();
        }
        let Some(ty) = n.ty() else { return Vec::new() };
        if !self.has_abi_tags() {
            trace_type_tags(self.ast, self.anon, ty, false);
            return Vec::new();
        }
        self.type_tags(ty, false)
    }

    /// Records the implicit tags of `d`: `derived` (sorted, unique) less
    /// `used`.
    fn set_extra_tags(&mut self, d: DeclId, derived: &[&'a str], used: &[&'a str]) {
        let extra: Vec<&'a str> =
            derived.iter().copied().filter(|t| used.binary_search(t).is_err()).collect();
        if !extra.is_empty() {
            let t = self.spec_of(d).map_or(d, |(t, _)| t);
            self.extra_tags = Some(([d, t], extra));
        }
    }

    /// <bare-function-type> of function `d`; a function template
    /// specialization mangles its template's signature with the return
    /// type first.
    fn bare_function_type(&mut self, d: DeclId) {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        // An inheriting constructor has the inherited constructor's
        // signature (clang `mangleFunctionEncoding`).
        let d = ast.decls.inherited_ctor(d).unwrap_or(d);
        let mut src = d;
        let mut with_ret = false;
        let mut first_pat = None;
        if let Some((t, _)) = self.spec_of(d) {
            if let Some(p) = ast.template_info(t).and_then(|i| i.pattern) {
                first_pat = Some(p);
                // When the specialization recorded the specific redeclaration
                // of `p` visible at the point of specialization (e.g. a
                // pre-C++17 redeclaration whose parameter/return exception
                // specification differs, or a redeclaration with different
                // alias sugar), mangle that declaration's signature (WP-4238).
                src = ast
                    .spec_info(d)
                    .map(|(_, s)| s.from)
                    .filter(|&f| ast.first(f) == p)
                    .unwrap_or(p);
            }
            with_ret = !matches!(
                kind,
                DeclKind::CXXConstructor | DeclKind::CXXDestructor | DeclKind::CXXConversion
            );
        }
        let Some(ty) = ast.decls.get(src).ty() else { return };
        let ty = ast.types.desugar_top(ty);
        let Some(p) = ast.types.proto_of(ty.ty()).copied() else { return };
        let saved = self.fn_depth;
        // A local name can encode its containing function while another
        // function prototype is open. Keep that outer depth as clang does.
        self.fn_depth = (saved.0 + 1, true);
        if with_ret {
            self.at_position(NamePosition::Result, |m| m.ty(p.ret()));
        }
        self.fn_depth.1 = false;
        let params: Vec<QualType> = ast.types.params(&p).to_vec();
        if params.is_empty() && !p.variadic() {
            self.out.push('v');
        }
        // `pass_object_size(N)` is a vendor qualifier on the parameter
        // type (clang `mangleBareFunctionType`): `U17pass_object_size1`.
        let ps = ast.pass_object_size_params(src);
        for (i, q) in params.into_iter().enumerate() {
            self.at_position(NamePosition::Parameter, |m| m.ty(m.param_type(q)));
            if let Some(&(_, t, dynamic)) = ps.iter().find(|p| p.0 == i) {
                let a = if dynamic { "pass_dynamic_object_size" } else { "pass_object_size" };
                self.out.push('U');
                self.out.push_str(&(a.len() + 1).to_string());
                self.out.push_str(a);
                self.out.push_str(&t.to_string());
            }
        }
        self.fn_depth = saved;
        if p.variadic() {
            self.out.push('z');
        }
        // A trailing requires-clause (clang 18+, cxx-abi issue 24): the
        // template pattern's, or an instantiated member's (uninstantiated)
        // copy.
        let trailing = ast
            .templates
            .trailing_requires
            .get(src)
            .or_else(|| first_pat.and_then(|p| ast.templates.trailing_requires.get(p)))
            .or_else(|| ast.templates.trailing_requires.get(d));
        if let Some(&r) = trailing {
            self.requires_clause(r, true);
        }
    }

    /// The signature type of a parameter: top-level cv-qualifiers
    /// dropped without canonicalizing away instantiation-dependent sugar
    /// (WP-4211, WP-4238).
    fn param_type(&self, q: QualType) -> QualType {
        let c = self.ast.types.canonical(q);
        if self.ast.types.element(c).is_some() {
            return q;
        }
        let top = self.desugar_for_mangle(q);
        if top.quals_bits() != 0 { top.without_quals() } else { q }
    }

    // ---- names ---------------------------------------------------------

    /// <name> of an entity.
    fn name(&mut self, d: DeclId, v: Structor) {
        let ast = self.ast;
        if let Some(f) = enclosing_function(ast, d)
            && !in_local_class_closure(ast, d)
        {
            // <local-name> := Z <function encoding> E <entity name>
            self.out.push('Z');
            let (used, emitted) = (self.used_tags.len(), self.emitted_tags.len());
            let structors = self.scope_structors();
            let saved = std::mem::replace(&mut self.structors, structors);
            self.encoding(f, Structor::Complete);
            self.structors = saved;
            // Tags used implicitly (from namespaces) by the encoding are
            // not available to the entity; the written ones are (clang
            // `mangleLocalName`'s `LocalAbiTags`).
            let written = self.emitted_tags[emitted..].to_vec();
            self.used_tags.truncate(used);
            self.used_tags.extend(written);
            self.out.push('E');
            self.default_arg_discriminator(d, f);
            self.name_in(d, v, Some(f));
            // [<discriminator>] of the entity directly in `f` (clang
            // `mangleLocalName`): a named local class or enumeration
            // after the first of its name in `f`.
            let mut r = d;
            while let Some(c) = effective_ctx(ast, r)
                && c != f
            {
                r = c;
            }
            let r = ast.first(r);
            if local_tag_key(ast, r).is_some() {
                let i = self.anon.local_tag(ast, r);
                push_discriminator(&mut self.out, i);
            } else if !self.is_suppressed_anon_tag(r)
                && ast.decls.typedef_for_anon(r).is_some()
                && unnamed_tag_ctx(ast, r).is_some()
            {
                let i = self.anon.unnamed_tag(ast, r);
                push_discriminator(&mut self.out, i);
            }
            return;
        }
        self.name_in(d, v, None);
    }

    /// `d [<number>] _` when local entity `d` of function `f` is (in) a
    /// closure type created in the default argument of `f`'s parameter
    /// counted `<number>` + 2 from the last (clang `mangleLocalName`).
    fn default_arg_discriminator(&mut self, d: DeclId, f: DeclId) {
        let ast = self.ast;
        let mut c = Some(d);
        while let Some(x) = c
            && x != f
        {
            if let Some(p) = closure_param_ctx(ast, x) {
                let params: Vec<DeclId> = ast
                    .decls
                    .function(f)
                    .map(|fd| ast.lists.iter::<DeclId>(fd.params).collect())
                    .unwrap_or_default();
                let idx = params.iter().position(|&q| q == p).unwrap_or(0);
                let num = params.len().saturating_sub(idx);
                self.out.push('d');
                if num > 1 {
                    self.out.push_str(&(num - 2).to_string());
                }
                self.out.push('_');
                return;
            }
            c = effective_ctx(ast, x);
        }
    }

    /// The variable or data member whose initializer created closure type
    /// `d`, which prefixes its name (`<closure-prefix>`, clang
    /// `getClosurePrefix`).
    fn closure_prefix_decl(&self, d: DeclId) -> Option<DeclId> {
        if self.anon.is_gnu() {
            return self.anon.gnu_closure(self.ast, d)?.owner;
        }
        let l = self.ast.closure_lambda(d)?;
        let c = self.ast.exprs.lambdas.get(l).mangling.context?;
        matches!(self.ast.decls.get(c).kind(), DeclKind::Var | DeclKind::Field).then_some(c)
    }

    /// <closure-prefix> ::= [ <prefix> ] <unqualified-name> M
    ///                  ::= <template-prefix> <template-args> M, a
    /// substitution candidate.
    fn closure_prefix(&mut self, c: DeclId, stop: Option<DeclId>) {
        let key = Sub::Decl(self.ast.first(c));
        if self.try_sub(key) {
            return;
        }
        if let Some((t, args)) = self.spec_or_partial_of(c) {
            // A variable template specialization: <template-prefix>
            // <template-args> (clang `mangleClosurePrefix`).
            self.template_prefix(t, stop, Structor::Complete);
            self.at_position(NamePosition::Name, |m| m.template_args_of(t, args));
        } else {
            if let Some(p) = self.parent(c) {
                self.prefix(p, stop);
            }
            if self.anon.is_gnu() {
                self.l_prefix(c);
            }
            self.unqualified(c, Structor::Complete);
        }
        self.closure_prefix_end(c);
        self.subs.push(key);
    }

    /// The name of `d` relative to `stop` (the enclosing function of a
    /// local entity, or the translation unit).
    fn name_in(&mut self, d: DeclId, v: Structor, stop: Option<DeclId>) {
        self.anon.visit(d);
        if let Some(c) = self.closure_prefix_decl(d) {
            // A closure needs a nested name even at namespace scope.
            self.out.push('N');
            self.closure_prefix(c, stop);
            self.unqualified(d, v);
            self.out.push('E');
            return;
        }
        let parent = self.parent(d);
        let at_top = parent.is_none_or(|p| {
            Some(p) == stop || self.ast.decls.get(p).kind() == DeclKind::TranslationUnit
        });
        let spec = self.spec_or_partial_of(d);
        let member_like = spec.is_some_and(|(t, _)| self.member_like_spec(t));
        if !member_like && (at_top || parent.is_some_and(|p| self.is_std(p))) {
            // <unscoped-name> / <unscoped-template-name> <template-args>
            let std = !at_top;
            if let Some((t, args)) = spec {
                self.unscoped_template(t, std);
                self.at_position(NamePosition::TemplateArgument, |m| m.template_args_of(t, args));
            } else {
                if std {
                    self.visit_std(d, false);
                    self.out.push_str("St");
                }
                self.l_prefix(d);
                self.unqualified(d, v);
            }
            return;
        }
        // <nested-name>
        self.out.push('N');
        self.method_quals(d);
        if let Some((t, args)) = spec {
            self.template_prefix(t, stop, v);
            self.at_position(NamePosition::TemplateArgument, |m| m.template_args_of(t, args));
        } else {
            self.prefix(parent.expect("nested name has a parent"), stop);
            self.l_prefix(d);
            self.unqualified(d, v);
        }
        self.out.push('E');
    }

    /// `L` for an internal-linkage name at namespace scope outside an
    /// unnamed namespace (clang `isInternalLinkageDecl`). Returns whether
    /// `L` was written.
    fn l_prefix(&mut self, d: DeclId) -> bool {
        self.no_marker |= self.ast.has_internal_linkage_attr(self.ast.first(d));
        if internal_by_storage(self.ast, d)
            && !in_anon_ns(self.ast, d)
            && self.ast.decls.decomp_bindings(d).is_none()
            && anon_union_var_field(self.ast, d).is_none()
        {
            if self.ast.decls.get(d).name().as_ident().is_none() {
                // clang marks identifiers only.
                self.anon.note_divergence();
            }
            self.out.push('L');
            true
        } else {
            false
        }
    }

    /// The cv- and ref-qualifiers (and `H` for an explicit object
    /// parameter) of a member function's nested name.
    fn method_quals(&mut self, d: DeclId) {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if !matches!(n.kind(), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            return;
        }
        if ast.decls.function(d).is_some_and(|f| f.spec.has_explicit_object()) {
            self.out.push('H');
            return;
        }
        let Some(p) = n.ty().and_then(|t| ast.types.proto(ast.types.canonical(t))) else { return };
        let info = p.info();
        // clang's `mangleNestedName` writes a method's `const` and
        // `volatile` only: `void T::f() __restrict` is `_ZN1T1fEv` (the
        // member-pointer type keeps `r`: `M1TrFvvE`).
        let q = info.this_quals();
        if q.is_volatile() {
            self.out.push('V');
        }
        if q.is_const() {
            self.out.push('K');
        }
        match info.ref_qual() {
            RefQual::LValue => self.out.push('R'),
            RefQual::RValue => self.out.push('O'),
            RefQual::None => {}
        }
    }

    /// <prefix> for context `dc` (a namespace or class), using and
    /// recording substitutions; nothing for the translation unit or
    /// `stop`.
    fn prefix(&mut self, dc: DeclId, stop: Option<DeclId>) {
        let ast = self.ast;
        let k = ast.decls.get(dc).kind();
        if Some(dc) == stop || k == DeclKind::TranslationUnit {
            return;
        }
        if matches!(k, DeclKind::LinkageSpec | DeclKind::Export) {
            if let Some(p) = self.parent(dc) {
                self.prefix(p, stop);
            }
            return;
        }
        if self.is_std(dc) {
            self.anon.visit(dc);
            self.out.push_str("St");
            return;
        }
        if self.try_std_abbrev(dc) {
            return;
        }
        let key = Sub::Decl(ast.first(dc));
        if self.try_sub(key) {
            return;
        }
        if let Some((t, args)) = self.spec_or_partial_of(dc) {
            self.template_prefix(t, stop, Structor::Complete);
            self.at_position(NamePosition::Name, |m| m.template_args_of(t, args));
        } else {
            if let Some(c) = self.closure_prefix_decl(dc) {
                self.closure_prefix(c, stop);
            } else if let Some(p) = self.parent(dc) {
                self.prefix(p, stop);
            }
            // A class with clang `internal_linkage`.
            self.l_prefix(dc);
            self.unqualified(dc, Structor::Complete);
        }
        self.subs.push(key);
    }

    /// <template-prefix> of template `t` within a nested name.
    /// `v` is the structor variant of a constructor template
    /// specialization (`C1`/`C2`). The template's own internal linkage at
    /// namespace scope gives the name its `L` ([`Self::template_l_prefix`]).
    fn template_prefix(&mut self, t: DeclId, stop: Option<DeclId>, v: Structor) {
        if self.try_std_abbrev(t) {
            return;
        }
        let key = Sub::Template(self.ast.first(t));
        if self.try_sub(key) {
            return;
        }
        if let Some(p) = self.parent(t) {
            self.prefix(p, stop);
        }
        // A nested template name takes no implicit tags (clang's
        // `mangleTemplatePrefix` is not passed them; an unscoped one is).
        let extra = self.extra_tags.take();
        let internal_l = self.template_l_prefix(t);
        self.unqualified_with_module(t, v, !internal_l);
        self.extra_tags = extra;
        self.subs.push(key);
    }

    /// <unscoped-template-name> of template `t` (`St`-prefixed in `std`;
    /// `L`-prefixed when the template has internal linkage,
    /// [`Self::template_l_prefix`]).
    fn unscoped_template(&mut self, t: DeclId, std: bool) {
        if self.try_std_abbrev(t) {
            return;
        }
        let key = Sub::Template(self.ast.first(t));
        if self.try_sub(key) {
            return;
        }
        if std {
            self.visit_std(t, false);
            self.out.push_str("St");
        }
        // g++ marks an internal template in a <nested-name> only.
        let internal_l = !self.anon.is_gnu() && self.template_l_prefix(t);
        self.unqualified_with_module(t, Structor::Complete, !internal_l);
        self.subs.push(key);
    }

    /// `L` for template `t` when its templated declaration has internal
    /// linkage at namespace scope outside an unnamed namespace (clang
    /// `mangleTemplatePrefix` passes the template itself to
    /// `isInternalLinkageDecl`, WP-603): every specialization of a
    /// `static` (or `internal_linkage`) template is `L`, an explicit
    /// specialization (`_ZL2vtIlE`) and a closure in a variable
    /// template's initializer (`_ZNKL2laIiEMUliE_clEi`) included. A
    /// `const` variable template keeps external linkage (CWG2387; clang
    /// `getLVForNamespaceScopeDecl` skips the `const` rule for templates):
    /// `_Z3cvtIlE`. Returns whether `L` was written.
    fn template_l_prefix(&mut self, t: DeclId) -> bool {
        let Some(p) = self.ast.template_info(t).and_then(|i| i.pattern) else { return false };
        let ast = self.ast;
        let first = ast.first(p);
        if ast.decls.get(first).kind() == DeclKind::Var {
            self.no_marker |= ast.has_internal_linkage_attr(first);
            let internal = ast.has_internal_linkage_attr(first)
                || ast.decls.var(first).is_some_and(|v| v.spec.storage() == VarStorage::Static);
            if internal && is_file_context(ast, first) && !in_anon_ns(ast, first) {
                self.out.push('L');
                return true;
            }
            return false;
        }
        self.l_prefix(p)
    }

    /// <unqualified-name>: operator, constructor, destructor, conversion
    /// or literal-operator names, else the <source-name>.
    fn unqualified(&mut self, d: DeclId, v: Structor) {
        self.unqualified_with_module(d, v, true);
    }

    fn unqualified_with_module(&mut self, d: DeclId, v: Structor, emit_module: bool) {
        self.anon.visit(d);
        if emit_module {
            self.module_prefix(d);
        }
        if self.constrained_friend_scope(d).is_some() || self.member_like_friend_class(d).is_some()
        {
            self.out.push('F');
        }
        self.unqualified_untagged(d, v);
        self.write_abi_tags(d);
    }

    /// <abi-tags> after the unqualified name of `d` (clang `writeAbiTags`,
    /// `AbiTagState::write`): its own tags plus the implicit ones of the
    /// entity being encoded, sorted. A namespace's tags are used but
    /// never written: `std::__cxx11` is `St7__cxx11`, and the tag reaches
    /// other names only implicitly, through a type that mentions it.
    fn write_abi_tags(&mut self, d: DeclId) {
        let ast = self.ast;
        if self.untagged == Some(d) || self.anon.untagged {
            return;
        }
        if ast.decls.get(d).kind() == DeclKind::Namespace {
            // Only the first definition's tags count: a reopening's are
            // not merged (clang reads the canonical declaration).
            let own = crate::layout::props::attrs(ast, ast.first(d))
                .find(|a| a.kind == AttrKind::ABI_TAG)
                .map(|a| ast.symbols().as_str(kiln_source::symbol::Symbol::from_index(a.a)));
            self.used_tags.extend(own.into_iter().flat_map(|t| t.split(',')));
            return;
        }
        // A trial's text is thrown away.
        let noted = self.trials == 0;
        let ordinal = match &mut self.anon.facts {
            Some(f) if noted => {
                f.names += 1;
                f.names - 1
            }
            _ => 0,
        };
        let own = abi_tags(ast, d);
        let extra = match &self.extra_tags {
            Some((ds, _)) if ds.contains(&d) => self.extra_tags.take().map(|(_, e)| e),
            _ => None,
        };
        if own.is_none() && extra.is_none() {
            return;
        }
        let mut list: Vec<&'a str> = own.into_iter().flat_map(|t| t.split(',')).collect();
        list.extend(extra.into_iter().flatten());
        list.sort_unstable();
        list.dedup();
        for t in list {
            if noted && let Some(f) = &mut self.anon.facts {
                f.abi_tags.push((ordinal, t.to_owned()));
            }
            self.used_tags.push(t);
            self.emitted_tags.push(t);
            self.out.push('B');
            self.source_name(t);
        }
    }

    /// `[<module-name>]` before the unqualified name of a namespace-scope
    /// entity with linkage attached to a named module (clang
    /// `mangleModuleName`; spec/modules.md §7). Partitions do not appear.
    fn module_prefix(&mut self, d: DeclId) {
        let ast = self.ast;
        if !ast.modules.active
            || !(is_file_context(ast, d) || ast.is_block_scope_extern(d))
            || ast
                .closure_lambda(d)
                .is_some_and(|l| ast.exprs.lambdas.get(l).mangling.context.is_some())
            || ast.decls.get(d).kind() == DeclKind::Namespace
        {
            return;
        }
        let first = ast.first(d);
        let Some(m) = ast.module_attachment(first) else { return };
        // Entities with internal, unique-external, or no linkage (including
        // unnamed namespace-scope structs/unions/enums without a typedef name
        // for linkage, WP-4239, and functions/variables whose own type mentions
        // an anonymous-namespace or no-linkage type, WP-4144) carry no module
        // prefix. A template specialization checks the template's own pattern
        // rather than its template arguments, so `tf<Anon>` and `Box<decltype(u)>`
        // keep `W1m` while `tf_anon(T, Anon)` omits it, matching clang 19 and 22.
        let kind = ast.decls.get(first).kind();
        let internal = if matches!(kind, DeclKind::FunctionTemplate | DeclKind::VarTemplate) {
            has_internal_linkage(ast, first)
                || ast
                    .template_info(first)
                    .and_then(|i| i.pattern)
                    .is_some_and(|p| is_internal_symbol(ast, p))
        } else if matches!(kind, DeclKind::CXXRecord | DeclKind::Enum) {
            has_internal_linkage(ast, first) || !tag_externally_visible(ast, first)
        } else {
            is_internal_symbol(ast, first)
        };
        if internal {
            return;
        }
        self.module_name(m);
    }

    /// <module-name> ::= <module-name>? W <source-name> | <substitution>;
    /// every prefix is a substitution candidate.
    fn module_name(&mut self, name: &'a str) {
        if let Some(i) = self.modnames.iter().position(|&n| n == name)
            && self.try_sub(Sub::Module(i as u32))
        {
            return;
        }
        let last = match name.rsplit_once('.') {
            Some((p, l)) => {
                self.module_name(p);
                l
            }
            None => name,
        };
        self.out.push('W');
        self.source_name(last);
        let i = self.modnames.iter().position(|&n| n == name).unwrap_or_else(|| {
            self.modnames.push(name);
            self.modnames.len() - 1
        });
        self.subs.push(Sub::Module(i as u32));
    }

    fn unqualified_untagged(&mut self, d: DeclId, v: Structor) {
        let ast = self.ast;
        if self.anon.is_gnu() && is_closure_invoker(ast, d) {
            return self.source_name("_FUN");
        }
        let n = ast.decls.get(d);
        match ast.names.view(n.name()) {
            DeclNameView::Operator(op) => {
                let explicit = n
                    .ty()
                    .and_then(|t| ast.types.proto(ast.types.canonical(t)))
                    .map_or(0, |p| ast.types.params(p).len());
                // The implicit object parameter counts towards the arity
                // (static member operators are arity-independent).
                let implicit = n.kind() == DeclKind::CXXMethod
                    && ast.decls.function(d).is_some_and(|f| {
                        f.spec.storage() != FnStorage::Static && !f.spec.has_explicit_object()
                    });
                self.out.push_str(operator_code(op, explicit + usize::from(implicit)));
            }
            DeclNameView::Constructor(t) => {
                // An inheriting constructor ([class.inhctor.init]) is named
                // as the base constructor: `CI1`/`CI2` <base class name>.
                // clang `mangleCXXCtorType` mangles the base as a <name>,
                // not a <type>: the class itself is neither looked up in nor
                // added to the substitutions (only its prefixes are).
                if ast.decls.inheriting_ctor_shadow(d).is_some() {
                    self.out.push_str(match v {
                        Structor::Base if self.structors == StructorSpelling::Comdat => "CI5",
                        Structor::Base => "CI2",
                        _ => "CI1",
                    });
                    match ast.types.canonical_view(QualType::unqual(t)) {
                        TypeView::Record(base) => self.name(base, Structor::Complete),
                        _ => self.ty(QualType::unqual(t)),
                    }
                    // The inherited constructor template specialization's
                    // arguments follow (clang `mangleUnqualifiedName`'s
                    // `InheritedTemplateArgs`).
                    if let Some(bc) = ast.decls.inherited_ctor(d)
                        && let Some((_, args)) = self.spec_of(bc)
                    {
                        self.template_args(args);
                    }
                } else {
                    self.out.push_str(match v {
                        _ if self.structors == StructorSpelling::Unified => "C4",
                        Structor::Base if self.structors == StructorSpelling::Comdat => "C5",
                        Structor::Base => "C2",
                        _ => "C1",
                    });
                }
            }
            DeclNameView::Destructor(_) => self.out.push_str(match v {
                _ if self.structors == StructorSpelling::Unified => "D4",
                Structor::Complete => "D1",
                Structor::Base if self.structors == StructorSpelling::Comdat => "D5",
                Structor::Base => "D2",
                Structor::Deleting => "D0",
            }),
            DeclNameView::Conversion(q) => {
                self.out.push_str("cv");
                self.at_position(NamePosition::Name, |m| m.ty(q));
            }
            DeclNameView::LiteralOperator(s) => {
                self.out.push_str("li");
                let s = ast.symbols().as_str(s).to_owned();
                self.source_name(&s);
            }
            _ => {
                if n.kind() == DeclKind::Namespace && is_anon_ns(ast, d) {
                    self.source_name("_GLOBAL__N_1");
                    return;
                }
                self.anon.note_tag(ast, d);
                let suppressed = self.is_suppressed_anon_tag(d)
                    && ast.decls.typedef_for_anon(ast.first(d)).is_some();
                let nm = if suppressed { String::new() } else { decl_name(ast, d) };
                if let Some(dc) = crate::mangle_decomp::decomposition_name(ast, d) {
                    self.out.push_str(&dc);
                } else if nm.is_empty()
                    && let Some(l) = ast.closure_lambda(d)
                {
                    self.closure_name(d, l);
                } else if nm.is_empty()
                    && let Some(f) = anon_union_var_field(ast, d)
                {
                    // A variable of anonymous union type is named by the
                    // union's first named data member (clang
                    // `mangleUnqualifiedName`, no `L`).
                    let fname = decl_name(ast, f);
                    self.source_name(&fname);
                } else if nm.is_empty() && !tag_externally_visible(ast, ast.first(d)) {
                    // One without linkage (at namespace scope, in an
                    // unnamed namespace, or in a class or function without
                    // linkage) has no mangling number: clang's `$_N`
                    // (`mangleUnqualifiedName` checks `isExternallyVisible`
                    // first), not `Ut_`, which two of them would share.
                    self.anon_struct_id(d);
                } else if nm.is_empty() {
                    // An unnamed class or enumeration without a typedef
                    // name for linkage: `Ut [ <number> ] _`, the n-th
                    // (from 2) of its scope numbered `n - 2`.
                    match self.anon.unnamed_tag(ast, d) {
                        0 => self.out.push_str("Ut_"),
                        i => {
                            self.out.push_str("Ut");
                            self.out.push_str(&(i - 1).to_string());
                            self.out.push('_');
                        }
                    }
                } else if is_regcall_fn(ast, d) {
                    // clang `mangleUnqualifiedName`: a `regcall` function's
                    // identifier is prefixed `__regcall3__` (WP-808).
                    self.source_name(&format!("__regcall3__{nm}"));
                } else {
                    self.source_name(&nm);
                }
            }
        }
    }

    /// The name of closure type `d` of lambda `l`: `<closure-type-name> ::=
    /// Ul <lambda-sig> E [ <number> ] _` when it has a mangling number, else
    /// clang's `$_N` ([`AnonIds`]).
    fn closure_name(&mut self, d: DeclId, l: kiln_ast::ids::LambdaId) {
        let ast = self.ast;
        let data = ast.exprs.lambdas.get(l);
        let gnu = self.anon.gnu_closure(ast, d);
        let number = gnu.map_or(data.mangling.number, |g| g.number);
        if gnu.is_none() && self.anon.is_gnu() {
            self.anon.note_divergence();
        }
        if number == 0 {
            self.anon.unresolved();
            self.anon_struct_id(d);
            return;
        }
        self.anon.visit(d);
        if data.mangling.context.is_none() && gnu.is_none() {
            self.anon.note_closure(ast, d, number);
        }
        self.out.push_str("Ul");
        self.lambda_sig(data.call_op);
        self.out.push('E');
        if number > 1 {
            self.out.push_str(&(number - 2).to_string());
        }
        self.out.push('_');
    }

    /// clang's `$_N` name of an unnamed class or closure type `d` that has
    /// no mangling number ([`AnonIds`]).
    fn anon_struct_id(&mut self, d: DeclId) {
        let ast = self.ast;
        let parent = self.parent(d);
        let func = parent.filter(|&p| is_function_kind(ast.decls.get(p).kind()));
        if func.is_none() && !(self.marker_check && anon_marker_provable(ast, d, parent)) {
            self.no_marker = true;
        }
        let n = self.anon.id(ast.first(d), func.map(|f| ast.first(f)));
        self.source_name(&format!("{ANONYMOUS_PREFIX}{n}"));
    }

    /// <lambda-sig> (clang `mangleLambdaSig`) of a lambda with call
    /// operator `call_op`.
    fn lambda_sig(&mut self, call_op: Option<DeclId>) {
        let ast = self.ast;
        // Its template parameters mangle with their real depth (clang
        // `mangleTemplateParameter` prints `TL<d-1>_` for any non-zero
        // depth): non-zero only for a never-dependent closure in a member
        // template's signature (spec/sema-lambda.md §9), `UlTL0__E_`.
        let saved_real = std::mem::replace(&mut self.real_depth, true);
        // The explicit template parameters (not those invented for
        // `auto` parameters) and the template-head's requires-clause
        // (clang `mangleLambdaSig`, cxx-abi issues 31 and 24).
        if let Some(info) =
            call_op.and_then(|f| ast.described_template(f)).and_then(|t| ast.template_info(t))
        {
            let list = *ast.templates.param_list(info.params);
            let params: Vec<DeclId> = ast.lists.iter::<DeclId>(list.params).collect();
            for p in params {
                if !ast.decls.get(p).has(DeclFlags::IMPLICIT) {
                    self.type_or_template_param_decl(p);
                }
            }
            if let Some(r) = list.requires {
                self.requires_clause(r, false);
            }
        }
        // A bare function type (clang `mangleLambdaSig`): one function
        // type deeper for the `fp`/`fL` nesting.
        let saved = self.fn_depth;
        self.fn_depth = (saved.0 + 1, false);
        let proto = call_op
            .and_then(|f| ast.decls.get(f).ty())
            .and_then(|t| ast.types.proto(ast.types.canonical(t)).copied());
        if let Some(p) = proto {
            let params: Vec<QualType> = ast.types.params(&p).to_vec();
            if params.is_empty() && !p.variadic() {
                self.out.push('v');
            }
            for q in params {
                self.ty(self.param_type(q));
            }
            if p.variadic() {
                self.out.push('z');
            }
        } else {
            self.out.push('v');
        }
        self.fn_depth = saved;
        self.real_depth = saved_real;
    }

    fn source_name(&mut self, s: &str) {
        self.out.push_str(&s.len().to_string());
        self.out.push_str(s);
    }

    /// Whether two substitution candidates denote the same entity/type,
    /// treating `QualType(T[N], cv)` as equal to `(cv T)[N]` since C++ places
    /// array cv-qualifiers on the element type ([dcl.array], WP-4293).
    fn same_sub(&self, a: Sub, b: Sub) -> bool {
        if a == b {
            return true;
        }
        if let (Sub::FrozenBaseRef(referent), Sub::Type(ty))
        | (Sub::Type(ty), Sub::FrozenBaseRef(referent)) = (a, b)
        {
            return matches!(self.ast.types.canonical_view(ty), TypeView::LValueRef(q)
                if self.ast.types.same_type(q, referent));
        }
        let (Sub::Type(mut qa), Sub::Type(mut qb)) = (a, b) else {
            return false;
        };
        let ast = self.ast;
        let mut seen_arr = false;
        loop {
            let ca = ast.types.canonical(qa);
            let cb = ast.types.canonical(qb);
            match (ast.types.canonical_view(ca), ast.types.canonical_view(cb)) {
                (TypeView::ConstantArray(aa), TypeView::ConstantArray(ab))
                    if aa.size == ab.size =>
                {
                    seen_arr = true;
                    qa = QualType::new(aa.elem.ty(), aa.elem.quals_bits() | ca.quals_bits());
                    qb = QualType::new(ab.elem.ty(), ab.elem.quals_bits() | cb.quals_bits());
                }
                _ => return seen_arr && ca == cb,
            }
        }
    }

    /// Emits a back-reference if `s` is a recorded candidate.
    fn try_sub(&mut self, s: Sub) -> bool {
        if s == Sub::Opaque {
            return false;
        }
        match self.subs.iter().position(|&x| self.same_sub(x, s)) {
            Some(k) => {
                // Use the original candidate, not the declaration at
                // the substitution site. A type's constituents were
                // already visited when that candidate was first emitted.
                if let Sub::Decl(d) | Sub::Injected(d) | Sub::Template(d) = self.subs[k] {
                    self.anon.visit(d);
                }
                self.sub_ref(k);
                true
            }
            None => false,
        }
    }

    fn sub_ref(&mut self, k: usize) {
        if k == 0 {
            self.out.push_str("S_");
        } else {
            self.out.push('S');
            self.out.push_str(&base36(k - 1));
            self.out.push('_');
        }
    }

    // ---- template arguments ---------------------------------------------

    /// The template arguments `list` of a specialization of `t`. A
    /// function template can be overloaded on its template-head, so an
    /// argument whose natural parameter differs from the actual one is
    /// prefixed by the parameter (clang 18+ `<template-param-decl>`,
    /// cxx-abi issue 47): `Tn <type>` for a non-type parameter of
    /// deduced or dependent type, `Tp` for a pack.
    fn template_args_of(&mut self, t: DeclId, list: ArgListId) {
        let ast = self.ast;
        let overloadable = !self.unconstrained()
            && ast.decls.get(t).kind() == DeclKind::FunctionTemplate
            && self
                .parent(t)
                .is_none_or(|c| ast.decls.record(c).is_none_or(|r| r.lambda.is_none()));
        let Some(info) = ast.template_info(t) else {
            return self.template_args(list);
        };
        let mut params = ast.lists.iter::<DeclId>(ast.templates.param_list(info.params).params);
        let mut previous = None;
        self.out.push('I');
        let args: Vec<_> = ast.types.args(list).to_vec();
        for a in args {
            let a = a.view();
            let p = params
                .next()
                .or_else(|| previous.filter(|&p| ast.template_parm(p).is_some_and(|x| x.pack)));
            previous = p;
            if overloadable
                && let Some(p) = p
                && self.needs_param_decl(p, a)
            {
                self.type_or_template_param_decl(p);
            }
            self.template_arg_with_param(a, p);
        }
        if overloadable && let Some(r) = self.head_requires(t) {
            self.requires_clause(r, false);
        }
        self.out.push('E');
    }

    /// clang `needToMangleTemplateParam`.
    fn needs_param_decl(&mut self, p: DeclId, a: ArgView) -> bool {
        let ast = self.ast;
        match ast.decls.get(p).kind() {
            DeclKind::TemplateTypeParm => return self.is_constrained_type_parm(p),
            DeclKind::TemplateTemplateParm => return self.template_head_differs(p, a),
            DeclKind::NonTypeTemplateParm => {}
            _ => return false,
        }
        if let ArgView::Pack(l) = a {
            match ast.types.args(l).first() {
                None => return true,
                Some(x) => return self.needs_param_decl(p, x.view()),
            }
        }
        ast.decls.get(p).ty().is_some_and(|t| {
            ast.types.flags(t.ty()).intersects(
                TypeFlags::DEPENDENT | TypeFlags::INSTANTIATION_DEPENDENT | TypeFlags::UNDEDUCED,
            )
        })
    }

    /// <template-param-decl> of non-type parameter `p`: `[Tp] Tn <type>`.
    fn template_param_decl(&mut self, p: DeclId) {
        let ast = self.ast;
        let mut ty = ast.decls.get(p).ty().unwrap_or(QualType::INT);
        if ast.template_parm(p).is_some_and(|x| x.pack) {
            self.out.push_str("Tp");
            if let TypeView::PackExpansion { pattern, .. } = ast.types.view(ty.ty()) {
                ty = pattern;
            }
        }
        self.out.push_str("Tn");
        self.ty(ty);
    }

    fn template_args(&mut self, list: ArgListId) {
        self.out.push('I');
        let args: Vec<_> = self.ast.types.args(list).to_vec();
        for a in args {
            self.template_arg(a.view());
        }
        self.out.push('E');
    }

    fn template_arg(&mut self, a: ArgView) {
        self.template_arg_with_param(a, None);
    }

    fn template_arg_with_param(&mut self, a: ArgView, param: Option<DeclId>) {
        match a {
            ArgView::Type(q) => self.ty(q),
            ArgView::Value { ty, value } => {
                let known = param
                    .and_then(|p| self.ast.decls.get(p).ty())
                    .is_some_and(|q| !self.ast.types.flags(q.ty()).contains(TypeFlags::UNDEDUCED));
                let context =
                    if known { ValueContext::TypedArgument } else { ValueContext::DeducedArgument };
                self.value_in_arg(ty, value, context);
            }
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                if matches!(a, ArgView::TemplateExpansion { .. }) {
                    self.out.push_str("Dp");
                }
                self.template_name(n);
            }
            ArgView::Pack(l) => {
                self.out.push('J');
                let args: Vec<_> = self.ast.types.args(l).to_vec();
                for x in args {
                    self.template_arg_with_param(x.view(), param);
                }
                self.out.push('E');
            }
            ArgView::Expr { expr, .. } => self.template_arg_expr(Some(expr)),
            ArgView::Profile(p) => self.template_arg_expr(self.ast.types.profile_expr(p)),
            ArgView::Null => self.out.push_str("XLi0EE"),
        }
    }

    /// A template template argument.
    fn template_name(&mut self, n: TemplateNameId) {
        let ast = self.ast;
        let n = ast.types.canonical_template_name(n);
        match ast.types.template_name_view(n) {
            TemplateName::Template(t) => {
                if self.try_std_abbrev(t) {
                    return;
                }
                let key = Sub::Template(ast.first(t));
                if self.try_sub(key) {
                    return;
                }
                let parent = self.parent(t);
                let top =
                    parent.is_none_or(|p| ast.decls.get(p).kind() == DeclKind::TranslationUnit);
                if top {
                    self.unqualified(t, Structor::Complete);
                } else if parent.is_some_and(|p| self.is_std(p)) {
                    self.visit_std(t, false);
                    self.out.push_str("St");
                    self.unqualified(t, Structor::Complete);
                } else {
                    self.out.push('N');
                    if let Some(p) = parent {
                        self.prefix(p, None);
                    }
                    self.unqualified(t, Structor::Complete);
                    self.out.push('E');
                }
                self.subs.push(key);
            }
            TemplateName::TemplateTemplateParm { depth, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                let key = Sub::TemplateParm(depth, index);
                if !self.try_sub(key) {
                    self.template_param_at(depth, index);
                    self.subs.push(key);
                }
            }
            // `T::template X` as a template template argument: its
            // unresolved prefix and name (clang `mangleType(TemplateName)`,
            // `DependentTemplate`), a substitution candidate shared with
            // the dependent template prefix of the same name.
            TemplateName::DependentIdentifier { nns, name } => {
                let key = Sub::DepTemplate(ast.types.canonical_nns(nns), name);
                if self.try_sub(key) {
                    return;
                }
                let (len, subs) = (self.out.len(), self.subs.len());
                // clang's `DependentTemplateName` stores the canonical NNS,
                // where the current instantiation `C<T>::` is an
                // `InjectedClassNameType` (`sr1CE1M`, WP-4303).
                let ok = if let kiln_ast::types::Nns::Type { prefix: None, ty, .. } =
                    ast.types.nns_view(nns)
                    && let Some(t) = self.enclosing_injected_template(ty)
                    && let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(t).name())
                {
                    self.out.push_str("sr");
                    self.symbol(s);
                    self.out.push('E');
                    true
                } else {
                    self.unresolved_prefix(nns, false)
                };
                if ok {
                    self.symbol(name);
                    self.subs.push(key);
                } else {
                    // A qualifier with no unresolved-prefix spelling yet (a
                    // splice: reflection mangling, open), as for expressions.
                    self.out.truncate(len);
                    self.subs.truncate(subs);
                    self.unknown_type();
                }
            }
            // A template template parameter pack substituted into a
            // pattern not expanded yet, as a template argument
            // (`Z<Y<TTs>...>`): clang's `_SUBSTPACK_`.
            TemplateName::SubstTemplateTemplateParmPack { .. } => {
                self.out.push_str("_SUBSTPACK_");
            }
            // Not a template template argument: a dependent operator
            // template or an overload set names a function template. The
            // splice forms are reflection mangling (spec/reflection.md
            // §8.3).
            _ => self.unknown_type(),
        }
    }

    /// A non-type template argument value: `L <type> <value> E`, or
    /// `L <mangled-name> E` for a reference to an entity.
    fn value_arg(&mut self, ty: QualType, value: ConstValueId) {
        self.value_in_arg(ty, value, ValueContext::DeducedArgument);
    }

    /// clang `mangleValueInTemplateArg`: value `value` of type `ty`; at
    /// the top level of a template argument (`top`) a non-primary
    /// expression is wrapped in `X…E`.
    fn value_in_arg(&mut self, ty: QualType, value: ConstValueId, context: ValueContext) {
        let ty = self.value_type(ty);
        match self.ast.consts.get(value) {
            ConstValue::Aggregate(img) => self.image_value(&img, ty, 0, context.top()),
            ConstValue::Scalar(s) => self.scalar_value(ty, &s, context),
        }
    }

    /// A value's type with its top-level cv-qualifiers dropped ("to match
    /// GCC"); constant-array types keep qualifiers carried on the `QualType`
    /// because in C++ cv-qualifiers on an array apply to its elements
    /// ([dcl.array], WP-4293).
    fn value_type(&self, ty: QualType) -> QualType {
        let c = self.ast.types.canonical(ty);
        if matches!(self.ast.types.canonical_view(c), TypeView::ConstantArray(_)) {
            c
        } else {
            c.without_quals()
        }
    }

    fn scalar_value(&mut self, ty: QualType, s: &Scalar<'_>, context: ValueContext) {
        match *s {
            Scalar::Int { signed, bits, .. } => self.int_literal(ty, signed, &bits),
            Scalar::Bool { value, .. } => {
                self.out.push('L');
                self.ty(ty);
                self.out.push_str(if value { "1E" } else { "0E" });
            }
            Scalar::Float { kind, bits, .. } => self.float_literal(ty, kind.bits(), bits),
            Scalar::Null { .. } => self.null_literal(ty),
            Scalar::Pointer { base, offset, designated, past, unions, .. } => {
                let sel = self.ast.consts.union_path(unions);
                self.pointer_value(ty, base, (offset, past), designated, sel, context);
            }
            Scalar::MemberPtr { member, path, derived, .. } => {
                // `[X] [mc <type>] adL <member> E [<offset>] [E] [E]`.
                if context.top() {
                    self.out.push('X');
                }
                if !path.is_empty() {
                    self.out.push_str("mc");
                    self.ty(ty);
                }
                self.out.push_str("adL");
                self.entity(member);
                self.out.push('E');
                if !path.is_empty() {
                    // The `this` adjustment of the conversions, nonzero
                    // for a non-primary base (WP-3869).
                    match self.member_ptr_adjustment(member, path, derived) {
                        Some(0) => {}
                        // Fail closed: no symbol is right without the
                        // adjustment (WP-3903).
                        None => self.anon.unlaid_mptrs.push(member),
                        Some(n) => {
                            if n < 0 {
                                self.out.push('n');
                            }
                            self.out.push_str(&n.unsigned_abs().to_string());
                        }
                    }
                    self.out.push('E');
                }
                if context.top() {
                    self.out.push('E');
                }
            }
            // `L <info-type> <reflection> E` (spec/reflection.md §8.3).
            Scalar::Reflection { id, .. } => self.reflection_literal(ty, Some(id)),
        }
    }

    /// clang's `ASTContext::getMemberPointerPathAdjustment`: the byte
    /// offset the base/derived conversions of a member pointer's `path`
    /// (outermost first) add to `this`, negated for a pointer to a
    /// derived class's member. `None` when a layout is not known.
    fn member_ptr_adjustment(&self, member: DeclId, path: &[DeclId], derived: bool) -> Option<i64> {
        let mut rd = self.ast.first(self.ast.semantic_parent(member)?);
        let mut adj = 0u64;
        for &step in path {
            let step = self.ast.first(step);
            let (base, der) = if derived { (step, rd) } else { (rd, step) };
            let l = self.ast.layouts.get(self.ast.first(self.ast.definition(der)?))?;
            let &(_, off) = l.bases.iter().find(|&&(b, _)| self.ast.first(b) == base)?;
            adj += off;
            rd = step;
        }
        let adj = i64::try_from(adj).ok()?;
        Some(if derived { -adj } else { adj })
    }

    /// `L <type> <number> E` (`n` for negative; `0`/`1` for `bool`).
    fn int_literal(&mut self, ty: QualType, signed: bool, bits: &kiln_ast::consts::IntBits<'_>) {
        self.out.push('L');
        self.ty(ty);
        let mut v = String::new();
        bits.write_decimal(signed, &mut v);
        if let Some(mag) = v.strip_prefix('-') {
            self.out.push('n');
            self.out.push_str(mag);
        } else {
            self.out.push_str(&v);
        }
        self.out.push('E');
    }

    /// `L <type> <hex> E`: the value bits as fixed-width lowercase hex.
    fn float_literal(&mut self, ty: QualType, width: u32, bits: u128) {
        self.out.push('L');
        self.ty(ty);
        self.float_hex(width, bits);
        self.out.push('E');
    }

    /// clang `mangleFloat`: `bits` as `width.div_ceil(4)` lowercase hex
    /// digits, most significant first.
    pub(crate) fn float_hex(&mut self, width: u32, bits: u128) {
        let n = width.div_ceil(4);
        for i in (0..n).rev() {
            let d = (bits >> (4 * i)) & 0xf;
            self.out.push(char::from_digit(d as u32, 16).unwrap_or('0'));
        }
    }

    /// `L <type> 0 E` (clang `mangleNullPointer`).
    fn null_literal(&mut self, ty: QualType) {
        self.out.push('L');
        self.ty(ty);
        self.out.push_str("0E");
    }

    /// `_Z <encoding>` of `d`, or `_ZTA <value>` for a template parameter
    /// object, sharing this symbol's substitutions.
    fn entity(&mut self, d: DeclId) {
        let ast = self.ast;
        if ast.decls.get(d).kind() == DeclKind::TemplateParamObject {
            self.out.push_str("_ZTA");
            if let Some(v) = ast.templates.param_object_value(d) {
                let ty = ast.decls.get(d).ty().unwrap_or(QualType::INT);
                self.value_in_arg(ty, v, ValueContext::TypedArgument);
            }
            return;
        }
        self.out.push_str("_Z");
        self.encoding(d, Structor::Complete);
    }

    /// `_Z <len> _ZTA <value>` for a mangleable frozen constant object
    /// (`PtrBase::Const`, e.g. a `reflect_constant_array`,
    /// `define_static_array` or `define_static_string` object, P3491R3),
    /// matching GCC 16.1's source-name spelling of template
    /// parameter objects in pointer/reference NTTPs (`L_Z<len>_ZTA...E`, built
    /// in a fresh substitution table with GCC char-array/bit-field rules;
    /// WP-4293, WP-4418). Unmangleable or over-cap objects receive a distinct
    /// TU-local synthetic entity name (`_Z<len>__kiln_const_<n>`) so distinct
    /// internal specializations never collide within a TU. Class-type
    /// `define_static_object` uses `entity` and keeps Clang's spelling, so
    /// those pointer specializations do not link with GCC 16.1.
    fn const_entity(&mut self, c: ConstValueId) {
        use std::fmt::Write as _;
        if self.in_mangleable_const || const_object_is_mangleable(self.ast, c) {
            let s = mangle_const_object(self.ast, self.anon, c);
            let _ = write!(self.out, "_Z{}{s}", s.len());
        } else {
            debug_assert!(
                !const_object_externally_visible(self.ast, c)
                    && self.root_decl.is_none_or(|d| is_internal_symbol(self.ast, d)),
                "synthetic TU-local const object name reached while mangling an externally visible entity"
            );
            let n = self.anon.const_object_id(c);
            let tag = format!("{CONST_OBJECT_PREFIX}{n}");
            let _ = write!(self.out, "_Z{}{tag}", tag.len());
        }
    }

    /// Attempts to emit GCC 16.1's `dt`/`ix` member/index expression chain
    /// around `L <const_entity(c)> E` for a subobject pointer into a frozen
    /// constant object (`&define_static_array(a)[1].member`, WP-4418).
    /// Anonymous aggregate steps spell their first named field. A base step
    /// can be omitted when the following field uniquely identifies its
    /// subobject. Other paths fall back to `so`.
    fn emit_const_subobject_expr(
        &mut self,
        c: ConstValueId,
        obj_ty: Option<QualType>,
        (offset, past): (u64, bool),
        pointee: Option<QualType>,
        sel: &[DeclId],
    ) -> bool {
        use kiln_ast::consts::Step;
        use std::fmt::Write as _;
        enum Component {
            Field(String),
            Index(u64),
            BaseCast(QualType),
        }
        let Some(obj) = obj_ty else { return false };
        let w = kiln_ast::consts::designate(self.ast, obj, offset, pointee, past, sel, false);
        if w.steps.is_empty() || w.past {
            return false;
        }
        let mut components = Vec::with_capacity(w.steps.len());
        let mut current = Some(obj);
        let mut derived = None;
        let mut bases = Vec::new();
        for s in &w.steps {
            match *s {
                Step::Field { field, .. } => {
                    let Some(name) = self.field_designator_name(field) else { return false };
                    self.anon.visit(field);
                    if let Some(ty) = derived.take() {
                        match self.count_member_designators(ty, &name, field) {
                            Some(1) => {}
                            Some(2..) => {
                                let base = bases.iter().copied().find_map(|d| {
                                    let q = self.ast.decls.get(d).ty()?;
                                    (self.count_member_designators(q, &name, field) == Some(1))
                                        .then_some(q)
                                });
                                let Some(base) = base else { return false };
                                let cv = base.quals_bits() | Quals::CONST.bits();
                                components.push(Component::BaseCast(QualType::new(base.ty(), cv)));
                            }
                            _ => return false,
                        }
                        bases.clear();
                    }
                    components.push(Component::Field(name));
                    current = self.ast.decls.get(field).ty();
                }
                Step::Index(i) => {
                    components.push(Component::Index(i));
                    current = current.and_then(|ty| match self.ast.types.canonical_view(ty) {
                        TypeView::ConstantArray(a) => Some(a.elem),
                        _ => None,
                    });
                }
                Step::Base { class, is_virtual: false } => {
                    let Some(ty) = current else { return false };
                    derived.get_or_insert(ty);
                    bases.push(class);
                    current = self.ast.decls.get(class).ty();
                }
                Step::Base { .. } | Step::Opaque => return false,
            }
        }
        if let Some(ty) = derived {
            // GCC's index encoding omits the base adjustment. Give it to
            // one secondary base so it can still be linked across compilers.
            if !matches!(components.last(), Some(Component::Index(_)))
                || !matches!(bases.as_slice(), [base] if self.first_secondary_base(ty) == Some(*base))
            {
                return false;
            }
        } else if matches!(components.last(), Some(Component::Index(_)))
            && current.and_then(|q| self.first_secondary_base(q)).is_some()
        {
            // The complete element would otherwise reuse the base's name.
            return false;
        }
        for component in components.iter().rev() {
            match component {
                Component::Field(_) => self.out.push_str("dt"),
                Component::Index(_) => self.out.push_str("ix"),
                Component::BaseCast(ty) => {
                    self.out.push_str("cv");
                    let key = Sub::FrozenBaseRef(self.ast.types.canonical(*ty));
                    if !self.try_sub(key) {
                        self.out.push('R');
                        self.ty(*ty);
                        self.subs.push(key);
                    }
                }
            }
        }
        self.out.push('L');
        self.const_entity(c);
        self.out.push('E');
        let ptrdiff = QualType::unqual(self.ast.types.target().ptrdiff_t);
        for component in &components {
            match component {
                Component::Field(n) => self.source_name(n),
                Component::BaseCast(_) => {}
                Component::Index(i) => {
                    self.out.push('L');
                    self.ty(ptrdiff);
                    let _ = write!(self.out, "{i}E");
                }
            }
        }
        true
    }

    /// Counts occurrences of the same field. Different fields with this
    /// name collide in GCC and must keep their explicit offsets instead.
    fn count_member_designators(&self, ty: QualType, name: &str, target: DeclId) -> Option<usize> {
        let mut classes = vec![ty];
        let mut count = 0;
        while let Some(ty) = classes.pop() {
            let Shape::Record { members, .. } = self.ast.shape(ty) else { return None };
            for member in members {
                if member.base_class.is_some() && !member.is_virtual {
                    classes.push(member.ty);
                } else if let Some(field) = member.field
                    && (member.name == name
                        || (member.name.is_empty()
                            && self.field_designator_name(field).as_deref() == Some(name)))
                {
                    if field != target {
                        return None;
                    }
                    count += 1;
                }
            }
        }
        Some(count)
    }

    fn first_secondary_base(&self, ty: QualType) -> Option<DeclId> {
        self.ast.types.as_record(ty)?;
        let Shape::Record { members, .. } = self.ast.shape(ty) else { return None };
        members
            .into_iter()
            .find_map(|m| if m.offset_bits != 0 && !m.is_virtual { m.base_class } else { None })
    }

    /// Whether `obj` (a `PtrBase::Const` object's cv-unqualified stored
    /// type) matches `pt` once the object's implicit `const` qualification
    /// is applied (peeling matching constant-array bounds, since C++ places
    /// cv-qualifiers on the element type).
    fn same_const_object_type(ast: &Ast, mut obj: QualType, mut pt: QualType) -> bool {
        let mut obj_q = 0u8;
        let mut pt_q = 0u8;
        loop {
            obj = ast.types.canonical(obj);
            pt = ast.types.canonical(pt);
            obj_q |= obj.quals_bits();
            pt_q |= pt.quals_bits();
            match (ast.types.view(obj.ty()), ast.types.view(pt.ty())) {
                (TypeView::ConstantArray(a), TypeView::ConstantArray(b)) if a.size == b.size => {
                    obj = a.elem;
                    pt = b.elem;
                }
                _ => {
                    return obj.ty() == pt.ty() && pt_q == (obj_q | Quals::CONST.bits());
                }
            }
        }
    }

    /// Whether a pointer to `PtrBase::Const` is a zero-offset array-to-pointer
    /// decay (`define_static_string("ab")`, `define_static_array(a).data()`),
    /// which GCC 16.1 mangles as `[X]adL_Z<len>_ZTA...E[E]` without `so`
    /// (WP-4418).
    fn is_const_array_decay(
        ast: &Ast,
        ty: QualType,
        (offset, past): (u64, bool),
        sel: &[DeclId],
        obj_ty: Option<QualType>,
    ) -> bool {
        offset == 0
            && !past
            && sel.is_empty()
            && !matches!(
                ast.types.canonical_view(ty),
                TypeView::LValueRef(_) | TypeView::RValueRef(_)
            )
            && obj_ty.zip(ast.types.pointee(ty)).is_some_and(|(dt, pt)| {
                matches!(
                    ast.types.canonical_view(dt),
                    TypeView::ConstantArray(a) if Self::same_const_object_type(ast, a.elem, pt)
                )
            })
    }

    fn emit_ptr_entity(&mut self, ent: Option<DeclId>, const_val: Option<ConstValueId>) {
        self.out.push('L');
        if let Some(d) = ent {
            self.entity(d);
        } else if let Some(c) = const_val {
            self.const_entity(c);
        }
        self.out.push('E');
    }

    /// A pointer or reference value (clang's `APValue::LValue` case):
    /// `[X] [ad] L <entity> E [E]` for a whole object, else the subobject
    /// form `[X] [ad] so <referent type> L <entity> E [<offset>]
    /// <union-selector>* [p] E [E]`.
    ///
    /// A `void *` that designates an object of type `designated` mangles
    /// as clang does: the address of that object, converted to the
    /// pointer type (`X cv <type> ad ... E`) when it is the whole
    /// argument. So does a whole object of another type than the
    /// pointee (`_Z5derefIXcvPKiadL_Z1gEEEiv`, `_Z2r1IXcvRKiL_Z1gEEEiv`).
    fn pointer_value(
        &mut self,
        ty: QualType,
        base: PtrBase,
        (offset, past): (u64, bool),
        designated: Option<QualType>,
        sel: &[DeclId],
        context: ValueContext,
    ) {
        let ast = self.ast;
        let top = context.top();
        let is_ref =
            matches!(ast.types.canonical_view(ty), TypeView::LValueRef(_) | TypeView::RValueRef(_));
        let pointee = designated.or_else(|| ast.types.pointee(ty));
        let (decl_ent, const_ent) = match base {
            PtrBase::Decl(d) | PtrBase::Function(d) => (Some(d), None),
            // The object of a CWG 3135 holding variable `r` (a tuple-like
            // binding whose `get` returns a prvalue) is `r` itself, a
            // variable named as its binding: `L_Z1bE`, as GCC 16.1
            // mangles it (clang 22 rejects the argument; WP-1829).
            PtrBase::Temporary(t) if ast.holding_object(t).is_some() => {
                (Some(ast.holding_object(t).unwrap_or(t)), None)
            }
            // A frozen constant object (`reflect_constant_array` /
            // `reflect_constant_string`, P3491R3) mangles as a template
            // parameter object `_ZTA <value>` (WP-4293), or as a distinct
            // TU-local synthetic entity (`const_entity`) when unmangleable or
            // over-cap (matching `Vis::compute_value`'s internal linkage).
            PtrBase::Const(c) => (None, Some(c)),
            PtrBase::TypeInfo(t) => {
                self.out.push_str(if top { "X" } else { "" });
                self.out.push_str(if is_ref { "ti" } else { "adti" });
                self.ty(t);
                self.out.push_str(if top { "E" } else { "" });
                return;
            }
            // Temporaries, string literals and non-constant bases are not
            // template arguments.
            _ => {
                self.out.push_str("XLi0EE");
                return;
            }
        };
        // The holding variable `r` is a reference to its object: the path
        // starts at the object's type, `T_i`.
        let obj_ty = match base {
            PtrBase::Temporary(t) => ast.decls.get(t).ty(),
            _ => decl_ent
                .and_then(|d| ast.decls.get(d).ty())
                .or_else(|| const_ent.map(|c| ast.consts.ty(c))),
        };
        let path = match base {
            PtrBase::Decl(_) | PtrBase::Temporary(_) | PtrBase::Const(_) => {
                self.lvalue_path(obj_ty, (offset, past), pointee, sel)
            }
            _ => LvaluePath::default(),
        };
        let const_array_decay = matches!(base, PtrBase::Const(_))
            && designated.is_none()
            && Self::is_const_array_decay(ast, ty, (offset, past), sel, obj_ty);
        // A whole object whose type is not the parameter's pointee (a
        // qualification or function-pointer conversion: `const int *`
        // to `int g`) is converted to the parameter type, as clang's
        // `mangleValueInTemplateArg` does when the designated type is
        // not the same type; a subobject's `so` names its type instead.
        // Inside a class value the member's type is known: no conversion.
        let whole = const_array_decay || (!path.nonempty && !path.past_end);
        // GCC gives the whole-array address the same symbol as the array's
        // decayed pointer. Keep the array referent in the `so` encoding.
        let whole_array_address = whole
            && context.needs_exact_type()
            && !const_array_decay
            && !is_ref
            && matches!(base, PtrBase::Const(_))
            && obj_ty.is_some_and(|ty| {
                matches!(ast.types.canonical_view(ty), TypeView::ConstantArray(_))
            });
        let converted = whole
            && !const_array_decay
            && designated.is_none()
            && match (obj_ty, ast.types.pointee(ty)) {
                (Some(dt), Some(pt)) if matches!(base, PtrBase::Const(_)) => {
                    !Self::same_const_object_type(ast, dt, pt)
                }
                (Some(dt), Some(pt)) => !ast.types.same_type(dt, pt),
                _ => false,
            };
        // The GCC decay and member/index spellings omit the pointer type.
        // Preserve conversions even when only the subobject's cv changes.
        let frozen_conversion = const_ent.is_some()
            && context.needs_exact_type()
            && (designated.is_some()
                || !path.object_ty.zip(pointee).is_some_and(|(object, target)| {
                    Self::same_const_object_type(ast, object, target)
                }));
        let conv = frozen_conversion || (top && ((designated.is_some() && !is_ref) || converted));
        self.anon.note_conversion(converted, context);
        let wrap = top && (!is_ref || !whole || conv);
        if wrap {
            self.out.push('X');
        }
        if conv {
            self.out.push_str("cv");
            self.ty(ty);
        }
        if !is_ref {
            self.out.push_str("ad");
        }
        if whole && !whole_array_address {
            self.emit_ptr_entity(decl_ent, const_ent);
        } else if let Some(c) = const_ent
            && !frozen_conversion
            && !path.past_end
            && self.emit_const_subobject_expr(c, obj_ty, (offset, past), pointee, sel)
        {
        } else {
            self.out.push_str("so");
            self.ty(pointee.unwrap_or(ty));
            self.emit_ptr_entity(decl_ent, const_ent);
            if offset != 0 {
                self.out.push_str(&offset.to_string());
            }
            self.out.push_str(&path.selectors);
            if path.past_end {
                self.out.push('p');
            }
            self.out.push('E');
        }
        if wrap {
            self.out.push('E');
        }
    }

    /// The lvalue path from an object of type `obj` to the subobject a
    /// pointer at byte `offset` of type `pointee` designates (`past`: its
    /// past-the-end bit): the designator of [`kiln_ast::consts::designate`]
    /// (spec/ast.md §9.1 "Designators", WP-3869), whose union steps are
    /// the `<union-selector>`s and whose past-the-end flag is `p`.
    fn lvalue_path(
        &self,
        obj: Option<QualType>,
        (offset, past): (u64, bool),
        pointee: Option<QualType>,
        sel: &[DeclId],
    ) -> LvaluePath {
        let mut r = LvaluePath::default();
        let Some(obj) = obj else {
            r.past_end = offset != 0;
            return r;
        };
        let w = kiln_ast::consts::designate(self.ast, obj, offset, pointee, past, sel, false);
        r.nonempty = !w.steps.is_empty();
        r.past_end = w.past;
        r.object_ty = w.object_ty;
        for s in &w.steps {
            // <union-selector> ::= _ [<number>]
            if let kiln_ast::consts::Step::Field { union_index: Some(i), .. } = *s {
                r.selectors.push('_');
                if i > 0 {
                    r.selectors.push_str(&(i - 1).to_string());
                }
            }
        }
        r
    }

    /// The pointer-like value relocated at byte `at` of `img`, for a
    /// scalar type.
    fn reloc_at(img: &ByteImage<'_>, at: u64) -> Option<ConstValueId> {
        img.relocs.binary_search_by_key(&at, |r| u64::from(r.at)).ok().map(|i| img.relocs[i].value)
    }

    /// The object of type `ty` at byte `at` of aggregate image `img`
    /// (clang's `Struct`, `Union` and `Array` cases; trailing
    /// zero-initialized elements are dropped).
    fn image_value(&mut self, img: &ByteImage<'_>, ty: QualType, at: u64, top: bool) {
        self.image_value_inner(img, ty, at, top, false);
    }

    fn image_value_inner(
        &mut self,
        img: &ByteImage<'_>,
        ty: QualType,
        at: u64,
        top: bool,
        in_union: bool,
    ) {
        let ty = self.value_type(ty);
        let shape = self.ast.shape(ty);
        let scalar =
            !matches!(shape, Shape::Array { .. } | Shape::Vector { .. } | Shape::Record { .. });
        if scalar && let Some(v) = Self::reloc_at(img, at) {
            if let ConstValue::Scalar(s) = self.ast.consts.get(v) {
                let context =
                    if top { ValueContext::TypedArgument } else { ValueContext::Subvalue };
                self.scalar_value(ty, &s, context);
            }
            return;
        }
        match shape {
            Shape::Bool => {
                self.out.push('L');
                self.ty(ty);
                self.out.push_str(if read_le(img.bytes, at, 1) != 0 { "1E" } else { "0E" });
            }
            Shape::Int { width, signed, .. } => {
                let width = width.clamp(1, kiln_ast::consts::IntBits::MAX_WIDTH);
                let w = read_bits(img.bytes, at * 8, width);
                if let Some(bits) = kiln_ast::consts::IntBits::from_words(width, &w) {
                    self.int_literal(ty, signed, &bits);
                }
            }
            Shape::Float(kind) => {
                let bits = read_le(img.bytes, at, kind.value_bytes());
                self.float_literal(ty, kind.bits(), bits);
            }
            Shape::NullPtr | Shape::Pointer { .. } | Shape::MemberPointer => self.null_literal(ty),
            // A null reflection member (no relocation).
            Shape::Reflection => self.reflection_literal(ty, None),
            Shape::Unknown => {
                self.out.push('L');
                self.ty(ty);
                self.out.push('E');
            }
            Shape::Array { elem, stride, len } => {
                self.array_or_vector_value(img, ty, at, elem, stride, len, true, top, in_union);
            }
            Shape::Vector { elem, stride, len, bit_packed: false } => {
                self.array_or_vector_value(img, ty, at, elem, stride, len, false, top, false);
            }
            Shape::Vector { len, bit_packed: true, .. } => {
                self.bool_vector_value(img, ty, at, len, top);
            }
            Shape::Record { members, union: false } => {
                let unnamed_bf = |m: &Member| m.bit_width.is_some() && m.name.is_empty();
                let mut fields: Vec<&Member> =
                    members.iter().filter(|m| m.field.is_some()).collect();
                while fields.last().is_some_and(|m| unnamed_bf(m) || self.member_zero(img, m, at)) {
                    fields.pop();
                }
                let mut bases: Vec<&Member> =
                    members.iter().filter(|m| m.field.is_none() && !m.is_virtual).collect();
                if fields.is_empty() {
                    while bases.last().is_some_and(|m| self.member_zero(img, m, at)) {
                        bases.pop();
                    }
                }
                self.out.push_str(if top { "Xtl" } else { "tl" });
                self.ty(ty);
                for m in bases {
                    self.image_value(img, m.ty, at + m.offset_bits / 8, false);
                }
                for m in fields {
                    if !unnamed_bf(m) {
                        self.member_value(img, m, at, false);
                    }
                }
                self.out.push_str(if top { "EE" } else { "E" });
            }
            Shape::Record { members, union: true } => {
                let Some(m) = Self::active_member(img, &members, at) else {
                    self.out.push('L');
                    self.ty(ty);
                    self.out.push('E');
                    return;
                };
                self.out.push_str(if top { "Xtl" } else { "tl" });
                self.ty(ty);
                if !self.union_zero(img, &members, at) {
                    // <braced-expression> ::= di <field source-name> <expr>
                    self.out.push_str("di");
                    if let Some(field) = m.field
                        && let Some(n) = self.field_designator_name(field)
                    {
                        self.anon.visit(field);
                        self.source_name(&n);
                    }
                    self.member_value(img, m, at, true);
                }
                self.out.push_str(if top { "EE" } else { "E" });
            }
        }
    }

    /// Mangled array or non-bit-packed vector constant: `[X]tl <type>
    /// <elem>* E[E]`, trailing zero-initialized elements dropped.
    ///
    /// - Inside `_ZTA` frozen constant objects (`self.const_char_lits` or
    ///   `self.in_mangleable_const`, all reflection-mangling modes,
    ///   WP-4293 / WP-4355 / WP-4398 / WP-4417): keeps array element
    ///   cv-qualifiers (`A<N>_K<T>`), and for standalone `@_ZTA` / `LDmvr`
    ///   objects (when `self.const_char_lits` is set) emits unsigned-byte
    ///   literals using the element's qualified type (`LS_<u8>E` when
    ///   `const`-qualified, `La<u8>E`/`Lc<u8>E`/`Lh<u8>E`/`LDu<u8>E` when
    ///   unqualified) for every 1-byte character array (`char`, `signed char`,
    ///   `unsigned char`, `char8_t`) — top-level or nested inside class/array
    ///   members, NUL-terminated or not — matching GCC 16.1 `STRING_CST`
    ///   mangling on both `-fsigned-char` and `-funsigned-char`. For a
    ///   non-empty top-level non-NUL-terminated char array or a non-empty
    ///   direct union member char array, emits GCC's inner `tl <type> ... E`
    ///   wrapper (WP-4417). Scalar `signed char` / `char` members do not enter
    ///   this path and keep signed `Lan1E`/`Lcn1E`.
    /// - Otherwise (C++20 class NTTP arrays and `TemplateParamObject`s,
    ///   WP-4356): recursively drops cv-qualifiers from array element types
    ///   (`A<N>_<T>`) and writes signed character literals, matching Clang 19
    ///   and Clang 22 (`mangleValueInTemplateArg`'s `getUnqualifiedType`).
    #[allow(clippy::too_many_arguments)]
    fn array_or_vector_value(
        &mut self,
        img: &ByteImage<'_>,
        ty: QualType,
        at: u64,
        elem: QualType,
        stride: u64,
        len: u64,
        is_array: bool,
        top: bool,
        in_union: bool,
    ) {
        let elem_c = self.ast.types.canonical(elem);
        let elem_q = QualType::new(elem_c.ty(), elem_c.quals_bits() | ty.quals_bits());
        let gcc_char_lits = self.const_char_lits
            && is_array
            && len > 0
            && stride == 1
            && !img.relocs.iter().any(|r| (at..at + len).contains(&u64::from(r.at)))
            && matches!(
                self.ast.types.builtin(elem_c),
                Some(
                    BuiltinType::Char
                        | BuiltinType::SChar
                        | BuiltinType::UChar
                        | BuiltinType::Char8
                )
            );
        let mut n = len;
        while n > 0 && self.image_zero(img, elem, at + (n - 1) * stride) {
            n -= 1;
        }
        let extra_tl = gcc_char_lits && n > 0 && ((top && n == len) || in_union);
        self.out.push_str(if top { "Xtl" } else { "tl" });
        if is_array
            && !self.const_char_lits
            && !self.in_mangleable_const
            && let Some((dims, inner)) = Self::const_array_parts(self.ast, ty, true)
        {
            self.const_array_type(&dims, inner);
        } else {
            self.ty(ty);
        }
        if extra_tl {
            self.out.push_str("tl");
            self.ty(ty);
        }
        for i in 0..n {
            if gcc_char_lits {
                let w = read_bits(img.bytes, (at + i) * 8, 8);
                if let Some(bits) = kiln_ast::consts::IntBits::from_words(8, &w) {
                    // GCC 16.1 builds a `STRING_CST` for 1-byte char arrays
                    // (top-level or nested inside a frozen constant object,
                    // NUL-terminated or not) and mangles each raw byte as an
                    // unsigned integer using the element's qualified type
                    // (`LS_255E` / `La255E` / `Lc255E` for `-1` on both
                    // `-fsigned-char` and `-funsigned-char`, WP-4355, WP-4398).
                    self.int_literal(elem_q, false, &bits);
                }
            } else {
                self.image_value(img, elem_q, at + i * stride, false);
            }
        }
        if extra_tl {
            self.out.push('E');
        }
        self.out.push_str(if top { "EE" } else { "E" });
    }

    /// Mangled bit-packed `bool` ext-vector constant: `[X]tl <vec-type>
    /// (Lb0E|Lb1E)* E[E]`, trailing `false` lanes omitted (WP-3896).
    fn bool_vector_value(
        &mut self,
        img: &ByteImage<'_>,
        ty: QualType,
        at: u64,
        len: u64,
        top: bool,
    ) {
        self.out.push_str(if top { "Xtl" } else { "tl" });
        self.ty(ty);
        let bit_at = |i: u64| -> bool {
            let b = at * 8 + i;
            img.bytes.get((b / 8) as usize).is_some_and(|&x| (x >> (b % 8)) & 1 != 0)
        };
        let mut n = len;
        while n > 0 && !bit_at(n - 1) {
            n -= 1;
        }
        for i in 0..n {
            self.out.push_str(if bit_at(i) { "Lb1E" } else { "Lb0E" });
        }
        self.out.push_str(if top { "EE" } else { "E" });
    }

    /// The literal type GCC 16.1 writes for a bit-field of width `width`
    /// inside a standalone `_ZTA` frozen constant object (WP-4417): when
    /// `width < ty_width`, GCC narrows the literal to the smallest standard
    /// integer type of the same signedness holding `width` bits (`int:3` ->
    /// `signed char` `a`, `unsigned:5` -> `unsigned char` `h`, `int:9` ->
    /// `short` `s`, `long long:33` -> `long` `l` on LP64). Full-width and
    /// over-width bit-fields keep `ty`. Outside `_ZTA` frozen constant objects
    /// (clang-compat C++20 class NTTPs), always returns `ty`.
    fn gcc_bitfield_literal_type(
        &self,
        ty: QualType,
        ty_width: u32,
        width: u32,
        signed: bool,
    ) -> QualType {
        if !self.const_char_lits || width >= ty_width {
            return ty;
        }
        let target = self.ast.types.target();
        let candidates: [BuiltinType; 6] = if signed {
            [
                BuiltinType::SChar,
                BuiltinType::Short,
                BuiltinType::Int,
                BuiltinType::Long,
                BuiltinType::LongLong,
                BuiltinType::Int128,
            ]
        } else {
            [
                BuiltinType::UChar,
                BuiltinType::UShort,
                BuiltinType::UInt,
                BuiltinType::ULong,
                BuiltinType::ULongLong,
                BuiltinType::UInt128,
            ]
        };
        for bt in candidates {
            let bits = u32::from(target.size_align[bt as usize].0) * 8;
            if bits > 0 && width <= bits {
                return bt.qual_type();
            }
        }
        ty
    }

    /// Member `m` of the record at byte `at` of `img`.
    fn member_value(&mut self, img: &ByteImage<'_>, m: &Member, at: u64, in_union: bool) {
        match m.bit_width {
            Some(width) if width > 0 => {
                let ty = self.value_type(m.ty);
                let w = read_bits(img.bytes, at * 8 + m.offset_bits, width);
                match self.ast.shape(ty) {
                    Shape::Bool => {
                        let lit_ty = if self.const_char_lits && width > 1 {
                            BuiltinType::UChar.qual_type()
                        } else {
                            ty
                        };
                        self.out.push('L');
                        self.ty(lit_ty);
                        self.out.push_str(if w[0] != 0 { "1E" } else { "0E" });
                    }
                    Shape::Int { width: ty_width, signed, .. } => {
                        let lit_ty = self.gcc_bitfield_literal_type(ty, ty_width, width, signed);
                        if let Some(bits) = kiln_ast::consts::IntBits::from_words(width, &w) {
                            self.int_literal(lit_ty, signed, &bits);
                        }
                    }
                    _ => {
                        if let Some(bits) = kiln_ast::consts::IntBits::from_words(width, &w) {
                            self.int_literal(ty, false, &bits);
                        }
                    }
                }
            }
            Some(_) => {
                self.out.push('L');
                self.ty(m.ty);
                self.out.push_str("0E");
            }
            None => self.image_value_inner(img, m.ty, at + m.offset_bits / 8, false, in_union),
        }
    }

    /// The active member of the union at byte `at` of `img`.
    fn active_member<'m>(
        img: &ByteImage<'_>,
        members: &'m [Member],
        at: u64,
    ) -> Option<&'m Member> {
        img.unions
            .iter()
            .filter(|u| u64::from(u.at) == at)
            .find_map(|u| members.iter().find(|m| m.field == Some(u.field)))
    }

    /// The name of a field in a Clang union initializer or GCC member
    /// designator. An anonymous aggregate uses its first named field in
    /// depth-first order.
    fn field_designator_name(&self, f: DeclId) -> Option<String> {
        let ast = self.ast;
        let n = decl_name(ast, f);
        if !n.is_empty() {
            return Some(n);
        }
        if ast.decls.field(f).is_some_and(|fd| fd.bit_width.is_some()) {
            return None;
        }
        let ty = ast.decls.get(f).ty()?;
        let TypeView::Record(rd) = ast.types.canonical_view(ty) else { return None };
        let def = ast.definition(rd)?;
        ast.members(def)
            .filter(|&x| ast.decls.get(x).kind() == DeclKind::Field)
            .find_map(|x| self.field_designator_name(x))
    }

    /// clang `isZeroInitialized` for the object of type `ty` at byte `at`.
    fn image_zero(&self, img: &ByteImage<'_>, ty: QualType, at: u64) -> bool {
        let shape = self.ast.shape(ty);
        let scalar =
            !matches!(shape, Shape::Array { .. } | Shape::Vector { .. } | Shape::Record { .. });
        if scalar && let Some(v) = Self::reloc_at(img, at) {
            return matches!(self.ast.consts.get(v), ConstValue::Scalar(Scalar::Null { .. }));
        }
        match shape {
            Shape::Bool => read_le(img.bytes, at, 1) == 0,
            Shape::Int { width, .. } => {
                read_bits(img.bytes, at * 8, width.max(1)).iter().all(|&w| w == 0)
            }
            Shape::Float(kind) => read_le(img.bytes, at, kind.value_bytes()) == 0,
            Shape::NullPtr | Shape::Pointer { .. } | Shape::MemberPointer => true,
            Shape::Unknown | Shape::Reflection => false,
            Shape::Array { elem, stride, len }
            | Shape::Vector { elem, stride, len, bit_packed: false } => {
                (0..len).all(|i| self.image_zero(img, elem, at + i * stride))
            }
            Shape::Vector { len, bit_packed: true, .. } => (0..len).all(|i| {
                let b = at * 8 + i;
                img.bytes.get((b / 8) as usize).is_none_or(|&x| (x >> (b % 8)) & 1 == 0)
            }),
            Shape::Record { members, union: false } => members
                .iter()
                .filter(|m| !(m.is_virtual || (m.bit_width.is_some() && m.name.is_empty())))
                .all(|m| self.member_zero(img, m, at)),
            Shape::Record { members, union: true } => self.union_zero(img, &members, at),
        }
    }

    /// Whether member `m` of the record at byte `at` is zero.
    fn member_zero(&self, img: &ByteImage<'_>, m: &Member, at: u64) -> bool {
        match m.bit_width {
            Some(width) => {
                read_bits(img.bytes, at * 8 + m.offset_bits, width.max(1)).iter().all(|&w| w == 0)
            }
            None => self.image_zero(img, m.ty, at + m.offset_bits / 8),
        }
    }

    /// A union is zero-initialized when its first named member is active
    /// and zero, or it has no named member.
    fn union_zero(&self, img: &ByteImage<'_>, members: &[Member], at: u64) -> bool {
        let first = members.iter().find(|m| !(m.bit_width.is_some() && m.name.is_empty()));
        let Some(first) = first else { return true };
        Self::active_member(img, members, at).is_some_and(|a| a.field == first.field)
            && self.member_zero(img, first, at)
    }

    /// A template parameter: its depth appears inside constraints only
    /// (`T [L <depth - 1> _] [<index - 1>] _`, clang
    /// `mangleTemplateParameter`).
    fn template_param_at(&mut self, depth: u32, index: u32) {
        if self.real_depth && !self.head_only && depth > 0 {
            self.out.push_str("TL");
            self.out.push_str(&(depth - 1).to_string());
            self.out.push('_');
            if index > 0 {
                self.out.push_str(&(index - 1).to_string());
            }
            self.out.push('_');
        } else {
            self.template_param(index);
        }
    }

    fn template_param(&mut self, index: u32) {
        if index == 0 {
            self.out.push_str("T_");
        } else {
            self.out.push('T');
            self.out.push_str(&(index - 1).to_string());
            self.out.push('_');
        }
    }

    // ---- types -----------------------------------------------------------

    /// A tag type: its name (a candidate keyed by the declaration).
    fn tag(&mut self, d: DeclId) {
        self.anon.visit(d);
        if self.try_std_abbrev(d) {
            return;
        }
        let key = Sub::Decl(self.ast.first(d));
        if self.try_sub(key) {
            return;
        }
        self.name(d, Structor::Complete);
        self.subs.push(key);
    }

    /// Desugars outer sugar of `q` for mangling, stopping at any non-alias
    /// class template specialization (matching clang's `mangleType` desugar
    /// loop) so its written arguments (e.g. `Box<void() noexcept(N)>` in C++14,
    /// or `Two<char>` reached through `first<Two<char>, typename T::X>` under
    /// `-fclang-compat=22`) are mangled rather than replaced by the canonical
    /// `Record` (WP-4238).
    fn desugar_for_mangle(&self, mut q: QualType) -> QualType {
        let types = &self.ast.types;
        loop {
            if let TypeView::TemplateSpecialization { underlying: Some(_), alias: false, .. } =
                types.view(q.ty())
            {
                return q;
            }
            let n = types.desugar_once(q);
            if n == q {
                return q;
            }
            q = n;
        }
    }

    /// Normalizes `q` for mangling (clang `mangleType` canonicalization rule,
    /// WP-4211 / WP-4238). Returns `(resolved, key, keep_sugared)`:
    /// - When `q` (before desugaring) is NOT `INSTANTIATION_DEPENDENT &&
    ///   !DEPENDENT`, canonicalizes `q` and keys substitutions by
    ///   `Sub::Type(canon)`.
    /// - When `q` IS `INSTANTIATION_DEPENDENT && !DEPENDENT`, skips
    ///   canonicalization and peels top-level sugar (`desugar_for_mangle`):
    ///   - If the peeled node is an unqualified non-alias
    ///     `TemplateSpecialization` whose canonical type is a `Record(d)`, its
    ///     written arguments are mangled while its substitution key is
    ///     `Sub::Decl(first(d))` (matching `tag(d)`).
    ///   - If the peeled node is no longer instantiation-dependent (e.g. an
    ///     alias template `first<A, T::X>` whose target `A` is non-dependent),
    ///     `top` is mangled un-canonicalized and keyed by `Sub::Type(top)`:
    ///     it matches canonical lookups iff `top` is already canonical (under
    ///     `-fclang-compat=19` alias args are canonicalized at substitution;
    ///     under `-fclang-compat=22` alias args stay sugared).
    ///   - Otherwise (`top` itself is instantiation-dependent non-dependent,
    ///     e.g. `void_t<T::X>*` or `void(*)() noexcept(N)` in C++14), `top`
    ///     occupies a non-matching substitution slot (`Sub::Opaque`).
    ///
    /// A retained written exception type also uses `Sub::Type(top)`, so
    /// repeated dependent dynamic exception specifications substitute.
    fn normalize_ty(&self, q: QualType) -> (QualType, Sub, bool) {
        let types = &self.ast.types;
        let qf = types.flags(q.ty());
        let q_inst_only =
            qf.contains(TypeFlags::INSTANTIATION_DEPENDENT) && !qf.contains(TypeFlags::DEPENDENT);
        let c = types.canonical(q);
        // A dependent dynamic exception list can mark the written type
        // dependent even though its canonical C++14 type has no spec.
        let written_exception = !q_inst_only
            && q != c
            && !types.is_dependent(c)
            && self.has_written_dependent_exception(q);
        if !q_inst_only && !written_exception {
            return (c, Sub::Type(c), false);
        }
        let top = self.desugar_for_mangle(q);
        if types.effective_quals(top).is_empty()
            && let TypeView::TemplateSpecialization { underlying: Some(u), alias: false, .. } =
                types.view(top.ty())
            && let TypeView::Record(d) = types.canonical_view(u)
        {
            return (top, Sub::Decl(self.ast.first(d)), true);
        }
        let tf = types.flags(top.ty());
        let top_inst_only =
            tf.contains(TypeFlags::INSTANTIATION_DEPENDENT) && !tf.contains(TypeFlags::DEPENDENT);
        if written_exception || !top_inst_only {
            return (top, Sub::Type(top), true);
        }
        (top, Sub::Opaque, true)
    }

    fn write_cv(&mut self, quals: Quals) {
        if quals.is_restrict() {
            self.out.push('r');
        }
        if quals.is_volatile() {
            self.out.push('V');
        }
        if quals.is_const() {
            self.out.push('K');
        }
    }

    /// The canonical type `q` = `cv ExtQual{base, word}`, in an address
    /// space: the vendor qualifier `U <name>` before the cv-qualifiers,
    /// the qualified type one candidate (clang `mangleQualifiers`;
    /// `PU3AS1Ki`, `PU8CLglobali`). `no_sub`: `q` is variably modified or
    /// opaque.
    fn ext_qual(&mut self, q: QualType, base: QualType, word: u32, key: Sub, no_sub: bool) {
        if !no_sub && self.try_sub(key) {
            return;
        }
        let quals = self.ast.types.effective_quals(q);
        let name = kiln_ast::types::AddrSpace(word).mangled();
        if !name.is_empty() {
            self.out.push('U');
            self.source_name(&name);
        }
        self.write_cv(quals);
        self.ty(base.without_quals());
        self.subs.push(key);
    }

    /// Strip only pure sugar. Clang keeps written arguments in non-alias
    /// specializations even when the canonical type is an ordinary record.
    fn desugar_exception_mangling_once(&self, q: QualType) -> QualType {
        let types = &self.ast.types;
        if matches!(types.view(q.ty()), TypeView::TemplateSpecialization { alias: false, .. }) {
            q
        } else {
            types.desugar_once(q)
        }
    }

    /// Visit the DAG of written types and argument lists once per query.
    /// A type's dependence flags can omit an instantiation-dependent
    /// exception expression whose value is already known.
    fn has_written_dependent_exception(&self, written: QualType) -> bool {
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        enum Part {
            Type(QualType),
            Args(ArgListId),
        }

        let types = &self.ast.types;
        if types.is_canonical(written.ty()) {
            return false;
        }
        let mut pending = vec![Part::Type(written)];
        let mut seen = FxHashSet::default();
        while let Some(part) = pending.pop() {
            if !seen.insert(part) {
                continue;
            }
            match part {
                Part::Type(q) => {
                    if types.is_canonical(q.ty()) {
                        continue;
                    }
                    let inner = self.desugar_exception_mangling_once(q);
                    if inner != q {
                        pending.push(Part::Type(inner));
                        continue;
                    }
                    match types.view(q.ty()) {
                        TypeView::Function(p) => {
                            let spec = types.exc_spec(&p);
                            if self.dependent_exception(spec)
                                && !matches!(
                                    types.canonical_exc(spec),
                                    ExcSpec::DependentNoexcept(_)
                                )
                            {
                                return true;
                            }
                            pending.push(Part::Type(p.ret()));
                            pending.extend(types.params(&p).iter().copied().map(Part::Type));
                        }
                        TypeView::TemplateSpecialization { args, .. } => {
                            pending.push(Part::Args(args));
                        }
                        TypeView::Pointer(t)
                        | TypeView::LValueRef(t)
                        | TypeView::RValueRef(t)
                        | TypeView::IncompleteArray(t)
                        | TypeView::MemberPointer { pointee: t, .. }
                        | TypeView::ExtQual { base: t, .. }
                        | TypeView::PackExpansion { pattern: t, .. } => {
                            pending.push(Part::Type(t));
                        }
                        TypeView::ConstantArray(a) => pending.push(Part::Type(a.elem)),
                        _ => {}
                    }
                }
                Part::Args(args) => {
                    pending.extend(types.args(args).iter().filter_map(|arg| match arg.view() {
                        ArgView::Type(t) => Some(Part::Type(t)),
                        ArgView::Pack(list) => Some(Part::Args(list)),
                        _ => None,
                    }));
                }
            }
        }
        false
    }

    fn dependent_exception(&self, spec: ExcSpec) -> bool {
        let ast = self.ast;
        match spec {
            ExcSpec::NoexceptExpr { expr, value } => {
                matches!(value, NoexceptValue::Dependent(_))
                    || ast
                        .exprs
                        .get(expr)
                        .deps()
                        .intersects(ExprDeps::TYPE_VALUE_INST | ExprDeps::UNEXPANDED_PACK)
            }
            ExcSpec::Dynamic(list) => ast
                .types
                .type_list_types(list)
                .iter()
                .any(|t| ast.types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)),
            ExcSpec::DependentNoexcept(_) => true,
            _ => false,
        }
    }

    fn ty(&mut self, q: QualType) {
        let ast = self.ast;
        // In a constraint of a member of class template `X` (mangled
        // uninstantiated, `real_depth`), `X` or `X<P...>` for its own
        // parameters is the injected-class-name: a candidate of its own
        // after the specialization it spells (clang's canonical
        // `InjectedClassNameType` mangles as its specialization type).
        if let Some(t) = self.injected_template(q) {
            let key = if self.anon.compat19 {
                Sub::Injected(t)
            } else {
                // Clang 22 keys the injected type by its record declaration
                // (getAsCXXRecordDecl), sharing it with a nested name's prefix.
                let pattern = ast.template_info(t).and_then(|info| info.pattern).unwrap_or(t);
                Sub::Decl(ast.first(pattern))
            };
            if self.try_sub(key) {
                return;
            }
            let c = ast.types.canonical(q);
            let spec = Sub::Type(c);
            if !self.try_sub(spec) {
                self.compound(c, ast.types.canonical_view(c));
                self.subs.push(spec);
            }
            self.subs.push(key);
            return;
        }
        // A qualified type inherited across a class with a dependent base
        // (`typename D::NT`, `typename D::template NTA<int>`,
        // `typename D::Nested::NT2`, or compound types wrapping one) resolves
        // through the non-dependent base under standard lookup
        // ([temp.dep.type]/5.4), while clang keeps it dependent; emit clang's
        // dependent-name mangling and substitutions (WP-4384).
        if ast.types.flags(q.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            && self.has_dep_base_type(q)
        {
            self.dep_base_ty(q);
            return;
        }
        let (q, key, keep_sugared) = self.normalize_ty(q);
        let quals = ast.types.effective_quals(q);
        let view = if keep_sugared { ast.types.view(q.ty()) } else { ast.types.canonical_view(q) };
        // Arrays carry their element's qualifiers; a vector or complex
        // type is qualified itself (`PKDv4_i`, `PKCd`).
        let is_array = matches!(
            view,
            TypeView::ConstantArray(_)
                | TypeView::IncompleteArray(_)
                | TypeView::VariableArray { .. }
                | TypeView::DependentSizedArray { .. }
        );
        // A variably modified type (a pointer to a VLA parameter type) is
        // a candidate that no later type matches: clang never uniques a
        // `VariableArrayType`, so each one written is a type of its own
        // (`PA_iPA_i` for two `int (*)[n]` parameters).
        let vm = ast.types.flags(q.ty()).intersects(TypeFlags::VARIABLY_MODIFIED);
        let no_sub = vm || key == Sub::Opaque;
        if let TypeView::ExtQual { base, word } = ast.types.view(q.ty()) {
            self.ext_qual(q, base, word, key, no_sub);
            return;
        }
        if let TypeView::DependentAddrSpace { pointee, space } = ast.types.view(q.ty()) {
            self.dependent_addr_space(q, pointee, space);
            return;
        }
        if !quals.is_empty() && !is_array {
            if !no_sub && self.try_sub(key) {
                return;
            }
            self.write_cv(quals);
            self.ty(q.without_quals());
            self.subs.push(key);
            return;
        }
        if self.ty_leaf(view) {
            return;
        }
        if !no_sub
            && matches!(view, TypeView::ConstantArray(_))
            && let Some((dims, inner)) = Self::const_array_parts(ast, q, false)
        {
            self.const_array_type(&dims, inner);
            return;
        }
        if !no_sub && self.try_sub(key) {
            return;
        }
        self.compound(q, view);
        self.subs.push(key);
    }

    fn intern_const_array(&mut self, dims: Vec<u64>, elem: QualType) -> Sub {
        if let Some(i) = self.const_arrays.iter().position(|(d, e)| *d == dims && *e == elem) {
            return Sub::ConstArray(i as u32);
        }
        let i = self.const_arrays.len() as u32;
        self.const_arrays.push((dims, elem));
        Sub::ConstArray(i)
    }

    /// Unpacks nested canonical `ConstantArray` dimensions and the innermost
    /// canonical element type. When `strip_cv` is true, cv-qualifiers carried
    /// on the array layers and the innermost element type are dropped (clang
    /// `QualType::getUnqualifiedType()` in `mangleValueInTemplateArg`,
    /// WP-4356).
    fn const_array_parts(
        ast: &Ast,
        mut q: QualType,
        strip_cv: bool,
    ) -> Option<(Vec<u64>, QualType)> {
        let mut dims = Vec::new();
        let mut quals = 0u8;
        loop {
            let c = ast.types.canonical(q);
            quals |= c.quals_bits();
            if let TypeView::ConstantArray(a) = ast.types.canonical_view(c) {
                dims.push(a.size);
                q = a.elem;
            } else {
                if dims.is_empty() {
                    return None;
                }
                let elem = if strip_cv { c.without_quals() } else { QualType::new(c.ty(), quals) };
                return Some((dims, elem));
            }
        }
    }

    /// Mangles a canonical `ConstantArray` type from its unpacked dimensions
    /// and innermost element type, registering each nested suffix with
    /// [`Sub::ConstArray`] so `int[2]` and cv-stripped `const int[2]` share
    /// substitutions (WP-4356).
    fn const_array_type(&mut self, dims: &[u64], elem: QualType) {
        let key = self.intern_const_array(dims.to_vec(), elem);
        if self.try_sub(key) {
            return;
        }
        self.out.push('A');
        self.out.push_str(&dims[0].to_string());
        self.out.push('_');
        if dims.len() > 1 {
            self.const_array_type(&dims[1..], elem);
        } else {
            self.ty(elem);
        }
        self.subs.push(key);
    }

    /// Mangles a non-compound type leaf (builtin, tag, `auto` placeholder, or
    /// undeduced class template name) that owns or skips its own substitution.
    fn ty_leaf(&mut self, view: TypeView) -> bool {
        let ast = self.ast;
        match view {
            // A vendor extended type (`u <source-name>`) is substitutable:
            // the SVE types and `std::meta::info` (`u6__info`, §8.3 of
            // spec/reflection.md; GCC's `Dm` is not).
            TypeView::Builtin(b)
                if !b.is_sizeless()
                    && (b != BuiltinType::MetaInfo
                        || self.anon.refl_mode == ReflectionMangling::Gcc) =>
            {
                self.out.push_str(self.builtin_str(b));
                true
            }
            TypeView::Record(d) | TypeView::Enum(d) => {
                self.tag(d);
                true
            }
            // An undeduced `auto` / `decltype(auto)` is not a candidate
            // (clang `isTypeSubstitutable`, ABI compat > Clang 6).
            // A constrained placeholder (`Dk`/`DK <type-constraint>`) is
            // not a candidate either.
            TypeView::Auto { keyword, concept: Some(c), args, .. } if !self.unconstrained() => {
                self.out.push_str(match keyword {
                    kiln_ast::types::AutoKeyword::DecltypeAuto => "DK",
                    _ => "Dk",
                });
                let args: Vec<ArgView> = args
                    .map(|l| {
                        ast.types.args(l).iter().map(kiln_ast::types::TemplateArg::view).collect()
                    })
                    .unwrap_or_default();
                self.type_constraint(c, &args);
                true
            }
            TypeView::Auto { keyword, .. } => {
                self.out.push_str(match keyword {
                    kiln_ast::types::AutoKeyword::DecltypeAuto => "Dc",
                    _ => "Da",
                });
                true
            }
            // A class template name to deduce arguments for (`cvNS0_14transform_viewE_`
            // for `transform_view(r, f)`, `nw_1Apifp_E` for `new A(t)`): its
            // template name without the pattern's `<abi-tags>` (clang
            // `mangleType(const DeducedTemplateSpecializationType *)` mangles
            // the `TemplateDecl`, and `template_name` owns its substitution).
            TypeView::DeducedTemplateSpecialization { name, deduced }
                if deduced.is_none_or(|d| d == QualType::DEPENDENT) =>
            {
                let saved = self.untagged.take();
                self.untagged = ast.types.template_decl(name);
                self.template_name(name);
                self.untagged = saved;
                true
            }
            _ => false,
        }
    }

    /// A substitutable type other than a qualified type, builtin or tag.
    /// clang `mangleAArch64FixedSveVectorType`: a specialization
    /// `__SVE_VLS<T, N>` of a dummy template, T the sizeless type and N the
    /// vector bits.
    fn sve_fixed(&mut self, elem: QualType, count: u32, kind: VectorKind) {
        let (b, bits) = sve_fixed_builtin(self.ast, elem, count, kind);
        self.out.push_str("9__SVE_VLSI");
        self.out.push_str(self.builtin_str(b));
        self.out.push_str("Lj");
        self.out.push_str(&bits.to_string());
        self.out.push_str("EE");
    }

    /// `A [<bound>] _ <element type>` for the three array views of
    /// [`Mangler::compound`].
    fn array_type(&mut self, q: QualType, view: TypeView) {
        let ast = self.ast;
        match view {
            TypeView::ConstantArray(a) => {
                self.out.push('A');
                self.out.push_str(&a.size.to_string());
                self.out.push('_');
                self.ty(QualType::new(a.elem.ty(), a.elem.quals_bits() | q.quals_bits()));
            }
            TypeView::IncompleteArray(e) => {
                self.out.push_str("A_");
                self.ty(QualType::new(e.ty(), e.quals_bits() | q.quals_bits()));
            }
            // A variable-length array (a Clang extension in C++) is only
            // ever named in a parameter type (`int (*)[n]`), where clang's
            // canonical parameter type replaces every bound by `*`
            // (`getVariableArrayDecayedType`): `A_ <element type>`.
            TypeView::VariableArray { elem, .. } => {
                self.out.push_str("A_");
                self.ty(QualType::new(elem.ty(), elem.quals_bits() | q.quals_bits()));
            }
            // `A <dimension expression> _ <element type>`: a bound that
            // names a template parameter (`T[N]`) keeps the overloads on
            // `const char (&)[N]` and `const wchar_t (&)[N]` apart.
            TypeView::DependentSizedArray { elem, size } => {
                let size = match size {
                    ExprOperand::Profile(p) => {
                        ast.types.expr_origin(q.ty(), p).map_or(size, ExprOperand::Expr)
                    }
                    ExprOperand::Expr(_) => size,
                };
                self.dependent_type_expression("A", size);
                self.out.push('_');
                self.ty(elem);
            }
            _ => {}
        }
    }

    fn compound(&mut self, q: QualType, view: TypeView) {
        let ast = self.ast;
        match view {
            TypeView::Pointer(p) => {
                self.out.push('P');
                self.ty(p);
            }
            TypeView::LValueRef(p) => {
                self.out.push('R');
                self.ty(p);
            }
            TypeView::RValueRef(p) => {
                self.out.push('O');
                self.ty(p);
            }
            TypeView::ConstantArray(_)
            | TypeView::IncompleteArray(_)
            | TypeView::VariableArray { .. }
            | TypeView::DependentSizedArray { .. } => self.array_type(q, view),
            TypeView::Function(p) => self.function_type(q, &p, true, true),
            TypeView::MemberPointer { pointee, class } => self.member_pointer(pointee, class),
            TypeView::Complex(e) => {
                self.out.push('C');
                self.ty(e);
            }
            // clang `mangleType(const PackIndexingType *)`: the selected
            // type once substituted, else the pattern alone (the index is
            // not encoded); the indexing type itself is still a candidate
            // after its pattern (spec/landed/abi/WP-1029.md).
            TypeView::PackIndexing { pattern, selected, .. } => {
                self.ty(selected.unwrap_or(pattern));
            }
            TypeView::Atomic(e) => {
                self.out.push_str("U7_Atomic");
                self.ty(e);
            }
            TypeView::Vector { elem, count, kind, .. }
                if matches!(kind, VectorKind::Neon | VectorKind::NeonPoly) =>
            {
                let name = self.neon_vector_name(elem, count, kind == VectorKind::NeonPoly);
                self.out.push_str(&name.len().to_string());
                self.out.push_str(&name);
            }
            TypeView::Vector { elem, count, kind, .. } if kind.is_sve_fixed() => {
                self.sve_fixed(elem, count, kind);
            }
            TypeView::Vector { elem, count, .. } => {
                self.out.push_str("Dv");
                self.out.push_str(&count.to_string());
                self.out.push('_');
                self.ty(elem);
            }
            // `Dv <dimension expression> _ <element type>` (dep.rs).
            TypeView::DependentVector { elem, size, .. } => self.dependent_vector(q, elem, size),
            TypeView::BitInt { signed, width, .. } => {
                self.out.push_str(if signed { "DB" } else { "DU" });
                self.out.push_str(&width.to_string());
                self.out.push('_');
            }
            // `DB <expression> _` / `DU <expression> _`: `_BitInt(N)` of a
            // template parameter (clang `mangleType(const
            // DependentBitIntType *)`).
            TypeView::DependentBitInt { signed, width } => self.dependent_bitint(q, signed, width),
            TypeView::TemplateTypeParm(d) => {
                let (depth, idx) = ast
                    .template_parm(d)
                    .map_or((0, 0), |p| (u32::from(p.depth), u32::from(p.index)));
                self.template_param_at(depth, idx);
            }
            TypeView::CanonTemplateTypeParm { depth, index, .. } => {
                self.template_param_at(depth, index);
            }
            TypeView::PackExpansion { pattern, .. } => {
                self.out.push_str("Dp");
                self.ty(pattern);
            }
            TypeView::Builtin(b) => self.out.push_str(self.builtin_str(b)),
            // A value-dependent argument mangles as the expression written
            // by the spelling that created the canonical type (clang keeps
            // that spelling's expressions in its canonical node, spec/abi.md
            // §8.15): the origin list in place of the canonical profiles.
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.dependent_tst(name, ast.types.arg_origin(q.ty()).unwrap_or(args));
            }
            TypeView::DependentName { keyword, nns, name } => {
                self.dependent_name(keyword, nns, name);
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. } => {
                let args = ast.types.arg_origin(q.ty()).unwrap_or(args);
                self.dependent_template_spec(nns, name, args);
            }
            TypeView::DependentDecltype(p) => {
                self.dependent_decltype(ast.types.expr_origin(q.ty(), p));
            }
            // A dependent `typeof_unqual(T)` (canonical dependent node):
            // vendor-extended type carrying its operand so distinct
            // template parameters mangle distinctly; a type-dependent
            // GNU `typeof(e)` mangles as clang's bare `u6typeof`.
            TypeView::TypeOf { operand: TypeOfOperand::Type(t), unqual: true, .. } => {
                self.vendor_unary("typeof_unqual", t);
            }
            TypeView::TypeOf { .. } => self.out.push_str("u6typeof"),
            // A type pack substituted into a pattern that still names an
            // unexpanded dependent pack (`tl<T, U>...` in a member template
            // of `ty<T...>`): clang 19 and 22 write the vendor token
            // `_SUBSTPACK_` (`mangleType(const SubstTemplateTypeParmPackType
            // *)`), a substitution candidate like any type (WP-1214).
            TypeView::SubstTemplateTypeParmPack { .. } => self.out.push_str("_SUBSTPACK_"),
            // A dependent transform: `u <vendor builtin name> I <base> E`.
            TypeView::UnaryTransform { kind, base, .. } => {
                self.vendor_unary(kind.spelling(), base);
            }
            // Never reached by a mangled name (audit, WP-1355): the sugar
            // views and a deduced placeholder canonicalize away; `Invalid`
            // stops code generation; `ExtQual` is mangled before the
            // match (its vendor qualifier); an `UnresolvedUsing` type is
            // only named in a class template's pattern, whose members are
            // mangled once instantiated. A dependent splice type
            // (`typename [:r:]`) is reflection mangling, still open
            // (spec/reflection.md §8.3).
            _ => self.unknown_type(),
        }
    }

    fn vendor_unary(&mut self, name: &str, operand: QualType) {
        self.out.push('u');
        self.source_name(name);
        self.out.push('I');
        self.ty(operand);
        self.out.push('E');
    }

    /// <pointer-to-member-type> ::= M <class type> <member type>; a
    /// member function's cv-qualifiers precede its function type.
    fn member_pointer(&mut self, pointee: QualType, class: kiln_ast::ids::TypeId) {
        let ast = self.ast;
        self.out.push('M');
        self.ty(QualType::unqual(class));
        if ast.types.flags(pointee.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            && self.has_dep_base_type(pointee)
        {
            self.ty(pointee);
            return;
        }
        if let TypeView::Function(p) = ast.types.view(pointee.ty()) {
            // A retained written exception type shares the normal type
            // substitution, including across member and free pointers.
            if matches!(self.normalize_ty(pointee), (_, Sub::Type(_), true)) {
                self.ty(pointee);
                return;
            }
            // Clang `mangleType(const MemberPointerType *)`: when the pointee
            // is directly a `FunctionProtoType` (the canonical form), emit the
            // function type directly without looking up substitutions and push
            // a non-matching substitution slot (a canonical member function
            // type does not substitute with a non-member function type or
            // another class's member function type). When the pointee is
            // sugared (e.g. `Paren` or `Typedef` inside a non-canonical
            // instantiation-dependent `MemberPointerType`), fall through to
            // `self.ty(pointee)` (WP-4238).
            self.function_type(pointee, &p, true, true);
            self.subs.push(Sub::Opaque);
        } else {
            self.ty(pointee);
        }
    }

    /// A function type's calling convention as a vendor qualifier (clang
    /// `mangleExtFunctionInfo` / `getCallingConvQualifierName`): only
    /// `ms_abi`, `swiftcall` and `swiftasynccall` are spelled; every other
    /// convention mangles as the default one (WP-808).
    fn cc_qualifier(&mut self, p: &FuncProto) {
        use kiln_ast::types::CallConv as C;
        let q = match p.info().cc() {
            C::Win64 => "ms_abi",
            C::Swift => "swiftcall",
            C::SwiftAsync => "swiftasynccall",
            _ => return,
        };
        self.out.push('U');
        self.source_name(q);
    }

    /// `<exception-spec> ::= DO <expression> E` for a value-dependent or
    /// instantiation-dependent `noexcept(expr)` on a function type (WP-4211).
    fn noexcept_expr(&mut self, e: ExprId) {
        let (len, subs) = (self.out.len(), self.subs.len());
        self.out.push_str("DO");
        let saved_failed = self.failed.take();
        if self.expression(e) {
            self.out.push('E');
            self.failed = saved_failed;
            return;
        }
        let at = self.failed.unwrap_or(e);
        self.anon.unmangleable.push(at);
        self.failed = saved_failed;
        self.out.truncate(len);
        self.subs.truncate(subs);
    }

    /// <function-type> ::= [U <cc>] [<CV>] [<exception-spec>] F [Y] <return>
    /// <params> [<ref>] E. The `<CV>` are the function type's own method
    /// qualifiers, so a member pointer's pointee and an abominable type
    /// mangle alike; `cc` is false where the caller wrote the convention;
    /// `exc` false leaves out the exception specification.
    fn function_type(&mut self, q: QualType, p: &FuncProto, cc: bool, exc: bool) {
        let ast = self.ast;
        // clang 20 `mangleType(const FunctionProtoType *)`: the SME
        // attributes wrap the type as `11__SME_ATTRSI <type> Lj<bits>E E`
        // (AAPCS64 `AAPCSBitmaskSME`); clang 19 drops them (WP-1426).
        let sme = if self.anon.compat19 { 0 } else { p.info().sme() };
        if sme != 0 {
            self.out.push_str("11__SME_ATTRSI");
        }
        if cc {
            self.cc_qualifier(p);
        }
        // The `this` qualifiers of an abominable function type (clang
        // `mangleType(const FunctionProtoType *)`'s method quals): `K` in
        // `M1SKFivE` and in a deduced `KFiiE` (WP-818).
        let mq = p.info().this_quals();
        if mq.is_restrict() {
            self.out.push('r');
        }
        if mq.is_volatile() {
            self.out.push('V');
        }
        if mq.is_const() {
            self.out.push('K');
        }
        if exc {
            self.function_type_exception(q, ast.types.exc_spec(p));
        }
        self.out.push('F');
        let saved = self.fn_depth;
        self.fn_depth = (saved.0 + 1, true);
        self.ty(p.ret());
        self.fn_depth.1 = false;
        let params: Vec<QualType> = ast.types.params(p).to_vec();
        if params.is_empty() && !p.variadic() {
            self.out.push('v');
        }
        for (i, x) in params.into_iter().enumerate() {
            // clang `mangleExtParameterInfo`: a parameter ABI is a vendor
            // qualifier, not a substitution candidate, of a function
            // type's parameter only (`U13swift_context`; WP-1745).
            let abi = ast.types.param_abi(p.info(), i).spelling();
            if !abi.is_empty() {
                self.out.push('U');
                self.out.push_str(&abi.len().to_string());
                self.out.push_str(abi);
            }
            self.ty(self.param_type(x));
        }
        self.fn_depth = saved;
        if p.variadic() {
            self.out.push('z');
        }
        match p.info().ref_qual() {
            RefQual::LValue => self.out.push('R'),
            RefQual::RValue => self.out.push('O'),
            RefQual::None => {}
        }
        self.out.push('E');
        if sme != 0 {
            self.out.push_str("Lj");
            self.out.push_str(&sme.to_string());
            self.out.push_str("EE");
        }
    }

    /// `DO <expression> E` and `Dw <type>+ E` name dependent exception
    /// specifications before entering the nested prototype scope.
    /// A non-dependent non-throwing type uses `Do` if the type passed
    /// here still carries its specification. Canonical C++14 function
    /// types have none, but a retained written prototype can have one.
    fn function_type_exception(&mut self, q: QualType, spec: ExcSpec) {
        let ast = self.ast;
        if (spec.is_nothrow() || self.dependent_exception(spec))
            && let Some(f) = &mut self.anon.facts
        {
            f.exception_spec = true;
        }
        match spec {
            ExcSpec::DependentNoexcept(p) => {
                if let Some(e) = ast.types.expr_origin(q.ty(), p) {
                    self.noexcept_expr(e);
                } else {
                    self.dependent_type_expression("DO", ExprOperand::Profile(p));
                    self.out.push('E');
                }
            }
            ExcSpec::NoexceptExpr { expr, .. } if self.dependent_exception(spec) => {
                self.noexcept_expr(expr);
            }
            ExcSpec::Dynamic(list) if self.dependent_exception(spec) => {
                self.out.push_str("Dw");
                for &ex in ast.types.type_list_types(list) {
                    self.ty(ex);
                }
                self.out.push('E');
            }
            _ if spec.is_nothrow() => {
                self.out.push_str("Do");
            }
            _ => {}
        }
    }
}

/// The <builtin-type> code of `b`.
pub fn builtin_code(b: BuiltinType) -> &'static str {
    use BuiltinType as B;
    match b {
        B::Void => "v",
        B::Bool => "b",
        B::Char => "c",
        B::SChar => "a",
        B::UChar => "h",
        B::WChar => "w",
        B::Char8 => "Du",
        B::Char16 => "Ds",
        B::Char32 => "Di",
        B::Short => "s",
        B::UShort => "t",
        B::Int => "i",
        B::UInt => "j",
        B::Long => "l",
        B::ULong => "m",
        B::LongLong => "x",
        B::ULongLong => "y",
        B::Int128 => "n",
        B::UInt128 => "o",
        B::Float16 => "DF16_",
        B::BFloat16 => "DF16b",
        B::Float => "f",
        B::Double => "d",
        B::LongDouble => "e",
        B::Float128 => "g",
        B::Float32 => "DF32_",
        B::Float64 => "DF64_",
        B::StdFloat128 => "DF128_",
        // GCC's `_FloatNx` (Itanium `DF <number> x`).
        B::Float32x => "DF32x",
        B::Float64x => "DF64x",
        B::Half => "Dh",
        B::NullPtr => "Dn",
        B::SvInt8 => "u10__SVInt8_t",
        B::SvInt16 => "u11__SVInt16_t",
        B::SvInt32 => "u11__SVInt32_t",
        B::SvInt64 => "u11__SVInt64_t",
        B::SvUint8 => "u11__SVUint8_t",
        B::SvUint16 => "u12__SVUint16_t",
        B::SvUint32 => "u12__SVUint32_t",
        B::SvUint64 => "u12__SVUint64_t",
        B::SvFloat16 => "u13__SVFloat16_t",
        B::SvFloat32 => "u13__SVFloat32_t",
        B::SvFloat64 => "u13__SVFloat64_t",
        B::SvBfloat16 => "u14__SVBfloat16_t",
        B::SvBool => "u10__SVBool_t",
        B::SvCount => "u11__SVCount_t",
        // The FP8 types (WP-1791). `__mfp8` is a vendor type clang does
        // not make a substitution candidate (`_Z1fu6__mfp8u6__mfp8`).
        B::SvMfloat8 => "u13__SVMfloat8_t",
        B::MFloat8 => "u6__mfp8",
        // The SVE tuple types mangle as their ACLE names (clang
        // `AArch64SVEACLETypes.def`; WP-810).
        B::SvInt8x2 => "10svint8x2_t",
        B::SvInt16x2 => "11svint16x2_t",
        B::SvInt32x2 => "11svint32x2_t",
        B::SvInt64x2 => "11svint64x2_t",
        B::SvUint8x2 => "11svuint8x2_t",
        B::SvUint16x2 => "12svuint16x2_t",
        B::SvUint32x2 => "12svuint32x2_t",
        B::SvUint64x2 => "12svuint64x2_t",
        B::SvFloat16x2 => "13svfloat16x2_t",
        B::SvFloat32x2 => "13svfloat32x2_t",
        B::SvFloat64x2 => "13svfloat64x2_t",
        B::SvBfloat16x2 => "14svbfloat16x2_t",
        B::SvInt8x3 => "10svint8x3_t",
        B::SvInt16x3 => "11svint16x3_t",
        B::SvInt32x3 => "11svint32x3_t",
        B::SvInt64x3 => "11svint64x3_t",
        B::SvUint8x3 => "11svuint8x3_t",
        B::SvUint16x3 => "12svuint16x3_t",
        B::SvUint32x3 => "12svuint32x3_t",
        B::SvUint64x3 => "12svuint64x3_t",
        B::SvFloat16x3 => "13svfloat16x3_t",
        B::SvFloat32x3 => "13svfloat32x3_t",
        B::SvFloat64x3 => "13svfloat64x3_t",
        B::SvBfloat16x3 => "14svbfloat16x3_t",
        B::SvInt8x4 => "10svint8x4_t",
        B::SvInt16x4 => "11svint16x4_t",
        B::SvInt32x4 => "11svint32x4_t",
        B::SvInt64x4 => "11svint64x4_t",
        B::SvUint8x4 => "11svuint8x4_t",
        B::SvUint16x4 => "12svuint16x4_t",
        B::SvUint32x4 => "12svuint32x4_t",
        B::SvUint64x4 => "12svuint64x4_t",
        B::SvFloat16x4 => "13svfloat16x4_t",
        B::SvFloat32x4 => "13svfloat32x4_t",
        B::SvFloat64x4 => "13svfloat64x4_t",
        B::SvBfloat16x4 => "14svbfloat16x4_t",
        B::SvBoolx2 => "10svboolx2_t",
        B::SvBoolx4 => "10svboolx4_t",
        B::SvMfloat8x2 => "13svmfloat8x2_t",
        B::SvMfloat8x3 => "13svmfloat8x3_t",
        B::SvMfloat8x4 => "13svmfloat8x4_t",
        // The vendor placeholder for `std::meta::info` until WP-102
        // (GCC 16.1 writes `Dm`; spec/reflection.md §8.3).
        B::MetaInfo => "u6__info",
        // The expression-only placeholders (`Dependent`, `Overload`,
        // `BoundMember`, `BuiltinFn`) and `Error` are never the type of a
        // mangled entity or argument.
        _ => "u7unknown",
    }
}

fn base36(mut n: usize) -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    if n == 0 {
        return "0".to_owned();
    }
    let mut v = Vec::new();
    while n > 0 {
        v.push(DIGITS[n % 36]);
        n /= 36;
    }
    v.reverse();
    String::from_utf8(v).unwrap_or_default()
}

/// The Itanium <operator-name> of `op` declared with `arity` operands
/// (the implicit object parameter included): `+ - * &` with one operand
/// are the unary forms.
pub fn operator_code(op: OverloadedOperator, arity: usize) -> &'static str {
    use OverloadedOperator as O;
    let unary = arity == 1;
    match op {
        O::New => "nw",
        O::ArrayNew => "na",
        O::Delete => "dl",
        O::ArrayDelete => "da",
        O::Plus if unary => "ps",
        O::Minus if unary => "ng",
        O::Star if unary => "de",
        O::Amp if unary => "ad",
        O::Plus => "pl",
        O::Minus => "mi",
        O::Star => "ml",
        O::Amp => "an",
        O::Slash => "dv",
        O::Percent => "rm",
        O::Caret => "eo",
        O::Pipe => "or",
        O::Tilde => "co",
        O::Exclaim => "nt",
        O::Equal => "aS",
        O::Less => "lt",
        O::Greater => "gt",
        O::PlusEqual => "pL",
        O::MinusEqual => "mI",
        O::StarEqual => "mL",
        O::SlashEqual => "dV",
        O::PercentEqual => "rM",
        O::CaretEqual => "eO",
        O::AmpEqual => "aN",
        O::PipeEqual => "oR",
        O::LessLess => "ls",
        O::GreaterGreater => "rs",
        O::LessLessEqual => "lS",
        O::GreaterGreaterEqual => "rS",
        O::EqualEqual => "eq",
        O::ExclaimEqual => "ne",
        O::LessEqual => "le",
        O::GreaterEqual => "ge",
        O::Spaceship => "ss",
        O::AmpAmp => "aa",
        O::PipePipe => "oo",
        O::PlusPlus => "pp",
        O::MinusMinus => "mm",
        O::Comma => "cm",
        O::ArrowStar => "pm",
        O::Arrow => "pt",
        O::Call => "cl",
        O::Subscript => "ix",
        O::Coawait => "aw",
    }
}

/// A subobject designation recovered from a byte offset.
#[derive(Default)]
struct LvaluePath {
    /// Type of the object reached by the designator, including its cv.
    object_ty: Option<QualType>,
    /// The path has at least one entry.
    nonempty: bool,
    /// One past the end of an array or complete object (`p`).
    past_end: bool,
    /// `<union-selector>*`.
    selectors: String,
}

/// `width` bits starting at bit `start` of little-endian `bytes`, as
/// normalized words; bits past the end read as zero.
fn read_bits(bytes: &[u8], start: u64, width: u32) -> Vec<u64> {
    let mut w = vec![0u64; kiln_ast::consts::IntBits::words_for(width)];
    for i in 0..u64::from(width) {
        let b = start + i;
        let set = bytes.get((b / 8) as usize).is_some_and(|&x| x >> (b % 8) & 1 != 0);
        if set {
            w[(i / 64) as usize] |= 1 << (i % 64);
        }
    }
    w
}

/// `n` (at most 16) little-endian bytes at `at`.
fn read_le(bytes: &[u8], at: u64, n: u32) -> u128 {
    (0..u64::from(n.min(16))).rev().fold(0u128, |acc, i| {
        (acc << 8) | u128::from(bytes.get((at + i) as usize).copied().unwrap_or(0))
    })
}

/// For the unnamed variable of a namespace-scope anonymous union, the
/// union's first named data member, looking through nested anonymous
/// records (clang `getFirstNamedDataMember`).
fn anon_union_var_field(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if ast.decls.get(d).kind() != DeclKind::Var || !decl_name(ast, d).is_empty() {
        return None;
    }
    first_named_field(ast, ast.types.as_record(ast.decls.get(d).ty()?)?)
}

fn first_named_field(ast: &Ast, r: DeclId) -> Option<DeclId> {
    if !decl_name(ast, r).is_empty() {
        return None;
    }
    ast.members(r).filter(|&m| ast.decls.get(m).kind() == DeclKind::Field).find_map(|f| {
        if decl_name(ast, f).is_empty() {
            first_named_field(ast, ast.types.as_record(ast.decls.get(f).ty()?)?)
        } else {
            Some(f)
        }
    })
}

/// The sizeless SVE builtin a fixed-length SVE vector of `count` `elem`
/// (`kind` [`VectorKind::SveFixedData`] or a predicate's bytes) was made
/// from, and its `arm_sve_vector_bits` value.
pub fn sve_fixed_builtin(
    ast: &Ast,
    elem: QualType,
    count: u32,
    kind: VectorKind,
) -> (BuiltinType, u32) {
    use BuiltinType as B;
    if kind == VectorKind::SveFixedPredicate {
        return (B::SvBool, count * 64);
    }
    let (b, bits) = match ast.types.builtin(elem) {
        Some(B::SChar | B::Char) => (B::SvInt8, 8),
        Some(B::UChar) => (B::SvUint8, 8),
        Some(B::Short) => (B::SvInt16, 16),
        Some(B::UShort) => (B::SvUint16, 16),
        Some(B::Int) => (B::SvInt32, 32),
        Some(B::UInt) => (B::SvUint32, 32),
        Some(B::Long | B::LongLong) => (B::SvInt64, 64),
        Some(B::ULong | B::ULongLong) => (B::SvUint64, 64),
        Some(B::Half) => (B::SvFloat16, 16),
        Some(B::BFloat16) => (B::SvBfloat16, 16),
        Some(B::MFloat8) => (B::SvMfloat8, 8),
        Some(B::Double) => (B::SvFloat64, 64),
        _ => (B::SvFloat32, 32),
    };
    (b, count * bits)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::builder::AstBuilder;
    use kiln_ast::consts::{ByteImage, PtrBase, Reloc, Scalar, UnionPath};
    use kiln_ast::ids::QualType;
    use kiln_ast::types::{TargetTypes, TypeContext};
    use kiln_source::symbol::Interner;

    use super::*;

    /// Every counter kept between manglings is relevant to the outcome
    /// sequence until shown independent of the first use of a symbol.
    #[test]
    fn first_use_counters_are_counted_and_cleared_together() {
        let source = include_str!("mangle.rs");
        let (_, fields) = source.split_once("pub struct AnonIds {").unwrap();
        let fields: Vec<_> = fields
            .lines()
            .take_while(|l| *l != "}")
            .map(str::trim)
            .filter(|l| !l.starts_with("//"))
            .filter_map(|l| l.split_once(':').map(|p| p.0))
            .collect();
        assert_eq!(
            fields,
            [
                "trace",
                "ids",
                "per_fn",
                "settled",
                "doubts",
                "gnu_qualifiers",
                "gnu",
                "local_tags",
                "unnamed_tags",
                "abi_tags",
                "refl_literals",
                "refl_mode",
                "unmangleable",
                "unlaid_mptrs",
                "compat19",
                "untagged",
                "const_objects",
                "facts",
            ]
        );
        // Only ids (including per_fn) and const_objects count in first-use
        // order. The tag tables count in declaration order. refl_literals
        // counts work and contributes no number to a symbol.
        let mut ids = AnonIds::new();
        assert_eq!(ids.numbers_taken(), 0);
        assert!(!ids.take_order_dependent_ids());
        ids.ids.insert(DeclId::new(1), 0);
        ids.per_fn.insert(DeclId::new(2), 1);
        assert_eq!(ids.numbers_taken(), 1);
        assert!(ids.take_order_dependent_ids());
        assert!(ids.per_fn.is_empty());
        assert_eq!(ids.numbers_taken(), 0);
        ids.const_objects.insert(ConstValueId::new(3), 0);
        assert_eq!(ids.numbers_taken(), 1);
        assert!(ids.take_order_dependent_ids());
        assert_eq!(ids.numbers_taken(), 0);
    }

    /// WP-4286: `Vis` (`is_internal_symbol`) must memoize `TemplateParamObject`
    /// declarations and `ConstValueId`s so a 30-level shared pointer DAG takes
    /// linear time rather than `2^30` visits.
    #[test]
    fn vis_memoizes_shared_tpo_dag() {
        const DEPTH: usize = 30;
        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(interner, TypeContext::new(TargetTypes::default()));
        let void_ptr = ast.types.pointer_to(QualType::new(QualType::VOID.ty(), 1));
        let arr2_void_ptr = ast.types.constant_array(void_ptr, 2, None);

        let leaf_agg = ast
            .consts
            .push_aggregate(ByteImage {
                ty: arr2_void_ptr,
                bytes: &[0u8; 16],
                relocs: &[],
                padding: &[],
                unions: &[],
            })
            .expect("push leaf agg");
        let mut cur_tpo = AstBuilder::new(&mut ast).template_param_object(arr2_void_ptr, leaf_agg);

        for _ in 0..DEPTH {
            let p = ast
                .consts
                .push_scalar(Scalar::Pointer {
                    ty: void_ptr,
                    base: PtrBase::Decl(cur_tpo),
                    offset: 0,
                    designated: None,
                    past: false,
                    unions: UnionPath::NONE,
                })
                .expect("push pointer");
            let relocs = [Reloc { at: 0, value: p }, Reloc { at: 8, value: p }];
            let agg = ast
                .consts
                .push_aggregate(ByteImage {
                    ty: arr2_void_ptr,
                    bytes: &[0u8; 16],
                    relocs: &relocs,
                    padding: &[],
                    unions: &[],
                })
                .expect("push agg");
            cur_tpo = AstBuilder::new(&mut ast).template_param_object(arr2_void_ptr, agg);
        }

        let mut vis = Vis::new(&ast);
        assert!(!vis.is_internal_symbol(cur_tpo));
        assert!(
            vis.value_visits <= 2 * DEPTH + 4,
            "expected linear value visits in Vis, got {}",
            vis.value_visits
        );
        assert!(!is_internal_symbol(&ast, cur_tpo));

        // WP-4354: a `spec_has_linkage` Vis delegates to a single shared inner
        // non-spec Vis so repeated queries hit `VisMemo::Done` in O(1) without
        // retaining `InProgress` or leaking `saw_cycle`.
        let mut spec_vis = Vis { spec_has_linkage: true, ..Vis::new(&ast) };
        assert!(!spec_vis.is_internal_symbol(cur_tpo));
        let visits_first = spec_vis.inner.as_ref().expect("inner vis created").value_visits;
        assert!(visits_first <= 2 * DEPTH + 4);
        spec_vis.inner.as_mut().unwrap().saw_cycle = true;
        assert!(!spec_vis.is_internal_symbol(cur_tpo));
        let inner = spec_vis.inner.as_ref().unwrap();
        assert_eq!(inner.value_visits, visits_first, "second query must hit inner Done memo");
        assert!(!inner.saw_cycle, "inner_non_spec must reset stale saw_cycle");
    }
}
