//! Symbol visibility of a declaration on the finished unit (spec/ast.md
//! §29.3, spec/codegen.md §8; WP-3851): clang's `getLVForDecl`,
//! visibility part, without the code-generation parts (`dso_local`, the
//! default visibility LLVM requires of a local symbol, what a declaration
//! that is not a definition takes). Code generation and tooling clients
//! share this one implementation.

use std::cell::{Cell, RefCell};

use kiln_source::fx::FxHashMap;

use crate::Ast;
use crate::attr::{AttrKind, AttrNode};
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::DeclKind;
use crate::ids::{ArgListId, DeclId, QualType, TypeId};
use crate::linkage::Linkage;
use crate::templates::SpecKind;
use crate::types::{ArgView, TemplateName, TypeView};

/// An ELF symbol visibility (clang `Visibility`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Visibility {
    /// `default`: exported.
    #[default]
    Default,
    /// `hidden`: not exported from the shared object.
    Hidden,
    /// `protected`: exported, not preemptible.
    Protected,
}

/// Whether a visibility query asks for value visibility or type visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VisKind {
    /// Value visibility (`visibility` attribute): functions and variables.
    Value,
    /// Type visibility (`type_visibility` attribute, falling back to
    /// `visibility`): classes, enumerations, vtables, VTTs and RTTI.
    Type,
}

/// Hidden < protected < default (clang's `Visibility` order).
const fn rank(v: Visibility) -> u8 {
    match v {
        Visibility::Hidden => 0,
        Visibility::Protected => 1,
        Visibility::Default => 2,
    }
}

/// The command-line inputs of the visibility rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibilityOptions {
    /// The visibility of a value (function, variable) that names none
    /// (`-fvisibility=`; `hidden` under `-fvisibility-ms-compat`; clang
    /// `ValueVisibilityMode`).
    pub value: Visibility,
    /// The visibility of a type (its vtable, VTT, RTTI) that names none:
    /// `value`, except default under `-fvisibility-ms-compat` (clang
    /// `TypeVisibilityMode`).
    pub ty: Visibility,
    /// `-fvisibility-inlines-hidden`: an inline function that names no
    /// visibility is hidden (clang `InlineVisibilityHidden`).
    pub inlines_hidden: bool,
    /// The clang release followed (`-fclang-compat=`): from 22 a function
    /// template specialization also takes its template's visibility.
    pub clang_compat: u32,
}

impl Default for VisibilityOptions {
    /// No visibility flag, clang 22.
    fn default() -> Self {
        Self {
            value: Visibility::Default,
            ty: Visibility::Default,
            inlines_hidden: false,
            clang_compat: 22,
        }
    }
}

/// clang's `LinkageInfo` visibility part: a visibility and whether it came
/// from an attribute or pragma. Explicit visibility can be inherited from
/// a class or namespace, a template argument, or a variable's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lv {
    /// The visibility.
    pub vis: Visibility,
    /// Whether an attribute or pragma gave the resulting visibility,
    /// directly or through another declaration or type.
    pub explicit: bool,
}

impl Lv {
    const DEFAULT: Lv = Lv { vis: Visibility::Default, explicit: false };

    /// clang `LinkageInfo::mergeVisibility`: never raises visibility; an
    /// equal one only adds explicitness.
    fn merge_vis(&mut self, vis: Visibility, explicit: bool) {
        if rank(self.vis) < rank(vis) || (self.vis == vis && !explicit) {
            return;
        }
        *self = Lv { vis, explicit };
    }

    fn merge(&mut self, o: Lv) {
        self.merge_vis(o.vis, o.explicit);
    }
}

/// clang's `LVComputationKind`: type visibility (vtables, RTTI) or value
/// visibility, and `IgnoreExplicitVisibility` (a member with its own
/// attribute computing its class's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Comp {
    ty: bool,
    ignore_explicit: bool,
}

impl Comp {
    const VALUE: Comp = Comp { ty: false, ignore_explicit: false };
    const TYPE: Comp = Comp { ty: true, ignore_explicit: false };

    const fn key(self) -> u8 {
        self.ty as u8 | (self.ignore_explicit as u8) << 1
    }
}

const fn vis_of_attr(a: u32) -> Visibility {
    match a {
        1 => Visibility::Hidden,
        2 => Visibility::Protected,
        _ => Visibility::Default,
    }
}

const fn is_record_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

const fn is_var_kind(k: DeclKind) -> bool {
    matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization)
}

const fn is_explicit_inst_or_spec(k: SpecKind) -> bool {
    matches!(
        k,
        SpecKind::ExplicitSpecialization
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition
    )
}

/// Whether visibility other than default can arise in `ast` under `opts`
/// (a `-fvisibility*` flag, or a visibility attribute in the unit); when
/// not, every query answers default.
pub fn is_active(ast: &Ast, opts: &VisibilityOptions) -> bool {
    opts.value != Visibility::Default
        || opts.ty != Visibility::Default
        || opts.inlines_hidden
        || ast.attrs.has_kind(AttrKind::VISIBILITY)
        || ast.attrs.has_kind(AttrKind::TYPE_VISIBILITY)
}

/// Whether `d` declares a type for the visibility rule (clang
/// `usesTypeVisibility`): a class, enumeration, type alias or class
/// template; its symbols are its vtable, VTT and RTTI.
fn uses_type_visibility(ast: &Ast, d: DeclId) -> bool {
    let k = ast.decls.get(d).kind();
    is_record_kind(k)
        || matches!(
            k,
            DeclKind::Enum | DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::ClassTemplate
        )
}

/// The symbol visibility of declaration `d` on the finished unit, under
/// `opts` (clang `NamedDecl::getVisibility`): a class, enumeration, alias
/// or class template answers its type visibility (that of its vtable and
/// RTTI), anything else its value visibility (that of its definition's
/// symbol). A declaration of internal linkage ([`Ast::linkage`]) answers
/// default, as clang's `LinkageInfo::internal()`.
///
/// Each call starts an empty memo. Use a [`VisibilityQuery`] to ask many
/// questions, and [`VisibilityQuery::lv`] to read the explicit flag used
/// for declaring an undefined symbol (spec/ast.md §29.3).
pub fn visibility(ast: &Ast, d: DeclId, opts: &VisibilityOptions) -> Visibility {
    VisibilityQuery::new(ast, *opts).visibility(d)
}

/// The visibility rule over one unit with a memo (clang `LinkageComputer`
/// cache). A cycle (a closure type naming its own owner variable) sees
/// the default while it is computed.
#[derive(Debug)]
pub struct VisibilityQuery<'a> {
    ast: &'a Ast,
    opts: VisibilityOptions,
    active: bool,
    cache: RefCell<FxHashMap<(DeclId, u8), Lv>>,
    /// The answers of [`Self::type_lv_of`], by canonical type.
    type_cache: RefCell<FxHashMap<TypeId, Lv>>,
    type_steps: Cell<u64>,
}

impl<'a> VisibilityQuery<'a> {
    /// A query over `ast` under `opts`.
    pub fn new(ast: &'a Ast, opts: VisibilityOptions) -> Self {
        Self {
            ast,
            opts,
            active: is_active(ast, &opts),
            cache: RefCell::default(),
            type_cache: RefCell::default(),
            type_steps: Cell::new(0),
        }
    }

    /// How many types the walks over types have visited, for a test of
    /// their cost.
    #[doc(hidden)]
    pub const fn type_steps(&self) -> u64 {
        self.type_steps.get()
    }

    /// The options.
    pub const fn options(&self) -> &VisibilityOptions {
        &self.opts
    }

    /// [`is_active`] for this unit and these options.
    pub const fn active(&self) -> bool {
        self.active
    }

    /// [`visibility`] of `d`.
    pub fn visibility(&self, d: DeclId) -> Visibility {
        self.lv(d).vis
    }

    /// The finished-unit visibility of this declaration and whether an
    /// attribute or pragma gave it, using the same rule as [`visibility`].
    /// Redeclarations can have different results.
    ///
    /// For a declaration without a definition, code generation applies
    /// this visibility only when `explicit` is true.
    pub fn lv(&self, d: DeclId) -> Lv {
        if !self.active || self.ast.linkage(d) == Linkage::Internal {
            return Lv::DEFAULT;
        }
        if uses_type_visibility(self.ast, d) { self.class_lv(d) } else { self.value_lv(d) }
    }

    /// The value visibility of function, variable or other declaration
    /// `d` (clang `getLVForDecl` for a value), whatever its linkage.
    pub fn value_lv(&self, d: DeclId) -> Lv {
        if !self.active {
            return Lv::DEFAULT;
        }
        self.lv_comp(d, Comp::VALUE)
    }

    /// The type visibility of class or enumeration `d` (its definition,
    /// else its first declaration): that of its vtable, VTT and
    /// `type_info` symbols.
    pub fn class_lv(&self, d: DeclId) -> Lv {
        if !self.active {
            return Lv::DEFAULT;
        }
        self.lv_comp(self.canon_tag(d), Comp::TYPE)
    }

    /// clang `Type::getVisibility`: the visibility of type `q`'s
    /// `type_info` object and name (through pointers, references, arrays,
    /// member pointers and function types to the classes and
    /// enumerations named).
    pub fn type_lv(&self, q: QualType) -> Lv {
        if !self.active {
            return Lv::DEFAULT;
        }
        self.type_lv_of(q)
    }

    /// The explicit visibility declaration `d` inherits from its enclosing
    /// namespace openings, or `None` when none carries a `visibility` (or, for
    /// [`VisKind::Type`], `type_visibility`) attribute (spec/ast.md §29.3).
    ///
    /// Uses the same walk as [`Self::lv`] / [`Self::value_lv`] /
    /// [`Self::class_lv`]: the innermost enclosing namespace opening carrying
    /// an attribute of `kind` wins (for [`VisKind::Type`], `type_visibility`
    /// takes precedence over `visibility` on the same opening). Reopenings
    /// without an attribute do not inherit an earlier opening's attribute;
    /// `#pragma GCC visibility` is suspended inside an opening with
    /// `visibility(...)` and is not attached to the namespace itself.
    pub fn namespace_explicit(&self, d: DeclId, kind: VisKind) -> Option<Visibility> {
        let ty = kind == VisKind::Type;
        let has_attr = self.ast.attrs.has_kind(AttrKind::VISIBILITY)
            || (ty && self.ast.attrs.has_kind(AttrKind::TYPE_VISIBILITY));
        if !has_attr {
            return None;
        }
        self.namespace_explicit_walk(d, ty)
    }

    /// The nearest enclosing namespace opening with a `visibility` (or, when
    /// `ty` is true, `type_visibility`) attribute.
    fn namespace_explicit_walk(&self, d: DeclId, ty: bool) -> Option<Visibility> {
        let ast = self.ast;
        let mut c = self.parent_ctx(d);
        while let Some(x) = c {
            let k = ast.decls.get(x).kind();
            if k == DeclKind::TranslationUnit {
                break;
            }
            if k == DeclKind::Namespace
                && let Some(v) = self.vis_of(x, ty, false)
            {
                return Some(v);
            }
            c = self.parent_ctx(x);
        }
        None
    }

    /// The definition of tag `d`, else its first declaration.
    fn canon_tag(&self, d: DeclId) -> DeclId {
        self.ast.definition(d).unwrap_or_else(|| self.ast.first(d))
    }

    /// clang `getLVForDecl` (visibility only). Memoised; a cycle sees the
    /// default.
    fn lv_comp(&self, d: DeclId, comp: Comp) -> Lv {
        let key = (d, comp.key());
        if let Some(&v) = self.cache.borrow().get(&key) {
            return v;
        }
        self.cache.borrow_mut().insert(key, Lv::DEFAULT);
        let v = self.compute_lv(d, comp);
        self.cache.borrow_mut().insert(key, v);
        v
    }

    fn compute_lv(&self, d: DeclId, comp: Comp) -> Lv {
        let ast = self.ast;
        let mut c = ast.decls.get(d).ctx();
        while let Some(x) = c
            && matches!(ast.decls.get(x).kind(), DeclKind::LinkageSpec | DeclKind::Export)
        {
            c = ast.decls.get(x).ctx();
        }
        match c.map(|c| (c, ast.decls.get(c).kind())) {
            Some((c, k)) if is_record_kind(k) => self.member_lv(d, self.canon_tag(c), comp),
            Some((_, k)) if k.is_function() => self.local_lv(d, comp),
            _ => self.ns_lv(d, comp),
        }
    }

    /// The global `-fvisibility` mode (clang `getValueVisibilityMode` /
    /// `getTypeVisibilityMode`).
    const fn global_vis(&self, comp: Comp) -> Visibility {
        if comp.ty { self.opts.ty } else { self.opts.value }
    }

    /// clang `getLVForNamespaceScopeDecl`.
    fn ns_lv(&self, d: DeclId, comp: Comp) -> Lv {
        let ast = self.ast;
        let mut lv = Lv::DEFAULT;
        if !comp.ignore_explicit {
            if let Some(v) = self.explicit_vis(d, comp) {
                lv.merge_vis(v, true);
            } else if let Some(v) = self.namespace_explicit_walk(d, comp.ty) {
                lv.merge_vis(v, true);
            }
            if !lv.explicit {
                lv.merge_vis(self.global_vis(comp), false);
                if self.use_inline_hidden(d) {
                    lv.merge_vis(Visibility::Hidden, false);
                }
            }
        }
        let first = ast.first(d);
        let k = ast.decls.get(d).kind();
        if is_var_kind(k) {
            if !lv.explicit
                && !ast.is_extern_c(first)
                && let Some(t) = ast.decls.get(first).ty()
            {
                lv.merge(self.type_lv_of(t));
            }
            if let Some((_, s)) = ast.spec_info(first) {
                let consider = self.consider_class_template_vis(first, s.kind, comp);
                self.merge_args(&mut lv, s.args, consider, comp);
            }
        } else if k.is_function() {
            if let Some((_, s)) = ast.spec_info(first) {
                self.merge_fn_template(&mut lv, first, s.kind, s.template, s.args, comp);
            }
        } else if is_record_kind(k)
            && let Some((_, s)) = ast.spec_info(first)
        {
            let consider = self.consider_class_template_vis(first, s.kind, comp);
            self.merge_args(&mut lv, s.args, consider, comp);
        }
        lv
    }

    /// clang `getLVForClassMember`: the member's own attribute (and
    /// `-fvisibility-inlines-hidden`), its template arguments, then its
    /// class's visibility.
    fn member_lv(&self, d: DeclId, class: DeclId, comp: Comp) -> Lv {
        let ast = self.ast;
        let mut lv = Lv::DEFAULT;
        if !comp.ignore_explicit {
            if let Some(v) = self.explicit_vis(d, comp) {
                lv.merge_vis(v, true);
            }
            if !lv.explicit && self.use_inline_hidden(d) {
                lv.merge_vis(Visibility::Hidden, false);
            }
        }
        // A member with its own attribute takes only its class's template
        // arguments' visibility, not the class's attribute.
        let class_comp = Comp { ignore_explicit: comp.ignore_explicit || lv.explicit, ..comp };
        let class_lv = self.lv_comp(class, class_comp);
        let first = ast.first(d);
        let k = ast.decls.get(d).kind();
        // Direct members of a class-scope explicit specialization (`O<H>::I<int>::sdm`)
        // and members of an out-of-line defined nested class (`OutN::on`) are not
        // explicit member specializations in clang; out-of-line definitions of members
        // of an instantiated member class (`O<H>::I<int>::N::n`, `N::Deep::d`,
        // `N::OutDeep`) are, so a direct visibility attribute on them suppresses the
        // enclosing specialization's template-argument visibility.
        let member_spec = |x: DeclId| {
            let f = ast.first(x);
            ast.member_spec_info(f).is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
                || (ast.has_written_out_of_class_member_def(f)
                    && ast.decls.get(f).ctx().is_some_and(|c| {
                        let cf = ast.first(c);
                        ast.member_spec_info(cf).is_some()
                            && !ast.has_written_out_of_class_member_def(cf)
                    }))
        };
        let mut suppressor = None;
        if k.is_function() {
            if let Some((_, s)) = ast.spec_info(first) {
                self.merge_fn_template(&mut lv, first, s.kind, s.template, s.args, comp);
                if s.kind == SpecKind::ExplicitSpecialization {
                    suppressor = Some(first);
                } else if member_spec(s.template) {
                    suppressor = self.pattern_of(s.template);
                }
            } else if member_spec(first) {
                suppressor = Some(first);
            }
        } else if is_record_kind(k) {
            match ast.spec_info(first) {
                Some((_, s)) => {
                    let consider = self.consider_class_template_vis(first, s.kind, comp);
                    self.merge_args(&mut lv, s.args, consider, comp);
                    if s.kind == SpecKind::ExplicitSpecialization {
                        suppressor = Some(first);
                    } else if member_spec(s.template) {
                        suppressor = self.pattern_of(s.template);
                    }
                }
                _ if member_spec(first) => suppressor = Some(first),
                _ => {}
            }
        } else if is_var_kind(k) {
            if let Some((_, s)) = ast.spec_info(first) {
                let consider = self.consider_class_template_vis(first, s.kind, comp);
                self.merge_args(&mut lv, s.args, consider, comp);
            }
            if !lv.explicit
                && !class_lv.explicit
                && let Some(t) = ast.decls.get(first).ty()
            {
                lv.merge(self.type_lv_of(t));
            }
            if member_spec(first) {
                suppressor = Some(first);
            }
        }
        // An explicit (member) specialization with its own attribute
        // ignores its class's visibility.
        let consider_class = !suppressor.is_some_and(|s| {
            lv.explicit && class_lv.vis != Visibility::Default && self.has_direct_vis(s, comp)
        });
        if consider_class {
            lv.merge(class_lv);
        }
        lv
    }

    /// clang `getLVForLocalDecl`: a block-scope function declaration has
    /// only its own attribute; a static local, local class or closure of
    /// an inline function or template instantiation takes the function's
    /// visibility, except that a static local of a function hidden only
    /// by `-fvisibility-inlines-hidden` takes its class's explicit
    /// visibility, else the global mode.
    fn local_lv(&self, d: DeclId, comp: Comp) -> Lv {
        let ast = self.ast;
        let k = ast.decls.get(d).kind();
        let explicit_only = |s: &Self| {
            let mut lv = Lv::DEFAULT;
            if !comp.ignore_explicit
                && let Some(v) = s.explicit_vis(d, comp)
            {
                lv.merge_vis(v, true);
            }
            lv
        };
        if k.is_function() {
            return explicit_only(self);
        }
        if is_var_kind(k) {
            let ext = ast
                .decls
                .var(d)
                .is_some_and(|v| v.spec.storage() == crate::decl::VarStorage::Extern)
                && !ast.has_own_selectany(d);
            if ext {
                return explicit_only(self);
            }
            if !ast.is_static_local(d) {
                return Lv::DEFAULT;
            }
        }
        // The outermost enclosing function.
        let mut outer = None;
        let mut c = ast.decls.get(d).ctx();
        while let Some(x) = c {
            let xk = ast.decls.get(x).kind();
            if xk.is_function() {
                outer = Some(x);
            }
            if matches!(xk, DeclKind::TranslationUnit) {
                break;
            }
            c = self.parent_ctx(x);
        }
        let Some(f) = outer else { return Lv::DEFAULT };
        let ffirst = ast.first(f);
        let tsk = ast
            .spec_info(ffirst)
            .map(|(_, s)| s.kind)
            .or_else(|| ast.member_spec_info(ffirst).map(|(_, m)| m.kind));
        let instantiation = matches!(
            tsk,
            Some(
                SpecKind::ImplicitInstantiation
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            )
        );
        if !self.fn_inlined(ffirst) && !instantiation {
            return Lv::DEFAULT;
        }
        let mut lv = self.lv_comp(f, comp);
        if is_var_kind(k) && !lv.explicit && self.use_inline_hidden(f) {
            if let Some(cls) = ast.decls.get(f).ctx()
                && is_record_kind(ast.decls.get(cls).kind())
            {
                lv = self.lv_comp(self.canon_tag(cls), comp);
            }
            if !lv.explicit {
                return Lv { vis: self.global_vis(comp), explicit: false };
            }
        }
        lv
    }

    /// The semantic context of `d` for the namespace walk (clang's
    /// `getDeclContext()`, where each namespace definition is a context):
    /// a namespace's is the one it is (re)opened in; a class member's is its
    /// class; a class/variable template specialization or explicit
    /// instantiation walks from its template's namespace definition (`ctx`,
    /// spec/codegen.md §8); a qualified non-specialization or function
    /// template explicit specialization walks from `written_ns`.
    fn parent_ctx(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if ast.decls.get(d).kind() == DeclKind::Namespace
            && let Some(l) = ast.decls.lexical_ctx(d)
        {
            return Some(l);
        }
        if let Some(ctx) = ast.decls.get(d).ctx()
            && is_record_kind(ast.decls.get(ctx).kind())
        {
            return Some(ctx);
        }
        let first = ast.first(d);
        if ast.partial_spec_info(first).is_some()
            || ast.spec_info(first).is_some_and(|(_, s)| {
                !(s.kind == SpecKind::ExplicitSpecialization
                    && ast.decls.get(d).kind().is_function())
            })
        {
            return ast.decls.get(d).ctx();
        }
        ast.decls.written_ns(d)
    }

    /// The templated declaration of template `t`.
    fn pattern_of(&self, t: DeclId) -> Option<DeclId> {
        self.ast.template_info(t).and_then(|i| i.pattern)
    }

    /// Whether a redeclaration of `d` carries an attribute of kind `k`.
    fn has_attr(&self, d: DeclId, k: AttrKind) -> bool {
        let ast = self.ast;
        ast.attr_redecls(d).any(|r| {
            ast.lists
                .iter::<crate::ids::AttrId>(ast.attrs.of_decl(r))
                .any(|a| ast.attrs.get(a).kind == k)
        })
    }

    /// clang `getVisibilityOf`: a `type_visibility` attribute (for type
    /// visibility), else a `visibility` attribute, on `d` or (`redecls`)
    /// any of its redeclarations.
    fn vis_of(&self, d: DeclId, ty: bool, redecls: bool) -> Option<Visibility> {
        let ast = self.ast;
        let on = |r: DeclId, k: AttrKind| {
            ast.lists
                .iter::<crate::ids::AttrId>(ast.attrs.of_decl(r))
                .map(|a| ast.attrs.get(a))
                .find(|a: &&AttrNode| a.kind == k)
                .map(|a| vis_of_attr(a.visibility()))
        };
        let find = |k: AttrKind| {
            if redecls { ast.attr_redecls(d).find_map(|r| on(r, k)) } else { on(d, k) }
        };
        if ty && let Some(v) = find(AttrKind::TYPE_VISIBILITY) {
            return Some(v);
        }
        find(AttrKind::VISIBILITY)
    }

    /// clang `hasDirectVisibilityAttribute`.
    fn has_direct_vis(&self, d: DeclId, comp: Comp) -> bool {
        (comp.ty && self.has_attr(d, AttrKind::TYPE_VISIBILITY))
            || self.has_attr(d, AttrKind::VISIBILITY)
    }

    /// clang `getExplicitVisibility`: `d`'s own attribute, else that of
    /// the pattern it was instantiated from (a member of a class template
    /// specialization, a class, variable or function template
    /// specialization, a template).
    fn explicit_vis(&self, d: DeclId, comp: Comp) -> Option<Visibility> {
        let ast = self.ast;
        let k = ast.decls.get(d).kind();
        if k == DeclKind::Namespace {
            return self.vis_of(d, comp.ty, false);
        }
        if let Some(v) = self.vis_of(d, comp.ty, true) {
            return Some(v);
        }
        let first = ast.first(d);
        let member = ast.member_spec_info(first).map(|(_, m)| m.instantiated_from);
        let spec = ast.spec_info(first).map(|(_, s)| s.template);
        if is_record_kind(k) || is_var_kind(k) || k.is_function() {
            if k.is_function()
                && let Some(t) = spec
            {
                return self.pattern_of(t).and_then(|p| self.vis_of(p, comp.ty, true));
            }
            if let Some(m) = member {
                return self.vis_of(m, comp.ty, true);
            }
            if let Some(t) = spec {
                return self.pattern_of(t).and_then(|p| self.vis_of(p, comp.ty, true));
            }
            // clang declares the replaceable global allocation functions
            // with an implicit `visibility("default")`
            // (`-fvisibility-global-new-delete=force-default`).
            if k == DeclKind::Function && ast.global_alloc_fn(first).is_some_and(|a| a.replaceable)
            {
                return Some(Visibility::Default);
            }
            return None;
        }
        if crate::templates::is_template_kind(k) {
            return self.pattern_of(d).and_then(|p| self.vis_of(p, comp.ty, true));
        }
        None
    }

    /// clang `shouldConsiderTemplateVisibility` for a function template
    /// specialization: implicit, or without its own attribute.
    fn consider_fn_template_vis(&self, first: DeclId, kind: SpecKind) -> bool {
        !is_explicit_inst_or_spec(kind) || !self.has_attr(first, AttrKind::VISIBILITY)
    }

    /// clang `mergeTemplateLV` for the function template specialization
    /// `first` of template `t` with arguments `args`: unless it is an
    /// explicit specialization or instantiation with its own attribute,
    /// the visibility of `t` itself (clang 22; clang 19 took only its
    /// linkage), so that an explicit specialization written in another
    /// opening of a hidden namespace, or in a `visibility("default")`
    /// one, is hidden as its template is; then that of the arguments.
    fn merge_fn_template(
        &self,
        lv: &mut Lv,
        first: DeclId,
        kind: SpecKind,
        t: DeclId,
        args: ArgListId,
        comp: Comp,
    ) {
        let consider = self.consider_fn_template_vis(first, kind);
        if consider && self.opts.clang_compat >= 22 {
            lv.merge(self.lv_comp(t, comp));
        }
        self.merge_args(lv, args, consider, comp);
    }

    /// clang `shouldConsiderTemplateVisibility` for a class or variable
    /// template specialization.
    fn consider_class_template_vis(&self, first: DeclId, kind: SpecKind, comp: Comp) -> bool {
        if !is_explicit_inst_or_spec(kind) {
            return true;
        }
        if kind == SpecKind::ExplicitSpecialization && comp.ignore_explicit {
            return false;
        }
        !self.has_direct_vis(first, comp)
    }

    /// clang `mergeTemplateLV`'s argument part (template parameters'
    /// visibility is not modelled: spec/codegen.md "Symbol visibility").
    fn merge_args(&self, lv: &mut Lv, args: ArgListId, consider: bool, comp: Comp) {
        if consider {
            let a = self.args_lv(args, comp);
            lv.merge(a);
        }
    }

    /// clang `getLVForTemplateArgumentList`.
    fn args_lv(&self, list: ArgListId, comp: Comp) -> Lv {
        let ast = self.ast;
        let mut lv = Lv::DEFAULT;
        for a in ast.types.args(list) {
            match a.view() {
                ArgView::Type(q) => lv.merge(self.type_lv_of(q)),
                // A class-type argument is its template parameter object,
                // of its type's visibility (the entities its value names
                // are not merged).
                ArgView::Value { ty, .. } if ast.types.as_record(ty).is_some() => {
                    lv.merge(self.type_lv_of(ty));
                }
                ArgView::Value { value, .. } => match ast.consts.get(value) {
                    ConstValue::Scalar(Scalar::Pointer {
                        base: PtrBase::Decl(x) | PtrBase::Function(x),
                        ..
                    }) => lv.merge(self.lv_comp(x, comp)),
                    ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => {
                        lv.merge(self.lv_comp(member, comp));
                    }
                    _ => {}
                },
                ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                    if let TemplateName::Template(t) =
                        ast.types.template_name_view(ast.types.canonical_template_name(n))
                    {
                        lv.merge(self.lv_comp(t, comp));
                    }
                }
                ArgView::Pack(l) => lv.merge(self.args_lv(l, comp)),
                _ => {}
            }
        }
        lv
    }

    /// clang `getTypeLinkageAndVisibility` (visibility only): the type
    /// visibility of every class and enumeration that `q` names through
    /// pointers, references, arrays, member pointers and function types.
    ///
    /// The answer for each type is kept: a type can have any number of paths
    /// to it, and every specialization asks for the types of its arguments.
    /// A record's own arguments are asked for through [`Self::lv_comp`].
    fn type_lv_of(&self, q: QualType) -> Lv {
        let types = &self.ast.types;
        let root = types.canonical(q);
        let known = |q: QualType| self.type_cache.borrow().get(&types.canonical(q).ty()).copied();
        let mut stack = vec![root];
        while let Some(&t) = stack.last() {
            if known(t).is_some() {
                stack.pop();
                continue;
            }
            let mut lv = Lv::DEFAULT;
            let parts: Vec<QualType> = match types.canonical_view(t) {
                TypeView::Pointer(p)
                | TypeView::LValueRef(p)
                | TypeView::RValueRef(p)
                | TypeView::Complex(p)
                | TypeView::Atomic(p) => vec![p],
                TypeView::ConstantArray(_)
                | TypeView::IncompleteArray(_)
                | TypeView::VariableArray { .. }
                | TypeView::Vector { .. } => types.element(t).into_iter().collect(),
                TypeView::MemberPointer { pointee, class } => {
                    vec![pointee, QualType::unqual(class)]
                }
                TypeView::Function(p) => {
                    types.params(&p).iter().copied().chain([p.ret()]).collect()
                }
                TypeView::Record(d) | TypeView::Enum(d) => {
                    lv = self.lv_comp(self.canon_tag(d), Comp::TYPE);
                    Vec::new()
                }
                _ => Vec::new(),
            };
            let open = stack.len();
            for p in parts {
                match known(p) {
                    Some(part) => lv.merge(part),
                    None => stack.push(types.canonical(p)),
                }
            }
            if stack.len() == open {
                self.type_steps.set(self.type_steps.get() + 1);
                self.type_cache.borrow_mut().insert(t.ty(), lv);
                stack.pop();
            }
        }
        known(root).unwrap_or(Lv::DEFAULT)
    }

    /// clang `useInlineVisibilityHidden`: `-fvisibility-inlines-hidden`
    /// and `d` is an inline function that is not an explicit
    /// instantiation.
    fn use_inline_hidden(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if !self.opts.inlines_hidden || !ast.decls.get(d).kind().is_function() {
            return false;
        }
        let first = ast.first(d);
        let own = (!ast.has_written_out_of_class_member_def(first))
            .then(|| {
                ast.spec_info(first)
                    .map(|(_, s)| s.kind)
                    .or_else(|| ast.member_spec_info(first).map(|(_, m)| m.kind))
            })
            .flatten();
        let explicit_inst = |k: Option<SpecKind>| {
            matches!(
                k,
                Some(
                    SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                )
            )
        };
        if explicit_inst(own)
            || explicit_inst(ast.governing_explicit_inst_kind_compat(first, self.opts.clang_compat))
        {
            return false;
        }
        self.fn_inlined(first)
    }

    /// clang `FunctionDecl::isInlined`: declared `inline` or `constexpr`
    /// or implicitly inline (defined in its class, an implicit member),
    /// on any declaration or on the pattern it was instantiated from.
    fn fn_inlined(&self, first: DeclId) -> bool {
        let ast = self.ast;
        let mut cur = Some(first);
        for _ in 0..8 {
            let Some(x) = cur else { return false };
            let inl = ast.redecls_of(x).any(|r| {
                ast.decls.function(r).is_some_and(|f| {
                    f.spec.is_inline()
                        || f.spec.implicit_inline()
                        || f.spec.constexpr_kind() != crate::decl::ConstexprKind::None
                })
            });
            if inl {
                return true;
            }
            cur = ast.instantiated_from(ast.first(x)).map(|p| ast.first(p));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    use super::*;
    use crate::attr::AttrSyntax;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::VarSpec;
    use crate::names::DeclName;

    fn vis_attr(ast: &mut Ast, kind: AttrKind, vis: u32) -> crate::ids::AttrId {
        ast.attrs.push(AttrNode {
            kind,
            syntax: AttrSyntax::Gnu,
            flags: AttrNode::CHECKED,
            loc: Loc::INVALID,
            a: vis,
            b: 0,
        })
    }

    #[test]
    fn namespace_explicit_unit() {
        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(
            interner.clone(),
            crate::types::TypeContext::new(crate::types::TargetTypes::default()),
        );
        let tu = ast.tu;
        let name = |s: &str| DeclName::ident(interner.intern(s));
        let i32_ty = QualType::INT;

        // No visibility attributes at all -> None even when options are active.
        let top = AstBuilder::new(&mut ast).var(
            DeclHead::new(tu, name("top"), Loc::INVALID),
            i32_ty,
            VarSpec::default(),
            None,
        );
        let q_inactive = VisibilityQuery::new(&ast, VisibilityOptions::default());
        assert_eq!(q_inactive.namespace_explicit(top, VisKind::Value), None);
        assert_eq!(q_inactive.namespace_explicit(top, VisKind::Type), None);
        let q_flag = VisibilityQuery::new(
            &ast,
            VisibilityOptions { value: Visibility::Hidden, ..VisibilityOptions::default() },
        );
        assert_eq!(q_flag.namespace_explicit(top, VisKind::Value), None);
        assert_eq!(q_flag.namespace_explicit(top, VisKind::Type), None);

        // namespace a __attribute__((visibility("hidden"))) { int f; }
        let ns_a1 = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("a"), Loc::INVALID),
            false,
            None,
        );
        let a_hid = vis_attr(&mut ast, AttrKind::VISIBILITY, 1);
        let _ = AstBuilder::new(&mut ast).attach_attrs(ns_a1, &[a_hid]);
        let var_f = AstBuilder::new(&mut ast).var(
            DeclHead::new(ns_a1, name("f"), Loc::INVALID),
            i32_ty,
            VarSpec::default(),
            None,
        );

        // namespace a { int g; } (reopening without attribute)
        let ns_a2 = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("a"), Loc::INVALID),
            false,
            Some(ns_a1),
        );
        let var_g = AstBuilder::new(&mut ast).var(
            DeclHead::new(ns_a2, name("g"), Loc::INVALID),
            i32_ty,
            VarSpec::default(),
            None,
        );

        // namespace a __attribute__((visibility("hidden"))) {
        //   namespace b __attribute__((type_visibility("default"))) { int h; }
        // }
        let ns_b = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(ns_a1, name("b"), Loc::INVALID),
            false,
            None,
        );
        let b_tv = vis_attr(&mut ast, AttrKind::TYPE_VISIBILITY, 0);
        let _ = AstBuilder::new(&mut ast).attach_attrs(ns_b, &[b_tv]);
        let var_h = AstBuilder::new(&mut ast).var(
            DeclHead::new(ns_b, name("h"), Loc::INVALID),
            i32_ty,
            VarSpec::default(),
            None,
        );

        // namespace c __attribute__((visibility("hidden"), type_visibility("protected"))) { int k; }
        let ns_c = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("c"), Loc::INVALID),
            false,
            None,
        );
        let c_val_vis = vis_attr(&mut ast, AttrKind::VISIBILITY, 1);
        let c_type_vis = vis_attr(&mut ast, AttrKind::TYPE_VISIBILITY, 2);
        let _ = AstBuilder::new(&mut ast).attach_attrs(ns_c, &[c_val_vis, c_type_vis]);
        let var_k = AstBuilder::new(&mut ast).var(
            DeclHead::new(ns_c, name("k"), Loc::INVALID),
            i32_ty,
            VarSpec::default(),
            None,
        );

        let q = VisibilityQuery::new(&ast, VisibilityOptions::default());
        assert_eq!(q.namespace_explicit(top, VisKind::Value), None);
        assert_eq!(q.namespace_explicit(ns_a1, VisKind::Value), None);
        assert_eq!(q.namespace_explicit(ns_b, VisKind::Value), Some(Visibility::Hidden));
        assert_eq!(q.namespace_explicit(ns_b, VisKind::Type), Some(Visibility::Hidden));
        assert_eq!(q.namespace_explicit(var_f, VisKind::Value), Some(Visibility::Hidden));
        assert_eq!(q.namespace_explicit(var_f, VisKind::Type), Some(Visibility::Hidden));
        assert_eq!(q.namespace_explicit(var_g, VisKind::Value), None);
        assert_eq!(q.namespace_explicit(var_g, VisKind::Type), None);
        assert_eq!(q.namespace_explicit(var_h, VisKind::Value), Some(Visibility::Hidden));
        assert_eq!(q.namespace_explicit(var_h, VisKind::Type), Some(Visibility::Default));
        assert_eq!(q.namespace_explicit(var_k, VisKind::Value), Some(Visibility::Hidden));
        assert_eq!(q.namespace_explicit(var_k, VisKind::Type), Some(Visibility::Protected));
    }
}
