//! `new` and `delete` expressions ([expr.new], [expr.delete]) and the
//! implicitly declared global allocation and deallocation functions
//! ([basic.stc.dynamic.general]/2), spec/sema.md §5.9.
//!
//! clang's `Sema::ActOnCXXNew` / `BuildCXXNew` / `ActOnCXXDelete` for
//! non-class and aggregate element types: class-scope `operator new` /
//! `operator delete` lookup is WP-068b, constructor calls and destructor
//! calls (array cookies) are WP-067b / WP-076.

use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, EnumData, FnSpec};
use kiln_ast::expr::{
    CastKind, ExprDeps, ExprFlags, ExprKind, NewExtra, NewInitStyle, Radix, ValueCategory,
};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::{ExcSpec, FuncInfo, Nns, Quals, TagKeyword};
use kiln_ast::written_refs::TokenLessCause;
use kiln_ast::{DeclHead, DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::class::{CtorCall, DeletedAs, DiagSites, InitEntity, Selected, SpecialKind};
use crate::conv::{self, ConvCtx};
use crate::declspec::{Chunk, DeclSpec, Declarator};
use crate::init::{InitList, InitValue, Initializer};
use crate::overload::alloc::{AllocFns, DeallocWant};
use crate::switch_conv::ContextualConv;
use crate::templ::ctad::CtadInit;
use crate::templ::stack::FrameKind;
use crate::{EvalContext, EvalKind, Sema};

/// The deallocation function `matching_operator_delete` selects, and the
/// using-shadow it was found through with the declaration it names.
type MatchedDelete = (DeclId, Option<(DeclId, DeclId)>);

/// Outcome of the exact non-template `operator new` fast path.
enum ExactNew {
    /// A unique exact non-template match and whether it takes `align_val_t`.
    One(DeclId, bool),
    /// No non-placement candidate matched.
    None,
    /// Placement conversions, constraints, or multiple exact matches require
    /// full overload resolution.
    NeedOverload,
}

/// The type-id of a new-expression ([expr.new]/1), as parsed: the
/// decl-specifier type and the abstract declarator (a new-declarator,
/// or the declarator of a parenthesized type-id).
#[derive(Clone, Debug)]
pub struct NewTypeId {
    /// The type the decl-specifiers name.
    pub base: QualType,
    /// The declarator; its leading `Array` chunks are the array bounds of
    /// the noptr-new-declarator (the first one may be non-constant).
    pub declarator: Declarator,
    /// The start of the type-id (the type-constraint for a constrained
    /// placeholder).
    pub loc: Loc,
    /// The placeholder's `auto` / `decltype(auto)` location for a
    /// constrained placeholder (where clang reports arity errors in its
    /// type-constraint list); invalid otherwise.
    pub auto_loc: Loc,
    /// The written locations of the type-constraint's template arguments
    /// (for pack-expansion diagnostics at a template definition).
    pub constraint_arg_locs: Vec<Loc>,
    /// Written `new (T)`.
    pub parenthesized: bool,
}

/// The list of an array new-expression whose bound holds a source location
/// ([`Sema::located_array_list`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LocatedList {
    pub(crate) bound: ExprId,
    pub(crate) init: ExprId,
    /// The initializer of the elements it leaves out, unless it is not
    /// built yet ([`Sema::omitted_init_instantiates`]).
    pub(crate) filler: Option<ExprId>,
}

/// The first bound of an array new-expression, for its list.
#[derive(Clone, Copy, Debug)]
struct NewBound {
    /// The bound, `None` if it is omitted, and where it is written.
    first: Option<(Option<ExprId>, Loc)>,
    /// The initializer of an element left out is not built for a list with
    /// at least this many elements ([`Sema::omitted_init_instantiates`]).
    unbuilt_from: Option<u64>,
}

/// For what [`Sema::mark_omitted_in`] marks.
#[derive(Clone, Copy, Debug)]
pub(crate) enum OmittedMarks {
    /// A use of the default argument of this parameter or of the default
    /// member initializer of this field.
    UseOf(DeclId),
    /// The constants of an initializer, a template or a discarded
    /// statement being built ([`Sema::for_constants`]).
    Constants,
    /// A constant expression about to be evaluated, which gets the
    /// initializers it needs built ([`Sema::build_omitted_for_constant`]).
    Evaluation,
}

/// The new-initializer ([expr.new]/1).
#[derive(Clone, Debug)]
pub enum NewInit {
    /// None: default-initialization.
    None,
    /// `( expression-list )`, possibly empty.
    Paren(Vec<ExprId>, Loc, Loc),
    /// `{ ... }`.
    List(InitList),
}

/// The new-placement arguments `( expression-list )`.
#[derive(Clone, Debug)]
pub struct NewPlacement {
    /// The arguments.
    pub args: Vec<ExprId>,
    /// `(`.
    pub lparen: Loc,
    /// `)`.
    pub rparen: Loc,
}

/// The implicitly declared global allocation functions (clang's
/// `DeclareGlobalNewDelete`).
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct GlobalOps {
    declared: bool,
    pub(crate) align_val_t: Option<QualType>,
    /// The implicit `namespace std` made for `std::align_val_t` when the
    /// program has not declared one: invisible to ordinary lookup (`int
    /// std;` stays valid, clang's `getOrCreateStdNamespace`), but a later
    /// `namespace std {` reopens it.
    pub(crate) implicit_std: Option<DeclId>,
    /// A type-aware allocation or deallocation function (P2719) has
    /// been declared: new- and delete-expressions then consider them
    /// (clang `hasSeenTypeAwareOperatorNewOrDelete`).
    pub(crate) seen_type_aware: bool,
}

impl Sema<'_, '_> {
    // -- implicit declarations ------------------------------------------------

    /// Declares the replaceable global allocation and deallocation
    /// functions ([new.delete], [basic.stc.dynamic.general]/2) the first
    /// time a new- or delete-expression, or a declaration of a global
    /// `operator new` / `operator delete`, needs them: the four
    /// `operator new` / `operator new[]` forms taking `std::size_t` and
    /// optionally `std::align_val_t`, and the eight `operator delete` /
    /// `operator delete[]` forms, in clang's order. The nothrow forms are
    /// only available when `<new>` declares them.
    pub(crate) fn declare_global_new_delete(&mut self) {
        use OverloadedOperator as O;
        if self.global_ops.declared {
            return;
        }
        self.global_ops.declared = true;
        // The first new-expression may sit in a template definition; the
        // implicit declarations (above all an implicit `std::align_val_t`)
        // are not members of it and must not get dependent types, or every
        // later `operator new(std::size_t, std::align_val_t)` accepts any
        // argument (`::operator new(n, nothrow)` was ambiguous after a
        // `requires { ::new T; }` in `<concepts>`).
        let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
        // The implicit declarations are attached to the global module
        // ([basic.stc.dynamic.general]/2), even when the first use sits in
        // a module purview (else `operator delete` mangled as `_ZW1Mdl…`).
        let start = self.ast.decls.next_id();
        let owner = self.ast.modules.owner(start);
        let global = kiln_ast::modules::Owner { purview: false, exported: false, ..owner };
        self.ast.modules.set_owner_from(start, global);
        let al = self.std_align_val_t();
        self.global_ops.align_val_t = Some(al);
        let size = self.size_type();
        let vp = self.ast.types.pointer_to(QualType::VOID);
        // The aligned ones only with aligned allocation (WP-1487), the
        // sized ones only with `-fsized-deallocation` (clang
        // `DeclareGlobalNewDelete`).
        let aligned = self.aligned_allocation;
        for op in [O::New, O::ArrayNew] {
            self.declare_global_op(op, vp, &[size], ExcSpec::None);
            if aligned {
                self.declare_global_op(op, vp, &[size, al], ExcSpec::None);
            }
        }
        let n = if self.sized_deallocation { 4 } else { 2 };
        for op in [O::Delete, O::ArrayDelete] {
            for params in [&[vp][..], &[vp, al], &[vp, size], &[vp, size, al]].into_iter().take(n) {
                if aligned || !params.contains(&al) {
                    self.declare_global_op(op, QualType::VOID, params, ExcSpec::BasicNoexcept);
                }
            }
        }
        let end = self.ast.decls.next_id();
        self.ast.modules.set_owner_from(end, owner);
        self.ast.templates.dependent_depth = saved;
    }

    fn declare_global_op(
        &mut self,
        op: OverloadedOperator,
        ret: QualType,
        params: &[QualType],
        exc: ExcSpec,
    ) {
        if self.find_global_op(op, params).is_some() {
            return;
        }
        let ty = self.ast.types.function(ret, params, FuncInfo::new(), exc);
        let tu = self.ast.tu;
        let h = DeclHead::new(tu, DeclName::operator(op), Loc::INVALID).flags(DeclFlags::IMPLICIT);
        let f = self.builder().function(h, DeclKind::Function, ty, FnSpec::new(), None);
        let mut ids = Vec::with_capacity(params.len());
        for (i, &p) in params.iter().enumerate() {
            let idx = u16::try_from(i).unwrap_or(u16::MAX);
            let ph = DeclHead::new(f, DeclName::EMPTY, Loc::INVALID).flags(DeclFlags::IMPLICIT);
            let pd = self.builder().param_head(ph, p, idx, 0);
            ids.push(pd);
        }
        let _ = self.builder().set_params(f, &ids);
    }

    /// `std::align_val_t` ([new.syn]): the program's declaration when it
    /// has one, else an implicit `enum class align_val_t : std::size_t` in
    /// (an implicit) namespace `std`, as clang's `getStdAlignValT`.
    fn std_align_val_t(&mut self) -> QualType {
        let tu = self.ast.tu;
        let std = DeclName::ident(self.intern("std"));
        let avt = DeclName::ident(self.intern("align_val_t"));
        let ns = self
            .ast
            .lookup_local(tu, std)
            .to_vec()
            .into_iter()
            .find(|&d| self.kind_of(d) == DeclKind::Namespace);
        if let Some(ns) = ns
            && let Some(e) = self
                .ast
                .lookup_local(ns, avt)
                .to_vec()
                .into_iter()
                .find(|&d| self.kind_of(d) == DeclKind::Enum)
        {
            return self.std_qualified(ns, e);
        }
        let ns = ns.unwrap_or_else(|| {
            let ns = self.builder().hidden_namespace(tu, std);
            self.global_ops.implicit_std = Some(ns);
            ns
        });
        let size = self.size_type();
        let h = DeclHead::new(ns, avt, Loc::INVALID).flags(DeclFlags::IMPLICIT);
        let e = self.builder().enumeration(h, EnumData::SCOPED, Some((size, size)), None);
        self.std_qualified(ns, e)
    }

    /// The type of tag `d` in namespace `ns`, printed `std::name` as
    /// clang prints the bare `TagType` it uses.
    pub(crate) fn std_qualified(&mut self, ns: DeclId, d: DeclId) -> QualType {
        let t = self.tag_type(d);
        let ns = self.ast.first(ns);
        let n = self.ast.types.nns(Nns::Namespace { prefix: None, ns });
        self.ast.types.elaborated(TagKeyword::None, Some(n), t)
    }

    /// The global `operator op` declarations a declaration of one
    /// redeclares (redeclaration lookup, [basic.lookup.general]/1,
    /// [basic.scope.scope]/4): the translation unit's entries, hidden
    /// friends included ([namespace.memdef]/3), but not a friend
    /// declared in a templated class, which declares nothing until the
    /// class is instantiated ([temp.inst]/4, [temp.friend]/1;
    /// `is_dependent_friend_fn`). WP-2540: a global `operator new`
    /// declared after `template<class T> struct A { friend void
    /// *operator new(size_t); };` was chained to the pattern's friend.
    pub(crate) fn global_op_redecl_candidates(&self, op: OverloadedOperator) -> Vec<DeclId> {
        let tu = self.ast.tu;
        let found = self.ast.lookup_local(tu, DeclName::operator(op));
        found.iter().filter(|&f| !self.is_dependent_friend_fn(f)).collect()
    }

    /// The declarations named `name` that ordinary lookup in the global
    /// scope finds ([basic.lookup.qual.general], [expr.new]/12): not a
    /// hidden friend, a templated class's above all ([namespace.memdef]/3).
    pub(crate) fn global_op_lookup(&self, name: DeclName) -> Vec<DeclId> {
        let tu = self.ast.tu;
        self.ast.lookup_local(tu, name).iter_ordinary().collect()
    }

    /// The global `operator op` whose parameter types are `params`.
    fn find_global_op(&self, op: OverloadedOperator, params: &[QualType]) -> Option<DeclId> {
        self.global_op_redecl_candidates(op).into_iter().find(|&f| {
            self.ast.decls.get(f).kind() == DeclKind::Function
                && self.fn_params(f).is_some_and(|(ps, variadic)| {
                    !variadic
                        && ps.len() == params.len()
                        && ps.iter().zip(params).all(|(a, b)| self.ast.types.same_type(*a, *b))
                })
        })
    }

    /// The parameter types of function `f` and whether it is variadic.
    pub(crate) fn fn_params(&self, f: DeclId) -> Option<(Vec<QualType>, bool)> {
        let ty = self.ast.decls.get(f).ty()?;
        // The written (sugared) proto when the type is one, so that
        // diagnostics print `std::align_val_t` as clang does.
        // A parameter's top-level cv-qualifiers are not part of the
        // function type ([dcl.fct]/5): `operator delete(void *, const
        // std::size_t)` is a usual deallocation function (Boost.Cobalt's
        // promises, WP-812).
        let p = self.ast.types.proto_of(ty.ty()).or_else(|| self.ast.types.proto(ty))?;
        let ps = self.ast.types.params(p).iter().map(|q| q.without_quals()).collect();
        Some((ps, p.info().variadic()))
    }

    /// A namespace-scope declaration of `operator op` of type `ty`
    /// (clang's `CheckOperatorNewDeleteDeclaration` callers): declares
    /// the implicit functions first, so that a declaration of a
    /// replaceable one redeclares it, and returns the type the declaration
    /// gets (a deallocation function without an exception specification
    /// is `noexcept`, [except.spec]/9) and the previous declaration.
    pub(crate) fn act_on_global_new_delete_decl(
        &mut self,
        op: OverloadedOperator,
        ty: QualType,
    ) -> (QualType, Option<DeclId>) {
        self.declare_global_new_delete();
        let mut ty = ty;
        if matches!(op, OverloadedOperator::Delete | OverloadedOperator::ArrayDelete)
            && self.written_exc_spec(ty) == ExcSpec::None
        {
            ty = self.with_basic_noexcept(ty);
        }
        let cands = self.global_op_redecl_candidates(op);
        let prev = cands.into_iter().find(|&p| {
            let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
            self.same_ignoring_exc_spec(pty, ty)
        });
        (ty, prev)
    }

    /// Function type `ty` with a `noexcept` exception specification.
    pub(crate) fn with_basic_noexcept(&mut self, ty: QualType) -> QualType {
        let Some(p) =
            self.ast.types.proto_of(ty.ty()).or_else(|| self.ast.types.proto(ty)).copied()
        else {
            return ty;
        };
        let params = self.ast.types.params(&p).to_vec();
        self.ast.types.function(p.ret(), &params, p.info(), ExcSpec::BasicNoexcept)
    }

    // -- new ------------------------------------------------------------------

    /// A new-expression `::`(opt) `new` new-placement(opt) type
    /// new-initializer(opt) ([expr.new]); `loc` is its first token (`::`
    /// or `new`) and `end` its last.
    #[allow(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "clang's BuildCXXNew, step by step, with the new-type-id selection place"
    )]
    pub fn act_on_cxx_new(
        &mut self,
        global: bool,
        loc: Loc,
        placement: Option<NewPlacement>,
        tid: NewTypeId,
        init: NewInit,
        end: Loc,
        ty_place: Option<crate::performer::Performer>,
    ) -> ExprId {
        type AllocResult =
            Result<(Option<DeclId>, Option<DeclId>, bool, Option<kiln_ast::ids::ListId>), ExprId>;
        self.declare_global_new_delete();
        let mut kids: Vec<ExprId> = Vec::new();
        if let Some(p) = &placement {
            kids.extend(&p.args);
        }
        match &init {
            NewInit::Paren(v, ..) => kids.extend(v),
            NewInit::List(l) => kids.extend(list_exprs(l)),
            NewInit::None => {}
        }
        // The end of the allocated element type as written (clang's
        // `TypeRange` end; the parser sets it, an instantiation has the
        // type's start).
        let type_end = match tid.declarator.end {
            e if e == Loc::INVALID || tid.parenthesized => tid.loc,
            e => e,
        };
        let empty_parens = matches!(&init, NewInit::Paren(v, ..) if v.is_empty());
        let mut d = tid.declarator;
        self.warn_redundant_parens(None, &d);
        // The noptr-new-declarator: the leading array chunks (innermost
        // first, so in written order).
        let n_arrays = d.chunks.iter().take_while(|c| matches!(c, Chunk::Array { .. })).count();
        let arrays: Vec<(Option<ExprId>, Loc)> = d
            .chunks
            .drain(..n_arrays)
            .filter_map(|c| match c {
                Chunk::Array { size, loc } => Some((size, loc)),
                _ => None,
            })
            .collect();
        // Parentheses counted the drained chunks (WP-191 `ParenType`).
        for p in &mut d.parens {
            p.0 = p.0.saturating_sub(n_arrays);
        }
        kids.extend(arrays.iter().filter_map(|a| a.0));
        // [expr.new]/7: only the first bound may be omitted, and only
        // with an initializer.
        if let Some(&(None, at)) = arrays.first()
            && matches!(init, NewInit::None)
        {
            self.error(DiagId::sema_new_array_size_unknown, at);
            return self.recover_err(&kids, loc);
        }
        // [dcl.type.class.deduct]/2: a placeholder for a deduced class
        // type is not an array element (clang reports the innermost
        // array: a later bound's `[`, else the first bound).
        if d.chunks.is_empty()
            && self.is_ctad_placeholder(tid.base)
            && let Some(&(size, bracket)) = arrays.last()
        {
            let at = match size {
                _ if arrays.len() > 1 => bracket,
                Some(e) => self.begin_loc(e),
                None => tid.loc,
            };
            let d = self.diag(DiagId::sema_ctad_compound_type, at).arg("form array of");
            self.emit(d);
            return self.recover_err(&kids, loc);
        }
        // [dcl.type.auto.deduct]: an array of a placeholder type (`new
        // auto[n]`, `new C<T> auto[n]`, `new C<T> auto[2][N]`) is ill-formed
        // even when a bound or the type-constraint is dependent.
        if (self.is_undeduced_auto(tid.base) || self.contains_undeduced_auto(tid.base))
            && let Some(&(_, at)) = arrays.first()
        {
            self.error(DiagId::sema_new_array_of_auto, at);
            return self.recover_err(&kids, loc);
        }
        // A new-expression whose allocated type (including any later array
        // bound) is dependent is kept as written for instantiation
        // ([temp.res]). When only placement arguments, the first bound, or
        // the initializer are dependent, each non-dependent part is analyzed
        // in the pattern (clang's `BuildCXXNew`, WP-3902). A constrained
        // placeholder whose only dependence is its type-constraint still
        // runs the placeholder checks below (argument count, constraint
        // argument-list arity) before becoming a dependent new-expression.
        let later_dep = arrays.iter().skip(1).filter_map(|a| a.0).any(|k| {
            self.ast
                .exprs
                .get(k)
                .deps()
                .intersects(ExprDeps::TYPE_VALUE_INST | ExprDeps::UNEXPANDED_PACK)
        });
        let only_placeholder_dep =
            self.is_undeduced_auto(tid.base) && self.placeholder_constraint_dependent(tid.base);
        if later_dep || (self.is_dependent_type(tid.base) && !only_placeholder_dep) {
            if d.invalid
                || self.is_error_type(tid.base)
                || self.new_array_args_rejected(&init, !arrays.is_empty(), loc)
            {
                return self.recover_err(&kids, loc);
            }
            // The later bounds are part of the allocated type.
            let rest = std::mem::take(&mut d.chunks);
            d.chunks = arrays
                .iter()
                .skip(1)
                .map(|&(size, loc)| Chunk::Array { size, loc })
                .chain(rest)
                .collect();
            let later = arrays.len().saturating_sub(1);
            for p in d.parens.iter_mut().filter(|p| p.0 > 0) {
                p.0 += later;
            }
            let mut elem = self.type_for_declarator_at(tid.base, tid.loc, &d);
            if self.is_error_type(elem) {
                return self.recover_err(&kids, loc);
            }
            // [dcl.type.class.deduct]/2, [temp.dep.expr]/3: the placeholder
            // is deduced here as anywhere (the dependent placeholder for a
            // type-dependent initializer), so the expression is
            // type-dependent exactly when the type is, and a call taking it
            // waits for the instantiation (WP-3880).
            let written = elem;
            match self.new_ctad_elem(elem, &init, tid.loc) {
                Some(t) => elem = t,
                None => return self.recover_err(&kids, loc),
            }
            let expr = self.dependent_new(
                global,
                loc,
                placement,
                elem,
                arrays.first().copied(),
                init,
                false,
                tid.loc,
                end,
            );
            if tid.auto_loc.is_valid() && tid.auto_loc != tid.loc {
                self.inst.concepts.new_auto_locs.insert(expr, tid.auto_loc);
            }
            if elem != written && self.ast.types.has_written_exprs(written) {
                self.builder().set_cast_written_type(expr, written);
            }
            return expr;
        }
        let init_dep = match &init {
            NewInit::None => false,
            NewInit::Paren(v, ..) => v.iter().any(|&a| self.new_operand_dep(a)),
            NewInit::List(l) => self.new_list_dep(l),
        };
        // Every later bound is a converted constant expression of type
        // `std::size_t` ([expr.new]/6).
        let mut later: Vec<(Option<u64>, Loc)> = Vec::new();
        for &(size, at) in arrays.iter().skip(1) {
            match size {
                None => later.push((None, at)),
                Some(e) => match self.new_later_bound(e) {
                    Some(n) => later.push((Some(n), self.begin_loc(e))),
                    None => return self.recover_err(&kids, loc),
                },
            }
        }
        if d.invalid || self.is_error_type(tid.base) {
            return self.recover_err(&kids, loc);
        }
        let mut elem = self.type_for_declarator_at(tid.base, tid.loc, &d);
        // [dcl.fct]/6: `new F` of a qualified function typedef `F`.
        elem = self.check_qualified_fn_type(elem, &DeclSpec::new(tid.loc), &d);
        if self.is_error_type(elem) {
            return self.recover_err(&kids, loc);
        }
        let mut written_elem: Option<QualType> = None;
        // [dcl.type.class.deduct]/2: `new C(args)` (WP-071b).
        if self.is_ctad_placeholder(elem) {
            if self.ast.types.has_written_exprs(elem) {
                written_elem = Some(elem);
            }
            let ctad_collecting = self.push_attempt_collector();
            let ctad_res =
                self.with_selection_place(ty_place, |s| s.new_ctad_elem(elem, &init, tid.loc));
            let ctad_attempts = if ctad_collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            self.finish_new_type_attempts(ty_place, None, None, tid.loc, ctad_attempts);
            match ctad_res {
                Some(t) => elem = t,
                None => return self.recover_err(&kids, loc),
            }
        }
        // [dcl.type.auto.deduct]: `new auto(e)`, and a placeholder under
        // pointer and member-pointer declarators (`new auto Q::*(&Q::m)`).
        // `contains_undeduced_auto` walks every declarator the allocated
        // type can have (a function type's return included); an array of
        // `auto` and a vector of it were rejected by the declarator, and a
        // placeholder with a type-dependent initializer waits for
        // instantiation.
        let mut bare_paren_init = false;
        if self.is_undeduced_auto(elem) || self.contains_undeduced_auto(elem) {
            if let Some(&(_, at)) = arrays.first() {
                self.error(DiagId::sema_new_array_of_auto, at);
                return self.recover_err(&kids, loc);
            }
            let constraint_only_dep = !init_dep && self.placeholder_constraint_dependent(elem);
            let auto_at = if tid.auto_loc.is_valid() { tid.auto_loc } else { tid.loc };
            let auto_collecting = self.push_attempt_collector();
            let deduced = self.with_selection_place(ty_place, |s| {
                s.deduce_new_auto(
                    elem,
                    &init,
                    init_dep,
                    loc,
                    (tid.loc, auto_at),
                    &tid.constraint_arg_locs,
                )
            });
            let auto_attempts = if auto_collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            self.finish_new_type_attempts(ty_place, None, None, tid.loc, auto_attempts);
            match deduced {
                Some(t) => {
                    if t != elem && written_elem.is_none() && self.ast.types.has_written_exprs(elem)
                    {
                        written_elem = Some(elem);
                    }
                    elem = t;
                    bare_paren_init = constraint_only_dep;
                }
                None => return self.recover_err(&kids, loc),
            }
        }
        // The later bounds, outermost last.
        for (k, &(n, at)) in later.iter().enumerate().rev() {
            let bracket = arrays.get(k + 1).map_or(at, |a| a.1);
            elem = match n {
                Some(n) => {
                    if self.array_too_large(n, elem) {
                        let msg = self
                            .diag(DiagId::sema_array_too_large, at)
                            .arg(self.element_count_text(n));
                        self.emit(msg);
                        return self.recover_err(&kids, loc);
                    }
                    if self.check_array_element_alignment(elem, bracket) {
                        return self.recover_err(&kids, loc);
                    }
                    // The bound as written (spec/types.md §7.2 "Written
                    // bounds", WP-3015).
                    let w =
                        arrays.get(k + 1).and_then(|a| a.0).map(|e| self.written_array_bound(e));
                    self.ast.types.constant_array(elem, n, w)
                }
                None => self.ast.types.incomplete_array(elem),
            };
        }
        // The first bound of `new T[n]` (WP-1595, clang `BuildCXXNew`'s
        // `BuildArrayType` of the allocated type); clang reports it at
        // the type-id.
        if !arrays.is_empty() && self.check_array_element_alignment(elem, tid.loc) {
            return self.recover_err(&kids, loc);
        }
        if self.new_array_args_rejected(
            &init,
            !arrays.is_empty() || self.ast.types.is_array(elem),
            loc,
        ) {
            return self.recover_err(&kids, loc);
        }
        if self.is_dependent_type(elem) || self.contains_auto(elem) {
            let first = arrays.first().copied();
            let expr = self.dependent_new(
                global,
                loc,
                placement,
                elem,
                first,
                init,
                bare_paren_init,
                tid.loc,
                end,
            );
            if tid.auto_loc.is_valid() && tid.auto_loc != tid.loc {
                self.inst.concepts.new_auto_locs.insert(expr, tid.auto_loc);
            }
            if let Some(w) = written_elem {
                self.builder().set_cast_written_type(expr, w);
            }
            return expr;
        }
        // [expr.new]/5: a typedef of an array type allocates an array.
        let mut first: Option<(Option<ExprId>, Loc)> = arrays.first().copied();
        let mut synthesized_size = None;
        if first.is_none()
            && self.ast.types.is_array(elem)
            && let Some(n) = self.ast.types.array_size(elem)
        {
            let size_t = self.size_type();
            let lit = self.builder().int_literal(size_t, n, Radix::Decimal, tid.loc);
            synthesized_size = Some((lit, n));
            elem = self.ast.types.element(elem).unwrap_or(QualType::ERROR);
            first = Some((None, tid.loc));
        }
        let array_form = first.is_some();
        let chk_collecting = ty_place.is_none() && self.push_attempt_collector();
        let alloc_ty_ok =
            self.with_selection_place(ty_place, |s| s.check_allocated_type(elem, tid.loc));
        if chk_collecting {
            let chk_attempts = self.pop_attempt_collector();
            self.finish_new_type_attempts(ty_place, None, None, tid.loc, chk_attempts);
        }
        if !alloc_ty_ok {
            return self.recover_err(&kids, loc);
        }
        // The first bound: implicitly converted to `std::size_t`
        // ([expr.new]/8, C++14 rules), checked against the maximum array
        // size when constant; a dependent bound waits for instantiation
        // (keeping the bound conversion and allocation lookup in the
        // specialization, spec/ast.md §18.13.6).
        let bound_dep = matches!(first, Some((Some(e), _)) if self
            .ast
            .exprs
            .get(e)
            .deps()
            .intersects(ExprDeps::TYPE_VALUE_INST | ExprDeps::UNEXPANDED_PACK));
        let mut array_size = synthesized_size.map(|(e, _)| e);
        let mut const_bound: Option<u64> = synthesized_size.map(|(_, n)| n);
        if let Some((Some(e), _)) = first {
            if bound_dep {
                array_size = Some(e);
            } else {
                match self.convert_new_size(e, elem, loc) {
                    Some((c, v)) => {
                        array_size = Some(c);
                        const_bound = v;
                        if tid.parenthesized && v.is_none() {
                            let at = self.begin_loc(e);
                            self.error(DiagId::sema_new_paren_array_nonconst, at);
                        }
                    }
                    None => return self.recover_err(&kids, loc),
                }
            }
        }
        let (size, align) = self.query_type_size_align_ref(elem).unwrap_or((1, 1));
        let _ = size;
        // Class element types: constructors (WP-067b) and array cookies
        // (WP-076) are not supported yet.
        let class_unsupported = self.new_class_unsupported(elem, array_form, &init, tid.loc);
        // The allocation function ([expr.new]/12-19): deferred to
        // instantiation when the array bound is dependent or any placement
        // argument is type-dependent or contains an unexpanded pack (WP-3902).
        let place_dep =
            placement.as_ref().is_some_and(|p| p.args.iter().any(|&a| self.new_operand_dep(a)));
        if placement
            .as_ref()
            .is_some_and(|p| p.args.iter().any(|&a| self.is_error_type(self.ety(a))))
        {
            return self.recover_err(&kids, loc);
        }
        // Collector A (WP-4790 D9): allocation & deallocation function
        // selection and placement argument conversions link to the `new`
        // operator place (stashed on the result expression for
        // `note_written_new_delete` / `note_written_spec_oper`).
        let alloc_expr_mark = self.ast.exprs.len();
        let alloc_collecting = self.push_attempt_collector();
        let alloc_result: AllocResult = if bound_dep || place_dep {
            let placement_list = placement.map(|p| {
                let args = self.dependent_args(&p.args);
                self.ast.lists.push(&args)
            });
            Ok((None, None, false, placement_list))
        } else {
            (|| {
                // WP-1487: only with aligned allocation (C++17, or the flags).
                let mut pass_align = self.aligned_allocation && align > self.abi.default_new_align;
                let op =
                    if array_form { OverloadedOperator::ArrayNew } else { OverloadedOperator::New };
                // A class element type's own `operator new` (unless `::new`) is
                // looked up in the class first ([expr.new]/12).
                self.lmarks.suspend(true);
                let alloc = self.alloc_fns(elem, op, global, loc);
                self.lmarks.suspend(false);
                self.note_lookup_mark_at(loc, true);
                let place_args: Vec<ExprId> =
                    placement.as_ref().map(|p| p.args.clone()).unwrap_or_default();
                // With function templates among them, the non-template functions
                // and the templates' deduced specializations go through overload
                // resolution together ([expr.new]/20, [over.match.best]): a
                // template's exact match beats a non-template's conversion
                // (`template <class A> void* operator new(size_t, A*)` over the
                // library's `operator new(size_t, void*)`).
                let mut tmpl_notes: Option<Vec<kiln_diag::Diag>> = None;
                // P2719: once a type-aware allocation function is declared, the
                // type-aware candidates are tried first with `std::type_identity
                // <T>{}` prepended (and the alignment, then without it), and only
                // when none is viable the others as usual (clang
                // `resolveAllocationOverload`).
                // `std::type_identity<T>` is built and required complete at the
                // expression's start; an incomplete one makes the expression
                // invalid, a malformed one falls back to the untyped functions
                // (clang `FindAllocationFunctions`).
                let ti = if self.global_ops.seen_type_aware {
                    self.std_type_identity(elem, loc)
                } else {
                    None
                };
                if let Some(t) = ti
                    && !self.require_complete(t, loc)
                {
                    return Err(self.recover_err(&kids, loc));
                }
                let (typed_fns, untyped_fns): (Vec<DeclId>, Vec<DeclId>) = alloc
                    .fns
                    .iter()
                    .chain(&alloc.templates)
                    .partition(|&&d| self.is_type_aware_alloc_fn(d));
                let mut found = Ok(None);
                if ti.is_some() && !typed_fns.is_empty() {
                    found = self.find_operator_new_template(
                        &typed_fns,
                        &place_args,
                        true,
                        (ti, loc),
                        &mut tmpl_notes,
                    );
                }
                if matches!(found, Ok(None)) {
                    tmpl_notes = None;
                    found = if alloc.templates.is_empty() {
                        self.find_operator_new(&untyped_fns, &place_args, pass_align, loc)
                    } else if untyped_fns.is_empty() {
                        Ok(None)
                    } else {
                        self.find_operator_new_template(
                            &untyped_fns,
                            &place_args,
                            pass_align,
                            (None, loc),
                            &mut tmpl_notes,
                        )
                    };
                }
                // An ambiguous best candidate (typed or not) is clang's
                // `err_ovl_ambiguous_call` with the tied candidates; the
                // expression is invalid, with no fallback to the untyped set
                // (P2719, clang `resolveAllocationOverload`).
                let found = match found {
                    Ok(f) => f,
                    Err(amb) => {
                        if !alloc.ambiguous {
                            let msg = self
                                .diag(DiagId::sema_ovl_ambiguous_call, loc)
                                .arg(op_spelling(op));
                            let msg = amb.into_iter().fold(msg, kiln_diag::Diag::with_note);
                            self.emit(msg);
                        }
                        return Err(self.recover_err(&kids, loc));
                    }
                };
                let Some((op_new, with_align)) = found else {
                    let ptr_like = place_args.len() == 1 && {
                        let t = self.ast.exprs.get(place_args[0]).ty();
                        self.ast.types.is_array(t)
                            || self
                                .ast
                                .types
                                .pointee(t)
                                .is_some_and(|p| !self.ast.types.is_function(p))
                    };
                    let name = format!("'{}'", op_spelling(op));
                    // "include <new>" only when the lookup was not in the class
                    // (clang `resolveAllocationOverload`, `!R.isClassLookup()`): a
                    // class's own `operator new` hides the global placement form.
                    if ptr_like && !alloc.in_class {
                        let msg = self.diag(DiagId::sema_placement_new_no_operator, loc).arg(name);
                        self.emit(msg);
                    } else {
                        let msg = self
                            .diag(DiagId::sema_ovl_no_viable_function_in_call, loc)
                            .arg(op_spelling(op));
                        let msg = match tmpl_notes.take() {
                            // With templates, the notes are overload resolution's own
                            // (a template's deduced specialization included).
                            Some(notes) => notes.into_iter().fold(msg, kiln_diag::Diag::with_note),
                            None => {
                                self.operator_new_candidate_notes(msg, &untyped_fns, &place_args)
                            }
                        };
                        self.emit(msg);
                    }
                    return Err(self.recover_err(&kids, loc));
                };
                pass_align = with_align;
                // A class's own allocation function must be accessible
                // ([expr.new]/19; clang's `CheckAllocationAccess`). As clang, an
                // inaccessible one does not invalidate the expression, so the
                // matching deallocation function is still checked below.
                if let Some(naming) = alloc.naming {
                    self.check_member_access(alloc.found_decl(op_new), naming, None, loc);
                }
                if self.is_deleted_fn(op_new)
                    && let Some(notes) = tmpl_notes.take()
                {
                    // Chosen by overload resolution: clang's `err_ovl_deleted_call`
                    // names the operator and lists every candidate.
                    let msg = self
                        .diag(DiagId::sema_call_deleted_function, loc)
                        .arg(format!("'{}'", op_spelling(op)))
                        .arg(self.delete_message_suffix(op_new));
                    let msg = notes.into_iter().fold(msg, kiln_diag::Diag::with_note);
                    // The new-expression writes no name of the allocation
                    // function (spec/diag.md §10.6).
                    self.emit(msg.no_written_subject());
                    return Err(self.recover_err(&kids, loc));
                }
                if self.is_deleted_fn(op_new) {
                    let own = self.ast.decls.function(op_new).is_some_and(|x| x.spec.is_deleted());
                    let note = self
                        .diag(DiagId::note_candidate_deleted, self.ast.decls.get(op_new).loc())
                        .arg(u8::from(!own));
                    let msg = self
                        .diag(DiagId::sema_call_deleted_function, loc)
                        .arg(self.decl_arg(op_new))
                        .arg(self.delete_message_suffix(op_new))
                        .with_note(note);
                    self.emit(msg.no_written_subject());
                    return Err(self.recover_err(&kids, loc));
                }
                self.mark_function_referenced(op_new, loc);
                let (params, variadic) = self.fn_params(op_new).unwrap_or_default();
                let typed = self.is_type_aware_alloc_fn(op_new);
                let skip = 1 + usize::from(typed) + usize::from(pass_align);
                let mut conv_place = Vec::with_capacity(place_args.len());
                for (i, &a) in place_args.iter().enumerate() {
                    let c = match params.get(skip + i) {
                        Some(&pt) => {
                            let to = if self.ast.types.is_reference(pt) {
                                pt
                            } else {
                                conv::strip_cv(self, pt)
                            };
                            // [expr.new]/20, [dcl.init.general]/16.1: a braced
                            // placement argument copy-list-initializes its
                            // parameter, as a call's does.
                            match self.take_braced_arg(a) {
                                Some(l) => {
                                    self.init_list_entity(to, &l, l.lbrace, ConvCtx::Argument, None)
                                }
                                None => self.convert_for_init(a, to, ConvCtx::Argument),
                            }
                        }
                        None if variadic && self.is_braced_arg(a) => {
                            // [expr.call]/12: no braced-init-list for the ellipsis.
                            if let Some(l) = self.take_braced_arg(a) {
                                self.braced_variadic_argument(&l, 0);
                            }
                            return Err(self.recover_err(&kids, loc));
                        }
                        None if variadic => {
                            let c = conv::decay(self, a);
                            conv::lvalue_to_rvalue(self, c)
                        }
                        None => a,
                    };
                    conv_place.push(c);
                }
                // The default arguments of the parameters past the placement
                // arguments, as a call's ([expr.call]/7; clang
                // `GatherArgumentsForCall` in `BuildCXXNew`).
                if params.len() > skip + place_args.len() {
                    let Some(defs) = self.new_default_args(op_new, skip + place_args.len(), loc)
                    else {
                        return Err(self.recover_err(&kids, loc));
                    };
                    conv_place.extend(defs);
                }
                // The matching deallocation function, called if the
                // initialization throws ([expr.new]/28).
                // clang treats any allocation function other than `(size_t)` as a
                // placement one here, so an aligned `operator new` is matched by
                // the unsized aligned `operator delete` (`isPlacementNew`).
                let non_placement = if typed { 3 } else { 1 };
                let Ok(op_delete) = self.matching_operator_delete(
                    elem,
                    global,
                    array_form,
                    placement.is_some() || params.len() != non_placement || variadic,
                    placement.is_some(),
                    &params,
                    pass_align,
                    (op_new, ti),
                    (tid.loc, loc),
                ) else {
                    return Err(self.recover_err(&kids, loc));
                };
                if let Some((od, naming)) = op_delete {
                    // The deallocation function is access-checked at the
                    // new-expression too ([expr.new]/28, [class.access]/1), and
                    // must not be deleted (P3769R1); clang looks it up only when
                    // exceptions are enabled.
                    if self.exceptions {
                        if let Some((naming, via)) = naming {
                            self.check_member_access_distinct(via, naming, loc);
                        }
                        // A deleted one makes the new-expression invalid (clang
                        // `BuildCXXNew`: `DiagnoseUseOfDecl` returns an error).
                        if self.is_deleted_fn(od) {
                            self.diagnose_deleted_use(od, loc);
                            return Err(self.recover_err(&kids, loc));
                        }
                        self.diagnose_deleted_use(od, loc);
                    }
                    self.mark_function_referenced(od, loc);
                }
                let op_delete = op_delete.map(|d| d.0);
                // The list keeps the default arguments of an allocation function
                // called without new-placement (`new A` with `operator new(size_t,
                // float = 0)`), as clang's placement arguments do: they are passed
                // to the matching placement deallocation function too
                // ([expr.new]/28).
                let placement_list = (placement.is_some() || !conv_place.is_empty())
                    .then(|| self.ast.lists.push(&conv_place));
                Ok((Some(op_new), op_delete, pass_align, placement_list))
            })()
        };
        let mut alloc_attempts = if alloc_collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        if self.ast.written_refs.subst_keys_on() {
            self.drain_expr_attempts_since(alloc_expr_mark, &mut alloc_attempts);
        }
        let (op_new, op_delete, pass_align, placement_list) = match alloc_result {
            Ok(v) => v,
            Err(err_expr) => {
                self.propagate_selection_attempts(alloc_attempts);
                return err_expr;
            }
        };
        // The initializer ([expr.new]/23): kept as written when type-dependent
        // or containing an unexpanded pack, otherwise analyzed now (WP-3902).
        // Collector B (WP-4790 D9): object initialization links to `ty_place`
        // (never stashed on the `CXXNewExpr`).
        let (style, init_expr) = if init_dep {
            match init {
                NewInit::None => (NewInitStyle::None, None),
                NewInit::Paren(v, open, rparen) => {
                    let v = self.dependent_args(&v);
                    (NewInitStyle::Parens, Some(self.builder().paren_list(&v, open, rparen)))
                }
                NewInit::List(l) => (NewInitStyle::Braces, Some(self.dependent_init_list(&l))),
            }
        } else {
            let style = match init {
                NewInit::None => NewInitStyle::None,
                NewInit::Paren(..) => NewInitStyle::Parens,
                NewInit::List(_) => NewInitStyle::Braces,
            };
            let init_expr = if class_unsupported {
                None
            } else if self.new_init_has_error(&init) {
                self.propagate_selection_attempts(alloc_attempts);
                return self.recover_err(&kids, loc);
            } else {
                let init_collecting = self.push_attempt_collector();
                let init_res = self.with_selection_place(ty_place, |s| {
                    let first = NewBound { first, unbuilt_from: None };
                    s.new_initializer(elem, array_form, first, const_bound, init, tid.loc)
                });
                let init_attempts = if init_collecting {
                    self.pop_attempt_collector()
                } else {
                    crate::written_keys::AttemptBuf::new()
                };
                let init_udc = init_res
                    .as_ref()
                    .ok()
                    .and_then(|&(e, _)| e)
                    .and_then(|e| self.udc_performer_of_new_expr(e));
                let init_ctor = init_res
                    .as_ref()
                    .ok()
                    .and_then(|&(e, _)| e)
                    .and_then(|e| self.selected_ctor_of_expr(e));
                self.finish_new_type_attempts(
                    ty_place,
                    init_udc,
                    init_ctor,
                    tid.loc,
                    init_attempts,
                );
                if let Ok((e, completed)) = init_res {
                    // [expr.new]/24 (spec/sema-class.md §5.6).
                    if let Some(x) = e {
                        let ty = self.ast.exprs.get(x).ty();
                        self.check_new_lifetime(x, ty);
                    }
                    if let Some(n) = completed {
                        let size_t = self.size_type();
                        array_size =
                            Some(self.builder().int_literal(size_t, n, Radix::Decimal, tid.loc));
                    } else if empty_parens
                        && matches!(first, Some((None, _)))
                        && array_size.is_none()
                    {
                        // [expr.new]/7: an omitted bound needs an initializer
                        // that gives it, and `()` value-initializes no
                        // element ([dcl.init.general]/16.4; clang
                        // `BuildCXXNew`, every language mode).
                        self.error(DiagId::sema_new_array_size_unknown_from_init, type_end);
                        self.propagate_selection_attempts(alloc_attempts);
                        return self.recover_err(&kids, loc);
                    }
                    e
                } else {
                    self.propagate_selection_attempts(alloc_attempts);
                    return self.recover_err(&kids, loc);
                }
            };
            (style, init_expr)
        };
        if array_form {
            // [expr.new]/27: the destructor of an array's elements is
            // potentially invoked (odr-used, [basic.def.odr]/8).
            // clang `BuildCXXNew` diagnoses both at the type's location,
            // an inaccessible one as for a temporary.
            let at = tid.loc;
            let access = DiagId::sema_temp_dtor_access;
            let dtor_collecting = ty_place.is_none() && self.push_attempt_collector();
            let dtor_ok = self
                .with_selection_place(ty_place, |s| {
                    s.mark_element_dtor_referenced(elem, (at, access), at)
                })
                .is_some();
            if dtor_collecting {
                let dtor_attempts = self.pop_attempt_collector();
                self.finish_new_type_attempts(ty_place, None, None, tid.loc, dtor_attempts);
            }
            if !dtor_ok {
                self.propagate_selection_attempts(alloc_attempts);
                return self.recover_err(&kids, loc);
            }
        }
        let mut flags = ExprFlags::NONE;
        if global {
            flags = flags.with(ExprFlags::GLOBAL);
        }
        if array_form {
            flags = flags.with(ExprFlags::ARRAY_FORM);
        }
        if pass_align {
            flags = flags.with(ExprFlags::PASS_ALIGN);
        }
        let ty = self.ast.types.pointer_to(elem);
        let extra = NewExtra {
            allocated_ty: elem,
            array_size,
            init: init_expr,
            placement: placement_list,
            operator_new: op_new.map(|d| self.ast.latest(d)),
            operator_delete: op_delete.map(|d| self.ast.latest(d)),
            type_loc: tid.loc,
        };
        let expr = self.builder().cxx_new(ty, flags, style, extra, loc, end);
        if let Some(w) = written_elem {
            self.builder().set_cast_written_type(expr, w);
        }
        if let Some(op_new) = op_new
            && self.records_written_refs()
        {
            self.note_token_less_new(expr, loc, op_new, op_delete);
        }
        if !alloc_attempts.is_empty() {
            self.stash_expr_attempts(expr, alloc_attempts);
        }
        expr
    }

    /// Attaches deduction, completion, or object-initialization attempts of a
    /// `new`-expression to a `SelectedCtor` row (when a constructor was
    /// selected at `ty_place`), to its written type place `ty_place`, or (for
    /// placeholder / type-less forms such as `new auto(e)`) to an emitted UDC
    /// row or an on-demand `TokenLessRole::NewInit` row at `type_loc`.
    fn finish_new_type_attempts(
        &mut self,
        ty_place: Option<crate::performer::Performer>,
        udc: Option<crate::performer::Performer>,
        init_ctor: Option<(ExprId, DeclId)>,
        type_loc: Loc,
        mut attempts: crate::written_keys::AttemptBuf,
    ) {
        if attempts.is_unused() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        if let Some(p) = ty_place {
            if let Some((ctor_expr, ctor)) = init_ctor
                && p.kind() == crate::performer::SiteKind::TypeHead
                && p.place().is_some_and(|pl| !self.ast.written_refs.place_records_selection(pl))
                && self.try_attach_selected_ctor_attempts(ctor_expr, ctor, p.head(), &mut attempts)
            {
                self.recycle_attempt_vec(attempts);
                return;
            }
            self.attach_selection_attempts(p, attempts);
        } else if let Some(udc) = udc {
            self.attach_selection_attempts_held(udc, attempts);
        } else {
            self.finish_token_less_site_attempts(
                type_loc,
                kiln_ast::written_refs::TokenLessRole::NewInit,
                attempts,
            );
        }
    }

    /// True if `e` (or a braced-init-list placeholder behind it) is
    /// type-dependent, a pack expansion, or contains an unexpanded pack —
    /// the condition under which an operand defers allocation lookup, array
    /// size conversion, or initialization to instantiation (WP-3902).
    fn new_operand_dep(&self, e: ExprId) -> bool {
        if self.ast.exprs.get(e).deps().intersects(ExprDeps::TYPE | ExprDeps::UNEXPANDED_PACK) {
            return true;
        }
        self.braced_args.iter().any(|(x, l)| *x == e && self.new_list_dep(l))
    }

    /// True if any item (recursively) of `l` is type-dependent, contains an
    /// unexpanded pack, or has a value-dependent array designator index.
    fn new_list_dep(&self, l: &InitList) -> bool {
        l.items.iter().any(|it| {
            it.designator.iter().any(|d| match *d {
                crate::init::Designator::Index(e, _) => self.expr_is_value_dependent(e),
                crate::init::Designator::Range(a, b, _, _) => {
                    self.expr_is_value_dependent(a) || self.expr_is_value_dependent(b)
                }
                crate::init::Designator::Field(..) => false,
            }) || match &it.value {
                InitValue::Expr(e) => self.new_operand_dep(*e),
                InitValue::List(n) => self.new_list_dep(n),
            }
        })
    }

    /// The allocated type `elem` with a placeholder for a deduced class
    /// type deduced from `init` (WP-071b): the dependent placeholder for a
    /// type-dependent initializer, or for one naming a template template
    /// parameter (WP-3880); any other `elem` unchanged. `None` after a
    /// diagnostic at `at`.
    fn new_ctad_elem(&mut self, elem: QualType, init: &NewInit, at: Loc) -> Option<QualType> {
        if let Some(t) = self.dependent_ttp_placeholder(elem) {
            return Some(t);
        }
        if !self.is_ctad_placeholder(elem) {
            return Some(elem);
        }
        match init {
            NewInit::None => self.deduce_ctad(elem, &[], &[], CtadInit::Direct, at),
            NewInit::Paren(es, l, r) => {
                let i = Initializer::Paren(es.clone(), *l, *r);
                self.ctad_for_initializer(elem, &i, false, at)
            }
            NewInit::List(l) => {
                let i = Initializer::List(l.clone());
                self.ctad_for_initializer(elem, &i, true, at)
            }
        }
    }

    /// A new-expression whose allocated type or operands are dependent,
    /// kept as written for instantiation (clang's `BuildCXXNew` for a
    /// dependent type): the allocated type `elem` with its later bounds,
    /// the first bound as written, the placement arguments and the
    /// initializer as a `ParenListExpr` or dependent `InitListExpr`; no
    /// allocation function is looked up.
    #[allow(clippy::too_many_arguments, reason = "the parts of the new-expression")]
    fn dependent_new(
        &mut self,
        global: bool,
        loc: Loc,
        placement: Option<NewPlacement>,
        elem: QualType,
        first: Option<(Option<ExprId>, Loc)>,
        init: NewInit,
        bare_paren_init: bool,
        type_loc: Loc,
        end: Loc,
    ) -> ExprId {
        let (style, init_expr) = match init {
            NewInit::None => (NewInitStyle::None, None),
            NewInit::Paren(v, open, rparen) => {
                // When only a placeholder's type-constraint is dependent and
                // the single parenthesized initializer is non-dependent
                // (`new C<T> auto(2.5)`), clang keeps the expression directly
                // rather than wrapping it in a `ParenListExpr`.
                if bare_paren_init
                    && let [e] = v.as_slice()
                    && !matches!(
                        self.ast.exprs.get(*e).kind(),
                        ExprKind::InitListExpr
                            | ExprKind::ParenListExpr
                            | ExprKind::CXXConstructExpr
                            | ExprKind::CXXParenListInitExpr
                            | ExprKind::ImplicitValueInitExpr
                            | ExprKind::ArrayInitLoopExpr
                            | ExprKind::PackExpansionExpr
                    )
                {
                    (NewInitStyle::Parens, Some(*e))
                } else {
                    // Braced arguments keep their nested lists.
                    let v = self.dependent_args(&v);
                    (NewInitStyle::Parens, Some(self.builder().paren_list(&v, open, rparen)))
                }
            }
            NewInit::List(l) => (NewInitStyle::Braces, Some(self.dependent_init_list(&l))),
        };
        let mut flags = ExprFlags::NONE;
        if global {
            flags = flags.with(ExprFlags::GLOBAL);
        }
        if first.is_some() {
            flags = flags.with(ExprFlags::ARRAY_FORM);
        }
        // Braced placement arguments keep their nested lists.
        let placement_list = placement.map(|p| {
            let args = self.dependent_args(&p.args);
            self.ast.lists.push(&args)
        });
        // `new auto(e)` with a dependent `e`: the type is deduced later.
        let ty = if self.contains_auto(elem) {
            QualType::DEPENDENT
        } else {
            self.ast.types.pointer_to(elem)
        };
        let extra = NewExtra {
            allocated_ty: elem,
            array_size: first.and_then(|f| f.0),
            init: init_expr,
            placement: placement_list,
            operator_new: None,
            operator_delete: None,
            type_loc,
        };
        self.builder().cxx_new(ty, flags, style, extra, loc, end)
    }

    /// Extracts the single initializer expression for `new auto(...)` /
    /// `new auto{...}`, diagnosing missing, multiple, or parenthesized/nested
    /// braced initializer lists ([expr.new]/2, [dcl.type.auto.deduct]) even
    /// when the initializer or allocated type is dependent (clang's
    /// `BuildCXXNew`).
    fn new_auto_single_init(
        &mut self,
        declared: QualType,
        init: &NewInit,
        loc: Loc,
    ) -> Option<ExprId> {
        match init {
            NewInit::None => {
                let msg = self
                    .diag(DiagId::sema_new_auto_requires_ctor_arg, loc)
                    .arg(self.ty_arg(declared));
                self.emit(msg);
                None
            }
            NewInit::Paren(v, ..) => {
                if v.is_empty() {
                    let msg = self
                        .diag(DiagId::sema_new_auto_requires_ctor_arg, loc)
                        .arg(self.ty_arg(declared));
                    self.emit(msg);
                    return None;
                }
                if v.len() > 1 {
                    let at = self.begin_loc(v[1]);
                    for &a in v {
                        let _ = self.take_braced_arg(a);
                    }
                    let msg = self
                        .diag(DiagId::sema_new_auto_multiple_args, at)
                        .arg(self.ty_arg(declared));
                    self.emit(msg);
                    return None;
                }
                let e = v[0];
                if self.is_braced_arg(e) {
                    let brace = self.ast.exprs.get(e).loc();
                    let _ = self.take_braced_arg(e);
                    let msg = self
                        .diag(DiagId::sema_auto_expr_init_paren_braces, brace)
                        .arg(0u8)
                        .arg(self.ty_arg(declared));
                    self.emit(msg);
                    return None;
                }
                Some(e)
            }
            NewInit::List(l) => {
                if l.items.is_empty() {
                    let msg = self
                        .diag(DiagId::sema_new_auto_requires_ctor_arg, loc)
                        .arg(self.ty_arg(declared));
                    self.emit(msg);
                    return None;
                }
                if l.items.len() > 1 {
                    let at = match &l.items[1].value {
                        InitValue::Expr(e) => self.begin_loc(*e),
                        InitValue::List(n) => n.lbrace,
                    };
                    let msg = self
                        .diag(DiagId::sema_new_auto_multiple_args, at)
                        .arg(self.ty_arg(declared));
                    self.emit(msg);
                    return None;
                }
                let it = &l.items[0];
                match &it.value {
                    InitValue::Expr(e) => Some(*e),
                    InitValue::List(n) if it.designator.is_empty() => {
                        if self.list_has_expr_error(n) {
                            return None;
                        }
                        let msg = self
                            .diag(DiagId::sema_auto_expr_init_paren_braces, n.lbrace)
                            .arg(1u8)
                            .arg(self.ty_arg(declared));
                        self.emit(msg);
                        None
                    }
                    InitValue::List(n) => {
                        if self.list_has_expr_error(n) {
                            return None;
                        }
                        let msg = self
                            .diag(DiagId::sema_new_auto_multiple_args, n.lbrace)
                            .arg(self.ty_arg(declared));
                        self.emit(msg);
                        None
                    }
                }
            }
        }
    }

    /// `new auto(e)` / `new auto{e}`: the type deduced from the single
    /// initializer ([expr.new]/2, [dcl.type.auto.deduct]), with any
    /// type-constraint checked against the deduced placeholder type.
    fn deduce_new_auto(
        &mut self,
        declared: QualType,
        init: &NewInit,
        init_dep: bool,
        loc: Loc,
        at: (Loc, Loc),
        arg_locs: &[Loc],
    ) -> Option<QualType> {
        use crate::templ::auto::{AutoFail, AutoInit};
        let e = self.new_auto_single_init(declared, init, loc)?;
        let ety = self.ast.exprs.get(e).ty();
        if self.is_error_type(ety) {
            return None;
        }
        if init_dep
            || (self.is_dependent_type(declared)
                && !self.placeholder_constraint_dependent(declared))
        {
            return Some(declared);
        }
        if self.placeholder_constraint_dependent(declared)
            && !self.dependent_placeholder_constraint_list_ok(declared, arg_locs, at.1)
        {
            return None;
        }
        // Deduce through `deduce_auto` so deferred function template-ids,
        // member overload sets, and compound placeholders (`new auto*`,
        // `new auto Q::*`, `new decltype(auto)`) all follow
        // [dcl.type.auto.deduct] / [temp.deduct.call].
        match self.deduce_auto(declared, &[Some(e)], AutoInit::Expr) {
            Ok(t) => self.check_placeholder_constraint(declared, t, at).then_some(t),
            Err(AutoFail::Error) => None,
            Err(_) => {
                if self.placeholder_keyword(declared)
                    == Some(kiln_ast::types::AutoKeyword::DecltypeAuto)
                    && self.check_overload_use(e)
                {
                    return None;
                }
                let msg = self
                    .diag(DiagId::sema_new_auto_incompatible_arg, loc)
                    .arg(self.ty_arg(declared))
                    .arg(self.ty_arg(ety));
                self.emit(msg);
                None
            }
        }
    }

    /// True if `t` is, or is a compound type built on, an undeduced
    /// placeholder; one the deduction walk does not reach (an array of
    /// it) is unsupported.
    fn contains_auto(&self, t: QualType) -> bool {
        let mut t = t;
        loop {
            if self.is_undeduced_auto(t) {
                return true;
            }
            let ty = &self.ast.types;
            match ty.pointee(t).or_else(|| ty.element(t)) {
                Some(n) => t = n,
                None => return false,
            }
        }
    }

    /// clang's `CheckAllocatedType` ([expr.new]/1): the allocated type is
    /// a complete object type.
    fn check_allocated_type(&mut self, t: QualType, at: Loc) -> bool {
        let id = if self.ast.types.is_function(t) {
            DiagId::sema_new_function_type
        } else if self.ast.types.is_reference(t) {
            DiagId::sema_new_reference_type
        } else if !self.require_complete(t, at) {
            let msg = self.diag(DiagId::sema_new_incomplete_type, at).arg(self.ty_arg(t));
            self.emit(self.incomplete_note(msg, t));
            return false;
        } else {
            return !self.require_non_abstract_alloc(at, t);
        };
        let msg = self.diag(id, at).arg(self.ty_arg(t));
        self.emit(msg);
        false
    }

    /// A later array bound of a new-declarator: a converted constant
    /// expression of type `std::size_t` ([expr.new]/6); `None` after a
    /// diagnostic.
    fn new_later_bound(&mut self, e: ExprId) -> Option<u64> {
        let mut e = e;
        let ety = self.ast.exprs.get(e).ty();
        if self.is_error_type(ety) {
            return None;
        }
        let at = self.begin_loc(e);
        let size_t = self.size_type();
        let c = if self.std < kiln_lex::Std::Cxx14 {
            let mut ety = ety;
            let t = &self.ast.types;
            let mut integral =
                t.is_integral(ety) || t.as_enum(ety).is_some_and(|en| !self.is_scoped_enum(en));
            if !integral
                && self.std >= kiln_lex::Std::Cxx11
                && self.ast.types.as_record(ety).is_some()
            {
                match self.contextual_class_conversion(ContextualConv::IntegralConstant, e, at) {
                    Some(c) if self.is_err_expr(c) => return None,
                    Some(c) => {
                        e = c;
                        ety = self.ast.exprs.get(e).ty();
                        integral = true;
                    }
                    None => {}
                }
            }
            if !integral {
                let id = if self.ast.types.is_floating(ety) {
                    DiagId::sema_cce_conversion_not_allowed
                } else {
                    DiagId::sema_cce_not_implicitly_convertible
                };
                let msg = self.diag(id, at).arg(self.ty_arg(ety)).arg(self.ty_arg(size_t));
                self.emit(msg);
                return None;
            }
            let c = conv::lvalue_to_rvalue(self, e);
            match conv::implicit_convert(self, c, size_t, ConvCtx::Initialization) {
                Ok(c) => c,
                Err(err) => {
                    self.emit_conv_error(err, at);
                    return None;
                }
            }
        } else {
            self.convert_cce_integral(e, size_t)?.0
        };
        let c = self.act_on_constant_full_expr(c);
        match self.eval_int(c, EvalContext::converted(at)) {
            Ok(v) => {
                let n = u64::try_from(v).ok()?;
                Some(n)
            }
            Err(f) => {
                let d = self.diag(DiagId::sema_expr_not_cce, at).arg("array size");
                let d = Self::with_failure_notes(d, f);
                self.emit(d);
                None
            }
        }
    }

    /// The first array bound converted to `std::size_t` ([expr.new]/8)
    /// and its value when it is a constant; `None` after a diagnostic.
    fn convert_new_size(
        &mut self,
        e: ExprId,
        elem: QualType,
        new_loc: Loc,
    ) -> Option<(ExprId, Option<u64>)> {
        let mut e = e;
        let mut ety = self.ast.exprs.get(e).ty();
        if self.is_error_type(ety) {
            return None;
        }
        let at = self.begin_loc(e);
        let size_t = self.size_type();
        if self.std < kiln_lex::Std::Cxx14 {
            // C++11 [expr.new]/6: contextually implicitly converted to an
            // integral or unscoped enumeration type (`switch_conv.rs`),
            // diagnosed at the new-expression.
            let mut ok = self.contextual_target_matches(ContextualConv::ArraySize, ety);
            if !ok && self.ast.types.as_record(ety).is_some() {
                match self.contextual_class_conversion(ContextualConv::ArraySize, e, new_loc) {
                    Some(c) if self.is_err_expr(c) => return None,
                    Some(c) => {
                        let conv_ty = self.ast.exprs.get(c).ty();
                        if self.std < kiln_lex::Std::Cxx11 {
                            // C++98 [expr.new]/6 wants an integral or
                            // enumeration type: clang
                            // `ext_array_size_conversion`.
                            let is_enum = self.ast.types.as_enum(conv_ty).is_some();
                            let msg = self
                                .diag(DiagId::sema_array_size_conversion, new_loc)
                                .arg(self.ty_arg(ety))
                                .arg(if is_enum { "1" } else { "0" })
                                .arg(self.ty_arg(conv_ty));
                            self.emit(msg);
                        }
                        e = c;
                        ety = conv_ty;
                        ok = true;
                    }
                    None => {}
                }
            }
            if !ok {
                let unscoped = if self.std >= kiln_lex::Std::Cxx11 { "0" } else { "1" };
                let msg = self
                    .diag(DiagId::sema_array_size_not_integral, new_loc)
                    .arg(unscoped)
                    .arg(self.ty_arg(ety));
                self.emit(msg);
                return None;
            }
        }
        let t = &self.ast.types;
        if t.is_pointer(ety) {
            let msg = self
                .diag(DiagId::sema_converting_pointer_to_int, at)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(size_t));
            self.emit(msg);
            return None;
        }
        let scoped = t.as_enum(ety).is_some_and(|en| self.is_scoped_enum(en));
        let class = t.as_record(ety).is_some();
        if scoped
            || self.is_nullptr_type(ety)
            || class && !conv::has_conversion_functions(self, ety)
        {
            let msg = self
                .diag(DiagId::sema_converting_to_incompatible, at)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(size_t));
            self.emit(msg);
            return None;
        }
        let c = match conv::implicit_convert(self, e, size_t, ConvCtx::Initialization) {
            Ok(c) => c,
            Err(err) if class && err.id == DiagId::sema_no_viable_conversion => {
                // C++14: clang `PerformImplicitConversion` (an
                // `AssignmentAction::Converting`) reports no usable
                // conversion function as an incompatible conversion.
                let msg = self
                    .diag(DiagId::sema_converting_to_incompatible, at)
                    .arg(self.ty_arg(ety))
                    .arg(self.ty_arg(size_t));
                self.emit(msg);
                return None;
            }
            Err(err) if class && err.id == DiagId::sema_conv_deleted_ctor => {
                // ... and a deleted one as a use of a deleted function.
                let mut msg = self.diag(DiagId::sema_use_deleted_function, at).arg("");
                // An implicit conversion: no written name (spec/diag.md §10.6).
                msg = msg.no_written_subject();
                for n in err.notes {
                    msg = msg.with_note(n);
                }
                self.emit(msg);
                return None;
            }
            Err(err) => {
                self.emit_conv_error(err, at);
                return None;
            }
        };
        let v = self.fold_int(c).and_then(|v| u64::try_from(v).ok());
        if let Some(n) = v
            && self.array_too_large(n, elem)
        {
            let msg = self.diag(DiagId::sema_array_too_large, at).arg(self.element_count_text(n));
            self.emit(msg);
            return None;
        }
        Some((c, v))
    }

    /// An element count as `array is too large` prints it: clang 22
    /// groups the digits with `'` separators (`18'446'744'073'709'551'615`),
    /// clang 19 does not.
    pub(crate) fn element_count_text(&self, n: impl std::fmt::Display) -> String {
        let s = n.to_string();
        if self.clang_compat < 22 {
            return s;
        }
        let (sign, digits) = s.strip_prefix('-').map_or(("", s.as_str()), |d| ("-", d));
        let mut out = String::from(sign);
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push('\'');
            }
            out.push(c);
        }
        out
    }

    /// clang's `ConstantArrayType::getNumAddressingBits` check: `n`
    /// elements of `elem` need more than 61 address bits (the 64-bit
    /// targets' maximum object size).
    pub(crate) fn array_too_large(&self, n: u64, elem: QualType) -> bool {
        const MAX_BITS: u32 = 61;
        let Some((size, _)) = self.query_type_size_align_ref(elem) else {
            return false;
        };
        if n == 0 || size == 0 {
            return false;
        }
        let bits = if size.is_power_of_two() {
            (64 - n.leading_zeros()) + size.trailing_zeros()
        } else {
            let total = u128::from(n) * u128::from(size);
            128 - total.leading_zeros()
        };
        bits > MAX_BITS
    }

    /// Whether the elements of (array) type `elem` are of a
    /// const-default-constructible class ([dcl.init.general]/7: a
    /// user-provided default constructor, or every member has a default
    /// member initializer or is itself const-default-constructible).
    fn const_default_constructible(&mut self, elem: QualType, at: Loc) -> bool {
        let Some(rec) = self.ast.types.as_record(self.base_element(elem)) else { return false };
        self.instantiate_for_init(rec, at);
        let Some(def) = self.ast.definition(rec) else { return false };
        conv::bases::complete_class(self, def)
            .is_some_and(|c| self.defn_bits(c).contains(DefinitionBits::CAN_CONST_DEFAULT_INIT))
    }

    /// Diagnoses the default-initialization of a const class object
    /// without a user-provided default constructor ([dcl.init.general]/8);
    /// true if one was reported (the node is built without an
    /// initializer).
    fn new_class_unsupported(
        &mut self,
        elem: QualType,
        array_form: bool,
        init: &NewInit,
        at: Loc,
    ) -> bool {
        let Some(rec) = self.ast.types.as_record(elem) else { return false };
        let Some(def) = self.ast.definition(rec) else { return false };
        let defn = self.ast.decls.record(def).map(|r| r.defn).unwrap_or_default();
        // `new_initializer` diagnoses the const array.
        if !matches!(init, NewInit::None)
            || array_form
            || !self.ast.types.effective_quals(elem).is_const()
            || defn.contains(DefinitionBits::CAN_CONST_DEFAULT_INIT)
        {
            return false;
        }
        let msg = self.diag(DiagId::sema_default_init_const_no_ctor, at).arg(self.ty_arg(elem));
        self.emit(msg);
        true
    }

    /// The default- or value-initialization of the class elements of a
    /// new-expression (or of a value-initialized array member) by their
    /// default constructor ([expr.new]/23, [dcl.init.general]/7, /9): a
    /// `CXXConstructExpr` of type `ty` (the element, or the array of
    /// them; `elem` may itself be an array). `None` when the element type is
    /// not a class, or a default-initialization needs no constructor call
    /// (a trivial default constructor). `Some(Err)` after an error.
    pub(crate) fn new_class_default(
        &mut self,
        elem: QualType,
        ty: QualType,
        value_init: bool,
        at: Loc,
    ) -> Option<Result<ExprId, ()>> {
        // `new K[n][3]`: the elements of the inner arrays are constructed
        // too (clang's `CXXConstructExpr` of type `K[n][3]`).
        let rec = self.ast.types.as_record(self.base_element(elem))?;
        self.instantiate_for_init(rec, at);
        let class = self.ast.definition(rec)?;
        let class = conv::bases::complete_class(self, class)?;
        let defn = self.ast.decls.record(class).map(|r| r.defn).unwrap_or_default();
        // The constructor is always selected, so a deleted, ambiguous or
        // inaccessible one is diagnosed even when the class also has a
        // trivial eligible default constructor ([special]/6: triviality is
        // per eligible member, not "the" constructor; WP-1109).
        let sel = self.select_special(class, SpecialKind::DefaultCtor, Quals::NONE, Quals::NONE);
        let trivial = defn.contains(DefinitionBits::TRIVIAL_DEFAULT_CTOR)
            && matches!(sel, Selected::Found(m) if self.fn_spec(m).is_trivial());
        let call = CtorCall { value_init, ..CtorCall::new(&[]) };
        let sites = DiagSites { access: at, deleted: at, deleted_as: DeletedAs::Call };
        let e = self.use_ctor(
            sel,
            ty,
            class,
            SpecialKind::DefaultCtor,
            call,
            at,
            InitEntity::Var,
            sites,
        );
        if trivial {
            // The selected constructor is trivial: default-initialization
            // does nothing; value-initialization zero-initializes
            // ([dcl.init.general]/9.1.2).
            return match e {
                Some(_) => value_init.then(|| Ok(self.builder().implicit_value_init(ty))),
                None => Some(Err(())),
            };
        }
        Some(e.ok_or(()))
    }

    /// The default arguments of allocation function `f`'s parameters from
    /// index `from` on, for a new-expression at `loc` that passes fewer
    /// arguments (instantiated now if `f` is a member of a class template
    /// specialization, [temp.inst]/12). `None` once one failed (diagnosed).
    fn new_default_args(&mut self, f: DeclId, from: usize, loc: Loc) -> Option<Vec<ExprId>> {
        let pdecls: Vec<DeclId> = self
            .ast
            .decls
            .function(f)
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        for &p in pdecls.iter().skip(from) {
            if self.inst.lazy_defaults.contains_key(&p) && !self.instantiate_lazy_default(f, p, loc)
            {
                return None;
            }
            let e = self.ast.decls.param(p).and_then(|x| x.default_arg)?;
            let x = *self.ast.exprs.get(e);
            let used = self.ctx;
            let arg = self.builder().default_arg(p, used, x.ty(), x.value_category(), Loc::INVALID);
            self.note_default_arg_use(arg, p, loc);
            self.note_default_use(arg, p, loc);
            out.push(arg);
        }
        Some(out)
    }

    /// The allocation function among the non-template `cands` for
    /// `place` arguments, and whether it takes the alignment
    /// ([expr.new]/19: first with the alignment argument when the type is
    /// over-aligned, then without). The placement arguments are the
    /// arguments of an ordinary overload resolution ([expr.new]/20,
    /// [over.match.best]): a null pointer constant converts to `void *`
    /// ([conv.ptr]/1), and a tie of two conversions is ambiguous (`Err`
    /// with the candidate notes). Without placement arguments, or with a
    /// candidate every placement argument matches exactly (`new (p) T`
    /// with `void *p`, `new (std::nothrow) T`), the selection takes the
    /// exact-match fast path and builds no overload set.
    pub(crate) fn find_operator_new(
        &mut self,
        cands: &[DeclId],
        place: &[ExprId],
        pass_align: bool,
        loc: Loc,
    ) -> Result<Option<(DeclId, bool)>, Vec<kiln_diag::Diag>> {
        // A braced-init-list argument has no type to match exactly.
        let braced = place.iter().any(|&a| self.is_braced_arg(a));
        let exact = if braced {
            ExactNew::NeedOverload
        } else {
            self.find_operator_new_exact(cands, place, pass_align)
        };
        match exact {
            ExactNew::One(f, with_align) => Ok(Some((f, with_align))),
            ExactNew::None => Ok(None),
            ExactNew::NeedOverload if cands.is_empty() => Ok(None),
            ExactNew::NeedOverload => {
                self.find_operator_new_template(cands, place, pass_align, (None, loc), &mut None)
            }
        }
    }

    /// [`Sema::find_operator_new`]'s fast path: without placement
    /// arguments, the unique candidate whose leading parameters are `size_t`
    /// (and `std::align_val_t`); with them, only a unique candidate every
    /// placement argument matches exactly in the first alignment form
    /// tried. Ties or constrained candidates fall through to full overload
    /// resolution ([expr.new]/19-20, [over.match.best]).
    fn find_operator_new_exact(
        &mut self,
        cands: &[DeclId],
        place: &[ExprId],
        pass_align: bool,
    ) -> ExactNew {
        if cands.iter().any(|&f| !self.associated_constraints(f).is_empty()) {
            return ExactNew::NeedOverload;
        }
        let size_t = self.size_type();
        let al = self.global_ops.align_val_t.unwrap_or(size_t);
        let tries: &[bool] = if pass_align { &[true, false] } else { &[false] };
        for &with_align in tries {
            let mut lead = vec![size_t];
            if with_align {
                lead.push(al);
            }
            let mut best: Option<DeclId> = None;
            for &f in cands {
                let Some((ps, variadic)) = self.fn_params(f) else { continue };
                // Parameters past the arguments need default arguments
                // ([expr.new]/19: an ordinary function call, so
                // [dcl.fct.default] applies; LLVM's YAML `Node::operator
                // new(size_t, BumpPtrAllocator &, size_t Alignment = 16)`).
                let n = lead.len() + place.len();
                if (ps.len() > n && self.fn_min_args(f) > n) || (ps.len() < n && !variadic) {
                    continue;
                }
                if !ps.iter().zip(&lead).all(|(a, b)| self.ast.types.same_type(*a, *b)) {
                    continue;
                }
                let mut exact = 0;
                let mut ok = true;
                for (i, &a) in place.iter().enumerate() {
                    if let Some(&p) = ps.get(lead.len() + i) {
                        match self.placement_arg_match(a, p) {
                            Some(true) => exact += 1,
                            Some(false) => {}
                            None => ok = false,
                        }
                    }
                }
                if ok && exact == place.len() {
                    if let Some(prev) = best {
                        if self.ast.first(prev) != self.ast.first(f) {
                            return ExactNew::NeedOverload;
                        }
                    } else {
                        best = Some(f);
                    }
                }
            }
            if let Some(f) = best {
                return ExactNew::One(f, with_align);
            }
            if !place.is_empty() {
                // A placement argument that converts: overload resolution
                // ranks the candidates, in every alignment form.
                return ExactNew::NeedOverload;
            }
        }
        ExactNew::None
    }

    /// The allocation function among `tmpls` (functions and function
    /// templates, class-scope or global) called with `place`
    /// ([expr.new]/19-20, [temp.over]): overload resolution with a
    /// `size_t` prvalue, then a `std::align_val_t` one when `pass_align`
    /// (first with it, then without), then the placement arguments. Used
    /// when the lookup found a function template; a template's deduced
    /// specialization is instantiated on use.
    pub(crate) fn find_operator_new_template(
        &mut self,
        tmpls: &[DeclId],
        place: &[ExprId],
        pass_align: bool,
        (ti, loc): (Option<QualType>, Loc),
        notes: &mut Option<Vec<kiln_diag::Diag>>,
    ) -> Result<Option<(DeclId, bool)>, Vec<kiln_diag::Diag>> {
        use crate::overload::{ArgInfo, CandidateKind, IcsOptions, OvlOutcome, SetKind};
        use kiln_ast::expr::ValueCategory;
        if tmpls.is_empty() {
            return Ok(None);
        }
        let size_t = self.size_type();
        let al = self.global_ops.align_val_t;
        // A type-aware allocation is always tried with the alignment
        // first (P2719, clang `resolveAllocationOverload`).
        let pass_align = pass_align || ti.is_some();
        let tries: &[bool] = if pass_align && al.is_some() { &[true, false] } else { &[false] };
        for &with_align in tries {
            let mut set = self.begin_set(SetKind::Normal, loc);
            if let Some(ti) = ti {
                set.args.push(ArgInfo::of_type(ti, ValueCategory::PRValue));
            }
            set.args.push(ArgInfo::of_type(size_t, ValueCategory::PRValue));
            if with_align && let Some(al) = al {
                set.args.push(ArgInfo::of_type(al, ValueCategory::PRValue));
            }
            // A braced-init-list argument ([over.ics.list]) as a call's.
            let braced: Vec<Option<InitList>> = place
                .iter()
                .map(|&a| self.braced_args.iter().find(|(x, _)| *x == a).map(|(_, l)| l.clone()))
                .collect();
            let mark = self.push_call_args(&mut set, place, &braced);
            // Class members go through the member adder; a namespace-scope
            // function or function template is added directly, each
            // function once over its redeclarations.
            let (members, globals): (Vec<DeclId>, Vec<DeclId>) = tmpls.iter().partition(|&&d| {
                self.ast.decls.get(d).ctx().is_some_and(|c| self.kind_of(c) == DeclKind::CXXRecord)
            });
            self.add_found_candidates(
                &mut set,
                &members,
                CandidateKind::Function,
                IcsOptions::NONE,
                false,
            );
            let mut seen: Vec<DeclId> = Vec::new();
            for d in globals {
                if self.ast.decls.get(d).has(DeclFlags::INVALID) {
                    continue;
                }
                let first = self.ast.first(d);
                if seen.contains(&first) {
                    continue;
                }
                seen.push(first);
                if self.kind_of(d) == DeclKind::FunctionTemplate {
                    let (k, o) = (CandidateKind::Function, IcsOptions::NONE);
                    self.add_template_candidate(&mut set, d, d, None, k, o, loc);
                } else {
                    self.add_candidate(&mut set, d, d, CandidateKind::Function, IcsOptions::NONE);
                }
            }
            let out = self.resolve_set(&mut set);
            let f = match out {
                OvlOutcome::Success(b) => Some(set.cand(b).func()),
                OvlOutcome::Deleted(b) => {
                    *notes = Some(self.ovl_notes(&set, false));
                    Some(set.cand(b).func())
                }
                OvlOutcome::NoViable => {
                    *notes = Some(self.ovl_notes(&set, false));
                    None
                }
                OvlOutcome::Ambiguous => {
                    // An ambiguity is an error at once: clang
                    // `resolveAllocationOverload` retries without the
                    // alignment only when nothing is viable.
                    let amb = self.ovl_notes(&set, true);
                    self.end_set(set);
                    self.ovl.lists.truncate(mark);
                    return Err(amb);
                }
            };
            self.end_set(set);
            self.ovl.lists.truncate(mark);
            if let Some(f) = f {
                return Ok(Some((f, with_align)));
            }
        }
        Ok(None)
    }

    /// clang's candidate notes for a failed `operator new` lookup: the
    /// candidates with a bad argument conversion first, then those with
    /// the wrong number of parameters, closest arity first (an
    /// approximation of `CompareOverloadCandidatesForDisplay`).
    fn operator_new_candidate_notes(
        &mut self,
        mut msg: kiln_diag::Diag,
        cands: &[DeclId],
        place: &[ExprId],
    ) -> kiln_diag::Diag {
        let have = 1 + place.len();
        let size_t = self.size_type();
        // (implicit, the location of a candidate rejected for a braced
        // argument, its location, the detail): clang sorts those by
        // position (`CompareOverloadCandidatesForDisplay`).
        let mut bad: Vec<(bool, Option<Loc>, Loc, String)> = Vec::new();
        let mut arity: Vec<(usize, bool, Loc, String)> = Vec::new();
        for &f in cands {
            let Some((ps, variadic)) = self.fn_params(f) else { continue };
            let implicit = self.ast.decls.get(f).flags().contains(DeclFlags::IMPLICIT);
            let fl = if implicit { Loc::INVALID } else { self.ast.decls.get(f).loc() };
            let n = ps.len();
            let min = self.fn_min_args(f).min(n);
            if have < min || (have > n && !variadic) {
                let detail = self.arity_detail(f, n, min, have, variadic);
                arity.push((if have < min { min - have } else { have - n }, implicit, fl, detail));
                continue;
            }
            let args: Vec<(QualType, Option<ExprId>)> = std::iter::once((size_t, None))
                .chain(place.iter().map(|&a| (self.ast.exprs.get(a).ty(), Some(a))))
                .collect();
            for (i, (&(aty, a), &p)) in args.iter().zip(&ps).enumerate() {
                let list = a.and_then(|a| {
                    self.braced_args.iter().find(|(x, _)| *x == a).map(|(_, l)| l.clone())
                });
                if let Some(l) = list {
                    let to =
                        if self.ast.types.is_reference(p) { p } else { conv::strip_cv(self, p) };
                    let ics = self.list_arg_ics(to, &l);
                    if ics.is_bad() {
                        let detail = self.bad_conversion_detail(&ics, Some(i), None);
                        bad.push((implicit, Some(fl), fl, detail));
                        break;
                    }
                    continue;
                }
                let ok = match a {
                    Some(a) => self.placement_arg_match(a, p).is_some(),
                    None => self.ast.types.same_type(aty, p),
                };
                if ok {
                    continue;
                }
                let mut detail = format!(
                    "no known conversion from {} to {} for {} argument",
                    self.ty_arg(aty),
                    self.ty_arg(p),
                    crate::expr::ordinal(i + 1)
                );
                let t = &self.ast.types;
                if t.is_pointer(aty)
                    && t.pointee(aty).is_some_and(|x| {
                        t.same_unqualified(x, p) || t.is_arithmetic(x) && t.is_arithmetic(p)
                    })
                {
                    detail.push_str("; dereference the argument with *");
                } else if t.is_pointer(p)
                    && t.pointee(p).is_some_and(|x| t.same_unqualified(x, aty))
                {
                    detail.push_str("; take the address of the argument with &");
                }
                bad.push((implicit, None, fl, detail));
                break;
            }
        }
        let sm = self.diags.sm();
        bad.sort_by(|a, b| match (a.1, b.1) {
            (Some(x), Some(y)) if a.0 == b.0 => {
                if crate::implicit_fallthrough::before_in_tu(sm, x, y) {
                    std::cmp::Ordering::Less
                } else if crate::implicit_fallthrough::before_in_tu(sm, y, x) {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            }
            _ => (a.0, a.1.is_some()).cmp(&(b.0, b.1.is_some())),
        });
        arity.sort_by_key(|a| (a.0, !a.1));
        let notes: Vec<(Loc, String)> = bad
            .into_iter()
            .map(|(_, _, l, d)| (l, d))
            .chain(arity.into_iter().map(|(_, _, l, d)| (l, d)))
            .collect();
        for (l, d) in notes {
            let note = self.diag(DiagId::note_ovl_candidate_not_viable, l).arg(d);
            msg = msg.with_note(note);
        }
        msg
    }

    /// An approximation of overload resolution's viability check for a
    /// placement argument `a` against parameter type `p`: `Some(true)` for
    /// an exact match, `Some(false)` for a standard conversion, `None`
    /// when not viable.
    pub(crate) fn placement_arg_match(&self, a: ExprId, p: QualType) -> Option<bool> {
        let t = &self.ast.types;
        let a_ty = self.ast.exprs.get(a).ty();
        let at = conv::strip_cv(self, a_ty);
        let referee = t.is_reference(p).then(|| t.pointee(p)).flatten();
        let p = conv::strip_cv(self, referee.unwrap_or(p));
        if t.same_type(at, p) {
            return Some(true);
        }
        let record = |q: QualType| t.as_record(t.canonical(q).without_quals());
        // [dcl.init.ref]/5: a reference to a base class binds to an object
        // of a class derived from it (a placement `operator new(size_t,
        // Allocator&)` called with an allocator derived from `Allocator`).
        if let Some(r) = referee
            && let (Some(d), Some(b)) = (record(at), record(p))
            && self.ast.first(d) != self.ast.first(b)
            && conv::is_derived_from(self, d, b)
        {
            let (aq, rq) = (t.effective_quals(a_ty), t.effective_quals(r));
            return (aq.is_const() <= rq.is_const() && aq.is_volatile() <= rq.is_volatile())
                .then_some(false);
        }
        let arith = |q: QualType| {
            t.is_arithmetic(q) || t.as_enum(q).is_some_and(|en| !self.is_scoped_enum(en))
        };
        if arith(at) && t.is_arithmetic(p) {
            return Some(false);
        }
        if let Some(pp) = t.pointee(p).filter(|_| t.is_pointer(p)) {
            if self.is_nullptr_type(at) {
                return Some(false);
            }
            let src = if t.is_array(at) {
                t.element(at)
            } else if t.is_pointer(at) {
                t.pointee(at)
            } else {
                None
            }?;
            if t.is_void(pp) && !t.is_function(src) {
                let sq = t.effective_quals(src);
                let pq = t.effective_quals(pp);
                return (sq.is_const() <= pq.is_const() && sq.is_volatile() <= pq.is_volatile())
                    .then_some(false);
            }
            // [conv.ptr]/3: a pointer to a derived class converts to a
            // pointer to its base (clang's `Decl::operator new(size_t,
            // const ASTContext &, DeclContext *)` called with an
            // `ObjCContainerDecl *`).
            if let (Some(d), Some(b)) = (record(src), record(pp))
                && self.ast.first(d) != self.ast.first(b)
                && conv::is_derived_from(self, d, b)
            {
                let sq = t.effective_quals(src);
                let pq = t.effective_quals(pp);
                return (sq.is_const() <= pq.is_const() && sq.is_volatile() <= pq.is_volatile())
                    .then_some(false);
            }
            return t.same_unqualified(src, pp).then_some(t.is_array(at));
        }
        None
    }

    /// The lookup for the deallocation function that cleans up a
    /// new-expression ([expr.new]/28), with clang's type-aware rules.
    fn cleanup_delete_lookup(
        &mut self,
        elem: QualType,
        op: OverloadedOperator,
        global: bool,
        (op_new, ti): (DeclId, Option<QualType>),
        (loc, new_loc): (Loc, Loc),
    ) -> Result<AllocFns, ()> {
        let mut found = self.alloc_fns(elem, op, global, loc);
        if self.global_ops.seen_type_aware {
            let new_typed = self.is_type_aware_alloc_fn(op_new);
            // A destroying operator delete cannot clean up an object that
            // was never constructed: clang drops them, and an empty
            // class-scope result falls back to the global functions.
            found.fns.retain(|&f| !self.ast.is_destroying_operator_delete(f));
            let new_in_class = self.redecl_record(op_new).is_some();
            if found.in_class && found.fns.is_empty() && found.templates.is_empty() {
                if new_typed && new_in_class {
                    self.missing_type_aware_cleanup(op_new, op, false, new_loc);
                    return Err(());
                }
                found = self.alloc_fns(elem, op, true, loc);
            } else if !found.in_class && new_typed && new_in_class {
                self.missing_type_aware_cleanup(op_new, op, false, new_loc);
                return Err(());
            }
            // The global lookup keeps the type-aware functions only when
            // the allocation could have been type-aware (clang
            // `DeallocLookupMode::OptionallyTyped`).
            if !found.in_class && ti.is_none() {
                found.fns.retain(|&f| !self.is_type_aware_alloc_fn(f));
                found.templates.retain(|&f| !self.is_type_aware_alloc_fn(f));
            }
        }
        Ok(found)
    }

    /// The usual deallocation function that cleans up a non-placement
    /// new-expression whose initialization throws ([expr.new]/28).
    fn usual_cleanup_delete(
        &mut self,
        found: &AllocFns,
        elem: QualType,
        typed: bool,
        pass_align: bool,
        loc: Loc,
    ) -> Vec<DeclId> {
        let typed_mode = self.global_ops.seen_type_aware;
        if typed_mode {
            // [expr.new]/28: the usual deallocation function, sized
            // when found in the global scope (clang `FindAllocationFunctions`).
            let all: Vec<DeclId> = found.fns.iter().chain(&found.templates).copied().collect();
            // clang `hasNewExtendedAlignment(AllocElemType)`: a typed
            // `operator new` always takes the alignment, which does
            // not make the cleanup aligned.
            let over = self.over_aligned(elem);
            let want = DeallocWant {
                ty: elem,
                typed,
                aligned: over,
                // clang `sizedDeallocationModeFromBool(FoundGlobalDelete)`:
                // not gated on `-fsized-deallocation`.
                sized: !found.in_class,
            };
            self.resolve_usual_dealloc(&all, want, false, loc).iter().map(|u| u.f).collect()
        } else {
            let want_size = !found.in_class && self.sized_deallocation;
            self.usual_delete_all(&found.fns, pass_align, want_size, false)
                .into_iter()
                .map(|u| u.0)
                .collect()
        }
    }

    /// The deallocation function matching an allocation function with
    /// parameter types `new_params` ([expr.new]/28), looked up like the
    /// allocation function (in the class of `elem` first unless
    /// `global`): for a placement allocation function, the one with the
    /// same additional parameters; otherwise the usual deallocation
    /// function.
    #[allow(
        clippy::too_many_arguments,
        clippy::fn_params_excessive_bools,
        clippy::too_many_lines,
        reason = "the new-expression's forms, as clang's FindAllocationFunctions"
    )]
    fn matching_operator_delete(
        &mut self,
        elem: QualType,
        global: bool,
        array: bool,
        placement: bool,
        placement_args: bool,
        new_params: &[QualType],
        pass_align: bool,
        (op_new, ti): (DeclId, Option<QualType>),
        (loc, new_loc): (Loc, Loc),
    ) -> Result<Option<MatchedDelete>, ()> {
        let op = if array { OverloadedOperator::ArrayDelete } else { OverloadedOperator::Delete };
        let found = self.cleanup_delete_lookup(elem, op, global, (op_new, ti), (loc, new_loc))?;
        let new_typed = self.is_type_aware_alloc_fn(op_new);
        let naming = found.naming;
        let selected: Vec<DeclId> = if placement {
            let vp = self.ast.types.pointer_to(QualType::VOID);
            // P2719: a type-aware placement allocation function is
            // matched by `operator delete(std::type_identity<T>, void*,
            // std::size_t, std::align_val_t, P...)`.
            let mut params = Vec::new();
            if new_typed && let Some(&t) = new_params.first() {
                params.push(ti.unwrap_or(t));
            }
            params.push(vp);
            params.extend(new_params.iter().skip(1));
            let matches = |s: &Self, f: DeclId| {
                s.fn_params(f).is_some_and(|(ps, variadic)| {
                    !variadic
                        && ps.len() == params.len()
                        && ps.iter().zip(&params).all(|(a, b)| s.ast.types.same_type(*a, *b))
                })
            };
            // [expr.new]/28 as clarified by P3769R1 (a DR): each function
            // template is replaced by the specialization deduced against the
            // expected type `void(void*, P2, ..., Pn)` (the allocation
            // function's parameters after the first; WP-713), the candidates
            // whose parameter-type-list differs are dropped, then those whose
            // constraints are not satisfied; the one remaining is selected,
            // and with several none is (clang `FindAllocationFunctions`).
            // Each candidate with the declaration it was found as, for
            // clang's lookup (declaration) order in the notes.
            let mut selected: Vec<(DeclId, DeclId)> = Vec::new();
            for &f in &found.fns {
                if !self.ast.decls.get(f).has(DeclFlags::INVALID)
                    && matches(self, f)
                    && !selected.iter().any(|s| self.ast.first(s.1) == self.ast.first(f))
                {
                    selected.push((f, f));
                }
            }
            if !found.templates.is_empty() {
                let info = FuncInfo::default();
                let expected =
                    self.ast.types.function(QualType::VOID, &params, info, ExcSpec::None);
                let collecting = self.push_attempt_collector();
                // Defensive against raw `lookup_local(tu, name)` duplicates
                // from `global_op_lookup`: class lookup (`lookup_in_class_dn`)
                // already deduplicates by `Ast::first` in `filter_lookup_with_scope`
                // and `class_hit`, and `AstBuilder::template_decl` replaces prior
                // global entries in place while skipping `FriendKind::Declared`.
                // Distinct primary templates (`first`) always deduce specializations
                // in distinct redeclaration groups, disjoint from non-template
                // `found.fns`, so `selected` needs no second dedup pass here.
                let mut seen_tmpls: Vec<DeclId> = Vec::new();
                for &ft in &found.templates {
                    if self.ast.decls.get(ft).has(DeclFlags::INVALID) {
                        continue;
                    }
                    let first = self.ast.first(ft);
                    if seen_tmpls.contains(&first) {
                        continue;
                    }
                    seen_tmpls.push(first);
                    if let Ok(f) = self.deduce_decl(ft, None, expected, loc)
                        && matches(self, f)
                    {
                        selected.push((ft, f));
                    }
                }
                let attempts = if collecting {
                    self.pop_attempt_collector()
                } else {
                    crate::written_keys::AttemptBuf::new()
                };
                self.propagate_selection_attempts(attempts);
                selected.sort_by_key(|s| s.0);
            }
            if selected.len() > 1 {
                selected.retain(|&(_, f)| {
                    self.check_function_constraints(f, loc).is_none_or(|sat| self.sat_ok(sat))
                });
            }
            if selected.is_empty() && new_typed {
                if self.exceptions {
                    self.missing_type_aware_cleanup(op_new, op, true, new_loc);
                    return Err(());
                }
                return Ok(None);
            }
            selected.into_iter().map(|s| s.1).collect()
        } else {
            self.usual_cleanup_delete(&found, elem, ti.is_some(), pass_align, loc)
        };
        match selected[..] {
            [f] => {
                let del_typed = self.is_type_aware_alloc_fn(f);
                if self.exceptions && (new_typed || del_typed) {
                    let (nc, dc) = (self.redecl_ctx(op_new), self.redecl_ctx(f));
                    if new_typed != del_typed || nc != dc {
                        self.mismatched_type_aware_cleanup(op_new, f, placement, new_loc);
                    }
                }
                if self.exceptions && placement_args && !new_typed {
                    self.placement_selects_sized_delete(f, &found.fns, found.in_class, new_loc);
                }
                Ok(Some((f, naming.map(|n| (n, found.found_decl(f))))))
            }
            [] => Ok(None),
            _ => {
                // No deallocation function is called; clang warns.
                if self.exceptions {
                    let name = format!("operator {}", op.spelling());
                    let mut msg = self
                        .diag(DiagId::sema_ambiguous_suitable_delete, new_loc)
                        .arg(format!("'{name}'"))
                        .arg(self.ty_arg(elem));
                    for &f in &selected {
                        let note = self
                            .diag(DiagId::note_member_declared_named, self.ast.decls.get(f).loc())
                            .arg(name.clone());
                        msg = msg.with_note(note);
                    }
                    self.emit(msg);
                }
                Ok(None)
            }
        }
    }

    /// The usual deallocation function of a delete-expression or a
    /// deleting destructor once a type-aware one is declared (P2719,
    /// [expr.delete]/10, [basic.stc.dynamic.deallocation], [over.match.best],
    /// [temp.func.order]; clang `FindDeallocationFunction` and
    /// `FindUsualDeallocationFunction`): type-aware ones for `std::
    /// type_identity<ty>` are preferred; finding several equally good ones in
    /// either class or global scope is ambiguous (ill-formed), and finding
    /// none in class scope is an error. Returns the function and whether it
    /// takes the size.
    pub(crate) fn typed_usual_delete(
        &mut self,
        found: &AllocFns,
        ty: QualType,
        aligned: bool,
        sized: bool,
        destroying: bool,
        (loc, diagnose): (Loc, bool),
    ) -> Result<Option<(DeclId, bool)>, ()> {
        let all: Vec<DeclId> = found.fns.iter().chain(&found.templates).copied().collect();
        let want = DeallocWant {
            ty,
            typed: true,
            aligned,
            sized: !found.in_class && sized && self.sized_deallocation,
        };
        let best = self.resolve_usual_dealloc(&all, want, destroying, loc);
        // The selected function's `std::type_identity<T>` must be complete
        // (clang `CheckDeleteOperator`, at the expression's start); if
        // not, the expression is invalid.
        if let [u] = best[..]
            && let Some(p0) = self.fn_params(u.f).and_then(|(ps, _)| ps.first().copied())
        {
            let complete = if diagnose {
                self.require_complete(p0, loc)
            } else {
                self.require_complete_silent(p0, loc)
            };
            if !complete {
                return Err(());
            }
        }
        match best[..] {
            [u] => Ok(Some((u.f, u.sized))),
            [] if !found.in_class => Ok(None),
            _ if !diagnose => Err(()),
            [] => {
                if !all.iter().any(|&f| {
                    self.kind_of(f) != DeclKind::FunctionTemplate
                        && self.ast.decls.get(f).has(DeclFlags::INVALID)
                }) {
                    let op = self
                        .ast
                        .decls
                        .get(all[0])
                        .name()
                        .as_operator()
                        .unwrap_or(OverloadedOperator::Delete);
                    let class = self.tag_type(found.naming.unwrap_or(self.ast.tu));
                    let elem = self.ast.types.unqualified(class);
                    let fns: Vec<DeclId> =
                        all.iter().map(|&f| self.templated_function(f).unwrap_or(f)).collect();
                    self.no_suitable_delete(op, elem, &fns, loc);
                }
                Err(())
            }
            _ => {
                if !found.ambiguous {
                    let tied: Vec<(DeclId, DeclId)> = best.iter().map(|u| (u.found, u.f)).collect();
                    self.diagnose_ambiguous_usual_delete(found, &tied, loc);
                }
                Err(())
            }
        }
    }

    /// The untyped usual deallocation function of a delete-expression or a
    /// deleting destructor ([expr.delete]/10, [basic.stc.dynamic.deallocation]):
    /// returns `Err(())` and diagnoses ambiguity when several equally preferred
    /// candidates tie rather than picking the first declared one.
    pub(crate) fn untyped_usual_delete(
        &mut self,
        found: &AllocFns,
        aligned: bool,
        sized: bool,
        destroying: bool,
        (loc, diagnose): (Loc, bool),
    ) -> Result<Option<(DeclId, bool)>, ()> {
        // `-fno-sized-deallocation`: a global sized function is never
        // preferred, even when declared (clang 19).
        let want_size = !found.in_class && sized && self.sized_deallocation;
        let best = self.usual_delete_all(&found.fns, aligned, want_size, destroying);
        match best[..] {
            [u] => Ok(Some(u)),
            [] => Ok(None),
            _ => {
                if diagnose && !found.ambiguous {
                    let tied: Vec<(DeclId, DeclId)> = best.iter().map(|&(f, _)| (f, f)).collect();
                    self.diagnose_ambiguous_usual_delete(found, &tied, loc);
                }
                Err(())
            }
        }
    }

    /// Diagnoses a tie between multiple equally suitable usual deallocation
    /// functions (`[expr.delete]/10`, `[dcl.fct.def.coroutine]/12`,
    /// `[over.match.best]`, `[temp.func.order]`), in either class scope
    /// (`in 'S'`) or the global namespace (`in the global namespace`).
    pub(crate) fn diagnose_ambiguous_usual_delete(
        &mut self,
        found: &AllocFns,
        tied: &[(DeclId, DeclId)],
        loc: Loc,
    ) {
        let op = self
            .ast
            .decls
            .get(tied[0].1)
            .name()
            .as_operator()
            .unwrap_or(OverloadedOperator::Delete);
        let name = format!("operator {}", op.spelling());
        let scope = if found.in_class {
            let class = self.tag_type(found.naming.unwrap_or(self.ast.tu));
            self.ty_arg(class)
        } else {
            self.decl_ctx_arg(self.ast.tu)
        };
        let mut msg = self
            .diag(DiagId::sema_ambiguous_suitable_delete_member, loc)
            .arg(format!("'{name}'"))
            .arg(scope);
        for &(orig, f) in tied {
            let note = if found.in_class {
                let at = self.templated_function(orig).unwrap_or(f);
                self.diag(DiagId::note_member_declared_named, self.ast.decls.get(at).loc())
                    .arg(name.clone())
            } else {
                self.type_aware_operator_note(orig)
            };
            msg = msg.with_note(note);
        }
        self.emit(msg);
    }

    /// The class `f` is a member of, if any (its redeclaration context).
    fn redecl_record(&self, f: DeclId) -> Option<DeclId> {
        let c = self.redecl_ctx(f);
        (self.kind_of(c) == DeclKind::CXXRecord).then_some(c)
    }

    /// The scope `f` is declared in (clang `getRedeclContext`): its class
    /// or the translation unit.
    fn redecl_ctx(&self, f: DeclId) -> DeclId {
        let f = self.ast.spec_info(f).map_or(f, |(_, i)| i.template);
        let f = self.templated_function(f).unwrap_or(f);
        let mut c = self.ast.decls.get(f).ctx().unwrap_or(self.ast.tu);
        while matches!(self.kind_of(c), DeclKind::LinkageSpec | DeclKind::Export)
            || self.ast.decls.namespace(c).is_some_and(kiln_ast::decl::NamespaceData::is_inline)
        {
            c = self.ast.decls.get(c).ctx().unwrap_or(self.ast.tu);
        }
        self.ast.first(c)
    }

    /// `the global namespace`, `'S'` or `namespace 'N'`: a declaration
    /// context as clang prints a `DeclContext*` argument.
    fn decl_ctx_arg(&self, c: DeclId) -> String {
        if c == self.ast.first(self.ast.tu) || c == self.ast.tu {
            return "the global namespace".to_owned();
        }
        if self.kind_of(c) == DeclKind::Namespace {
            return format!("namespace {}", self.decl_arg(c));
        }
        let t = self.tag_type(c);
        self.scoped_ty_arg(t)
    }

    /// `type aware 'operator new' declared here in 'S'` (clang
    /// `note_type_aware_operator_declared`).
    pub(crate) fn type_aware_operator_note(&mut self, f: DeclId) -> kiln_diag::Diag {
        let typed = self.is_type_aware_alloc_fn(f);
        let name = self.ast.decls.get(f).name();
        let name = self.decl_name_str(name);
        let ctx = self.decl_ctx_arg(self.redecl_ctx(f));
        let at = self.ast.spec_info(f).map_or(f, |(_, i)| i.template);
        let at = self.templated_function(at).unwrap_or(at);
        self.diag(DiagId::note_type_aware_operator_declared, self.ast.decls.get(at).loc())
            .arg(usize::from(typed))
            .arg(name)
            .arg(ctx)
    }

    /// A type-aware `operator new` without a matching type-aware
    /// `operator delete` in its scope to clean up after a throwing
    /// initialization (P2719 [expr.new]/28, clang
    /// `err_mismatching_type_aware_cleanup_deallocator`).
    fn missing_type_aware_cleanup(
        &mut self,
        op_new: DeclId,
        del: OverloadedOperator,
        placement: bool,
        loc: Loc,
    ) {
        let name = self.ast.decls.get(op_new).name();
        let name = self.decl_name_str(name);
        let note = self.type_aware_operator_note(op_new);
        let m = self
            .diag(DiagId::sema_mismatching_type_aware_cleanup_deallocator, loc)
            .arg(name)
            .arg(usize::from(placement))
            .arg(format!("operator {}", del.spelling()))
            .with_note(note);
        self.emit(m);
    }

    /// The cleanup deallocation function of a new-expression differs
    /// from its allocation function in type-awareness or scope (P2719,
    /// clang `FindAllocationFunctions`).
    fn mismatched_type_aware_cleanup(
        &mut self,
        op_new: DeclId,
        op_delete: DeclId,
        placement: bool,
        loc: Loc,
    ) {
        let (aware, other) = if self.is_type_aware_alloc_fn(op_new) {
            (op_new, op_delete)
        } else {
            (op_delete, op_new)
        };
        let an = self.ast.decls.get(aware).name();
        let an = self.decl_name_str(an);
        let on = self.ast.decls.get(other).name();
        let on = self.decl_name_str(on);
        let n1 = self.type_aware_operator_note(op_new);
        let n2 = self.type_aware_operator_note(op_delete);
        let m = self
            .diag(DiagId::sema_mismatching_type_aware_cleanup_deallocator, loc)
            .arg(an)
            .arg(usize::from(placement))
            .arg(on)
            .with_note(n1)
            .with_note(n2);
        self.emit(m);
    }

    /// The type is over-aligned for `operator new` ([basic.align]/3).
    fn over_aligned(&self, ty: QualType) -> bool {
        self.aligned_allocation
            && self
                .query_type_size_align_ref(ty)
                .is_some_and(|(_, a)| a > self.abi.default_new_align)
    }

    /// [expr.new]/28: a placement new-expression whose matching
    /// deallocation function `f` is a usual one with a `std::size_t`
    /// parameter is ill-formed (C++14 sized deallocation). As in clang
    /// (core reflector, 2016-10-09), a class-scope `f` with a
    /// corresponding unsized usual one among `fns` is not really sized.
    fn placement_selects_sized_delete(
        &mut self,
        f: DeclId,
        fns: &[DeclId],
        in_class: bool,
        loc: Loc,
    ) {
        if self.std < kiln_lex::Std::Cxx14 || self.ast.spec_info(f).is_some() {
            return;
        }
        let Some((ps, _)) = self.fn_params(f) else { return };
        let aligned = ps.len() == 3;
        let want_size = !in_class && self.sized_deallocation;
        if !matches!(self.usual_delete_all(&[f], aligned, want_size, false).as_slice(), [(_, true)])
        {
            return;
        }
        if in_class
            && self.usual_delete_all(fns, aligned, false, false).into_iter().any(|(g, sized)| {
                !sized && self.fn_params(g).is_some_and(|(gs, _)| gs.len() + 1 == ps.len())
            })
        {
            return;
        }
        let msg = self.diag(DiagId::sema_placement_new_non_placement_delete, loc);
        let note = self
            .diag(DiagId::note_entity_declared_here, self.ast.decls.get(f).loc())
            .arg("'operator delete'");
        self.emit(msg.with_note(note));
    }

    /// Whether `( v )` of an array new of `elem` is one string literal
    /// that can initialize it (C++20).
    fn paren_string_literal(&self, elem: QualType, v: &[ExprId]) -> bool {
        v.len() == 1
            && self.std >= kiln_lex::Std::Cxx20
            && self
                .string_lit_of(v[0])
                .is_some_and(|s| self.string_init_compat(elem, s) == crate::init::StringInit::Ok)
    }

    /// `new char[N]("foo")` (C++20): the literal initializes the array;
    /// with `unbounded`, its length is the bound.
    fn new_paren_string_init(
        &mut self,
        t: QualType,
        v: Vec<ExprId>,
        l: Loc,
        r: Loc,
        at: Loc,
        unbounded: bool,
    ) -> Result<(Option<ExprId>, Option<u64>), ()> {
        let e = self.perform_init(t, Initializer::Paren(v, l, r), at, false);
        if self.is_err_expr(e) {
            return Err(());
        }
        let completed =
            if unbounded { self.ast.types.array_size(self.ast.exprs.get(e).ty()) } else { None };
        Ok((Some(e), completed))
    }

    /// Whether `init` holds an element the parser saw as invalid
    /// (`new int(S::nom, 2)`): clang's `ActOnInitializerError` leaves the
    /// initialization unperformed and undiagnosed (matches `perform_init`, WP-408).
    fn new_init_has_error(&self, init: &NewInit) -> bool {
        match init {
            NewInit::None => false,
            NewInit::Paren(v, ..) => v.iter().any(|&a| self.is_expr_error(a)),
            NewInit::List(l) => self.list_has_expr_error(l),
        }
    }

    /// Whether an element of type `elem` that the initializer of an array
    /// new-expression leaves out can be initialized: from `{}`
    /// ([dcl.init.aggr]/5), value-initialized for a parenthesized one
    /// (`paren`, [dcl.init.general]/16.5). Not for a class whose default
    /// constructor is missing, deleted, inaccessible or, for `{}`, explicit.
    fn can_init_omitted_element(&mut self, elem: QualType, paren: bool, at: Loc) -> bool {
        if self.ast.types.as_record(self.base_element(elem)).is_none() {
            return true;
        }
        let r = self.in_constraint_trial(at, |s| {
            let expr_mark = s.ast.exprs.len();
            s.discarding_pending_uses(|s| {
                s.enter_unevaluated();
                let e = s.without_marks(|s| {
                    if paren { s.paren_value_init(elem, at) } else { s.filler(elem, at) }
                });
                s.exit_unevaluated();
                s.drain_and_propagate_expr_attempts_since(expr_mark);
                !s.is_err_expr(e)
            })
        });
        matches!(r, Some((true, Ok(()))))
    }

    /// Marks what `u`, a use of `p`'s default argument or default member
    /// initializer, needs for the elements that the lists of its array
    /// new-expressions leave out, which [`Sema::omitted_element_init`] left
    /// unmarked (WP-6073): none for a list that has a value for each
    /// element at this use ([`Sema::const_int_at`]). Inside another default
    /// argument or default member initializer the uses of that one do it;
    /// here, as for `constants`, only constants need them.
    pub(crate) fn mark_omitted_elements(&mut self, u: ExprId, p: DeclId, constants: bool) {
        let Some(root) = self.default_use_root(u, p) else { return };
        let constants = constants || self.leaves_marks_to_use();
        let outermost = constants || !self.in_default_init();
        let place = self.ast.exprs.source_loc_values(u).map(|_| (u, outermost));
        let unevaluated = std::mem::replace(&mut self.unevaluated, 0);
        if constants {
            self.for_constants(|s| {
                s.mark_omitted_in(root, false, Some(p), place, OmittedMarks::Constants);
            });
        } else {
            // The use is no part of an initializer whose uses are deferred.
            // Otherwise what it marks would wait for a use that the
            // statement expression does not pass on.
            let saved = self.inst.default_arg_uses.take();
            self.mark_omitted_in(root, false, Some(p), place, OmittedMarks::UseOf(p));
            self.inst.default_arg_uses = saved;
        }
        self.unevaluated = unevaluated;
    }

    /// Defines what the elements that `list` leaves out need where it is
    /// written, in a default argument or default member initializer, as far
    /// as a constant expression in it can evaluate it. As in clang
    /// (`MarkFunctionReferenced`) a constexpr function is defined at once.
    fn define_omitted_for_constants(&mut self, list: ExprId) {
        let ex = &self.ast.exprs;
        let filler = match ex.get(list).kind() {
            ExprKind::CXXParenListInitExpr => ex.paren_list_filler(list),
            ExprKind::InitListExpr => ex.init_list(list).array_filler,
            _ => None,
        };
        if let Some(filler) = filler.filter(|_| self.leaves_marks_to_use()) {
            self.for_constants(|s| {
                s.mark_omitted_in(filler, true, None, None, OmittedMarks::Constants);
            });
        }
    }

    /// Runs `mark`, dropping the uses it defers: only what is defined at
    /// once stays.
    fn for_constants(&mut self, mark: impl FnOnce(&mut Self)) {
        let saved = self.begin_default_arg_uses();
        mark(self);
        self.inst.default_arg_uses = saved;
    }

    /// Marks what the elements need that array new-expressions in `e`
    /// leave out at the use `place` of the initializer, of all lists if it
    /// is not known, and what `e` itself uses if `marked`. The flag beside
    /// the use is unset for one in a statement expression of another
    /// initializer.
    fn mark_omitted_in(
        &mut self,
        e: ExprId,
        marked: bool,
        owner: Option<DeclId>,
        place: Option<(ExprId, bool)>,
        marks: OmittedMarks,
    ) {
        let mut seen = Vec::new();
        // With each expression whether what it uses is to be marked, the
        // parameter or field it is the initializer of, and the use.
        let mut stack = vec![(e, marked, owner, place)];
        let mut kids = Vec::new();
        let evaluation = matches!(marks, OmittedMarks::Evaluation);
        // What `e` itself holds is not in a nested initializer.
        let direct = owner;
        while let Some((x, mark, owner, place)) = stack.pop() {
            let k = self.ast.exprs.get(x).kind();
            let nested = match k {
                // Unevaluated operands ([expr.context]/1).
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr => continue,
                ExprKind::CXXTypeidExpr if !self.ast.exprs.typeid_potentially_evaluated(x) => {
                    continue;
                }
                ExprKind::CXXDefaultArgExpr => Some(self.ast.exprs.default_arg_param(x)),
                ExprKind::CXXDefaultInitExpr => Some(self.ast.exprs.default_init_field(x)),
                _ => None,
            };
            if let Some(d) = nested {
                if mark && matches!(marks, OmittedMarks::UseOf(_)) {
                    self.replay_default_arg_uses(d);
                }
                // An evaluation takes the place of each outermost use.
                let place = match place {
                    None if evaluation => self.ast.exprs.source_loc_values(x).map(|_| (x, true)),
                    p => p,
                };
                let at = place.filter(|_| evaluation).map(|(u, _)| u);
                if self.holds_located_array_new(d) && !seen.contains(&(d, at)) {
                    seen.push((d, at));
                    let root = self.default_use_root(x, d);
                    stack.extend(root.map(|e| (e, false, Some(d), place)));
                }
                continue;
            }
            if mark {
                self.mark_omitted_element_use(x, marks);
            }
            if k == ExprKind::CXXNewExpr
                && let Some(list) = self.located_array_list(x)
            {
                let inits = self.array_list_inits(list.init);
                let len = inits.len() as i128;
                let full = if evaluation {
                    let n = self.bound_in_evaluation(list.bound, place, owner == direct);
                    n.is_some_and(|n| n <= len)
                } else {
                    place.is_some_and(|(u, outermost)| {
                        // In a statement expression of another initializer clang
                        // takes the place that a use of that one gives. kiln
                        // takes this one (WP-5746), which tells whether to build
                        // an initializer; one that is built is marked in any case.
                        (outermost || list.filler.is_none())
                            && self.const_int_at(list.bound, u).is_some_and(|n| n <= len)
                    })
                };
                kids.extend(inits);
                kids.push(list.bound);
                if let Some(l) = self.ast.exprs.new_extra(x).placement {
                    kids.extend(self.ast.lists.iter::<ExprId>(l));
                }
                if !full {
                    let poi = self.eloc(place.map_or(x, |(u, _)| u));
                    let filler = list
                        .filler
                        .or_else(|| self.build_omitted_init(x, list.init, owner, marks, poi));
                    stack.extend(filler.map(|f| (f, true, owner, place)));
                }
            } else {
                self.ast.exprs.children_into(x, &self.ast.lists, &mut kids);
            }
            stack.extend(kids.drain(..).map(|e| (e, mark, owner, place)));
        }
    }

    /// The bound `bound` of an array new-expression in the evaluation of a
    /// constant expression at the use `place`: `direct` if it is not in a
    /// default argument or default member initializer that the expression
    /// uses.
    fn bound_in_evaluation(
        &mut self,
        bound: ExprId,
        place: Option<(ExprId, bool)>,
        direct: bool,
    ) -> Option<i128> {
        let at = place.map(|(u, _)| u);
        let ctx = EvalContext::new(EvalKind::Other, self.begin_loc(bound));
        // The evaluation at `at` also instantiates what the bound needs.
        let own = self.eval_const_at(bound, ctx, at).ok();
        let v = match at {
            Some(at) if !direct => self.fold_int_at(bound, at)?,
            _ => own?,
        };
        self.const_int(v)
    }

    /// Builds the initializers that the evaluation of the constant
    /// expression `e` needs for elements that lists of array new-expressions
    /// leave out at its own place, or at the use `at` of the default
    /// argument or default member initializer that it is in (WP-6073). A
    /// list with a value for each element there gets none. Only a use that
    /// is none yet has left them out: in another such initializer, a
    /// template or a discarded statement.
    pub(crate) fn build_omitted_for_constant(&mut self, e: ExprId, at: Option<ExprId>) {
        let owner = at.map(|u| match self.ast.exprs.get(u).kind() {
            ExprKind::CXXDefaultArgExpr => self.ast.exprs.default_arg_param(u),
            _ => self.ast.exprs.default_init_field(u),
        });
        let unevaluated = std::mem::replace(&mut self.unevaluated, 0);
        let unmarked_at = self.init_build.unmarked_at.take();
        self.for_constants(|s| {
            let place = at.map(|u| (u, true));
            s.mark_omitted_in(e, false, owner, place, OmittedMarks::Evaluation);
        });
        self.init_build.unmarked_at = unmarked_at;
        self.unevaluated = unevaluated;
    }

    /// Builds the initializer of the elements that `list`, of the array
    /// new-expression `new`, leaves out at a use, and gives it to the list.
    /// Its own uses are not marked yet. `owner` is the parameter or field
    /// whose default argument or default member initializer holds `new`,
    /// `None` for the one being built, and `poi` is the use.
    fn build_omitted_init(
        &mut self,
        new: ExprId,
        list: ExprId,
        owner: Option<DeclId>,
        marks: OmittedMarks,
        poi: Loc,
    ) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        let paren = ex.get(list).kind() == ExprKind::CXXParenListInitExpr;
        let at = if paren { ex.get(list).loc() } else { ex.init_list(list).rbrace };
        let elem = self.ast.types.element(ex.get(list).ty())?;
        // This is no use. The evaluation of a constant that needs it builds
        // it ([`Sema::build_omitted_for_constant`]).
        if matches!(marks, OmittedMarks::Constants) {
            return None;
        }
        // A default member initializer is instantiated for its use, outside
        // the immediate context of a deduction that uses it ([temp.inst]/3,
        // [temp.deduct.general]/7), as in clang. A default argument is not.
        let member = match marks {
            OmittedMarks::UseOf(p) if self.inst.stack.is_sfinae() => {
                [owner, Some(p)].into_iter().flatten().find(|&d| self.kind_of(d) == DeclKind::Field)
            }
            _ => None,
        };
        let build = |s: &mut Self| {
            // A constant may read only elements that the list gives a value,
            // and in a deduction one that cannot be initialized is a failure
            // in the immediate context: no error for it here.
            let trial = matches!(marks, OmittedMarks::Evaluation) || member.is_some();
            let mut framed = false;
            if trial && !s.can_init_omitted_element(elem, paren, at) {
                let f = member?;
                let pattern = s.ast.instantiated_from(f).unwrap_or(f);
                if !s.push_inst_frame(FrameKind::Nsdmi, f, pattern, poi) {
                    return None;
                }
                framed = true;
            }
            let filler = s.with_omitted_init(crate::init::OmittedInit::Trailing(at), |s| {
                s.without_marks(|s| {
                    if paren { s.paren_value_init(elem, at) } else { s.filler(elem, at) }
                })
            });
            if framed {
                s.pop_inst_frame();
            }
            (!s.is_err_expr(filler)).then_some(filler)
        };
        let Some(owner) = owner else {
            let filler = build(self)?;
            self.ast.exprs.set_array_list_filler(list, filler);
            return Some(filler);
        };
        let ctx = self.ast.decls.get(owner).ctx().unwrap_or(self.ast.tu);
        let refs = &self.ast.written_refs;
        let first_row = refs.token_less_mark();
        let rows_of = refs
            .token_less_ids_for_cause(TokenLessCause::Expr(new))
            .find_map(|(_, r)| Some((r.holder?, r.spec)))
            .unwrap_or_else(|| self.token_less_holder_of(owner));
        let filler = self.in_inst_context(ctx, |s| {
            s.init_build.rows_of = Some(rows_of);
            let filler = build(s);
            s.init_build.rows_of = None;
            filler
        })?;
        self.ast.written_refs.pin_token_less_since(first_row, rows_of.0);
        self.ast.exprs.set_array_list_filler(list, filler);
        Some(filler)
    }

    /// Whether building the initializer of an omitted element of type `elem`
    /// can instantiate a default argument, an exception specification or a
    /// default member initializer, which may be ill-formed ([temp.inst]/3,
    /// /12, /14): in a default argument or default member initializer a list
    /// with a value for each element gets none until a use leaves an element
    /// out. So does each list of class elements that is substituted, whose
    /// constexpr default constructor would be defined for a constant.
    fn omitted_init_instantiates(&self, elem: QualType) -> bool {
        if !self.defers_default_uses() {
            return self.ast.types.as_record(self.base_element(elem)).is_some();
        }
        self.omitted_init_class(elem, &|s, f| {
            if s.kind_of(f) == DeclKind::Field {
                return s.inst.deferred_nsdmis.contains_key(&f);
            }
            s.kind_of(f) == DeclKind::FunctionTemplate
                || s.ast.decls.function(f).is_some_and(|x| {
                    let mut params = s.ast.lists.iter::<DeclId>(x.params);
                    params.any(|p| s.inst.lazy_defaults.contains_key(&p))
                        || s.uninstantiated_exc.contains_key(&s.ast.first(f))
                })
        })
    }

    /// Whether `test` holds for a constructor of `elem`, or of a class its
    /// aggregate initialization from an empty list initializes, that can be
    /// called without an argument, or for a field with a default member
    /// initializer.
    fn omitted_init_class(&self, elem: QualType, test: &dyn Fn(&Self, DeclId) -> bool) -> bool {
        let mut stack = vec![elem];
        while let Some(ty) = stack.pop() {
            let ty = self.base_element(ty);
            let Some(def) = self.ast.types.as_record(ty).and_then(|r| self.ast.definition(r))
            else {
                continue;
            };
            if !self.is_aggregate(ty) {
                let mut ctors = self.ast.constructors(def).iter();
                if ctors.any(|c| {
                    self.fn_min_args(self.pattern_of(c).unwrap_or(c)) == 0 && test(self, c)
                }) {
                    return true;
                }
                continue;
            }
            stack.extend(self.ast.decls.bases(def, &self.ast.lists).map(|b| b.ty));
            for f in self.ast.members(def).filter(|&m| self.kind_of(m) == DeclKind::Field) {
                if !self.field_has_nsdmi(f) {
                    stack.extend(self.ast.decls.get(f).ty());
                } else if test(self, f) {
                    return true;
                }
            }
        }
        false
    }

    /// Marks the constructor or destructor that `x`, part of the
    /// initializer of an element that a list leaves out, uses.
    fn mark_omitted_element_use(&mut self, x: ExprId, marks: OmittedMarks) {
        let f = match self.ast.exprs.get(x).kind() {
            ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXInheritedCtorInitExpr => self.ast.exprs.constructor(x),
            ExprKind::CXXBindTemporaryExpr => self.ast.exprs.bound_destructor(x),
            _ => return,
        };
        let loc = self.eloc(x);
        if self.ast.exprs.get(x).kind() == ExprKind::CXXConstructExpr
            && self.zero_initializes_only(f, self.ast.exprs.construct_info(x).zeroing)
        {
            return;
        }
        let OmittedMarks::UseOf(p) = marks else {
            self.mark_function_referenced(f, loc);
            if self.in_template() {
                self.note_used_for_instantiation(f, loc);
            }
            return;
        };
        let kind = self.default_use_kind(p);
        self.mark_function_referenced_as(f, loc, kind);
        if self.in_template() {
            // The use in a template is one of a known class.
            self.mark_used_as(f, Some(loc), kind);
            self.note_used_for_instantiation(f, loc);
        }
    }

    /// The list of array new-expression `x` whose bound holds a source
    /// location, if it has an initializer for the elements it leaves out or
    /// one can be built.
    pub(crate) fn located_array_list(&mut self, x: ExprId) -> Option<LocatedList> {
        let new = *self.ast.exprs.new_extra(x);
        let (bound, init) = (new.array_size?, new.init?);
        let ex = &self.ast.exprs;
        let filler = match ex.get(init).kind() {
            ExprKind::CXXParenListInitExpr => ex.paren_list_filler(init),
            ExprKind::InitListExpr => ex.init_list(init).array_filler,
            _ => return None,
        };
        if filler.is_none() {
            let elem = self.ast.types.element(ex.get(init).ty())?;
            self.ast.types.as_record(self.base_element(elem))?;
        }
        (self.srcloc_kinds_in(bound) != 0).then_some(LocatedList { bound, init, filler })
    }

    /// The initializer of the elements that the list of new-expression `x`
    /// leaves out, if it leaves out none where its initializer is used by
    /// `at`.
    pub(crate) fn unneeded_omitted_init(&mut self, x: ExprId, at: ExprId) -> Option<ExprId> {
        let list = self.located_array_list(x)?;
        let filler = list.filler?;
        let at = self.ast.exprs.source_loc_values(at).map(|_| at)?;
        let len = self.array_list_inits(list.init).len() as i128;
        (self.const_int_at(list.bound, at)? <= len).then_some(filler)
    }

    /// The elements written in the list `e` of an array new-expression.
    pub(crate) fn array_list_inits(&self, e: ExprId) -> Vec<ExprId> {
        let l = match self.ast.exprs.get(e).kind() {
            ExprKind::CXXParenListInitExpr => self.ast.exprs.paren_list_inits(e),
            _ => self.ast.exprs.init_list_inits(e),
        };
        self.ast.lists.iter(l).collect()
    }

    /// Runs `f`, which builds the initializer of the elements that the list
    /// of an array new-expression with bound `first` leaves out. In a
    /// default argument or default member initializer a bound that holds a
    /// source location tells at each use whether there are any: what they
    /// use is marked there ([`Sema::mark_omitted_elements`]), not here.
    /// `None` for a list of `len` elements if it is built only there.
    fn omitted_element_init(
        &mut self,
        bound: NewBound,
        len: u64,
        f: impl FnOnce(&mut Self) -> ExprId,
    ) -> Option<ExprId> {
        if bound.unbuilt_from.is_some_and(|n| n <= len) {
            return None;
        }
        if self.leaves_marks_to_use()
            && matches!(bound.first, Some((Some(e), _)) if self.differs_per_use(e))
        {
            return Some(self.without_marks(f));
        }
        Some(f(self))
    }

    /// The semantic initializer of a new-expression ([expr.new]/23) and,
    /// for `new T[]{...}`, the bound the initializer gives.
    #[allow(clippy::too_many_lines, reason = "one arm per form of new-initializer")]
    fn new_initializer(
        &mut self,
        elem: QualType,
        array_form: bool,
        bound: NewBound,
        const_bound: Option<u64>,
        init: NewInit,
        at: Loc,
    ) -> Result<(Option<ExprId>, Option<u64>), ()> {
        // In a default argument or default member initializer a constant
        // bound that holds a source location (`new int[SL::current().line()]
        // {1, 2}`) is another one in each use: the list is built, with its
        // filler, as for a runtime bound (WP-5556). As in clang the bound
        // where it is written still limits the list. A class whose left-out
        // elements cannot be initialized keeps the list of that bound, which
        // is valid when the list has an element for each (WP-6073). So does
        // one in a statement expression that is substituted, which no use
        // visits: an instantiation for the elements left out would be too
        // much for a use that has none.
        let first = bound.first;
        if let Some(n) = const_bound
            && matches!(first, Some((Some(bound), _)) if self.differs_per_use(bound))
            && !matches!(&init, NewInit::None)
            && !matches!(&init, NewInit::Paren(v, ..) if v.is_empty())
            && !self.in_substituted_stmt_expr()
            && let unbuilt = (self.leaves_marks_to_use() && self.omitted_init_instantiates(elem))
            && (unbuilt
                || self.can_init_omitted_element(elem, matches!(&init, NewInit::Paren(..)), at))
        {
            let bound = NewBound { first, unbuilt_from: unbuilt.then_some(n) };
            let (e, completed) =
                self.new_initializer(elem, array_form, bound, None, init.clone(), at)?;
            let len = e.and_then(|e| self.ast.types.array_size(self.ast.exprs.get(e).ty()));
            if len.is_none_or(|len| len <= n) {
                if let Some(e) = e.filter(|_| len.is_some_and(|len| len < n)) {
                    self.define_omitted_for_constants(e);
                }
                return Ok((e, completed));
            }
        }
        let array_ty = |s: &mut Self| match const_bound {
            Some(n) => s.ast.types.constant_array(elem, n, None),
            None => s.ast.types.incomplete_array(elem),
        };
        match init {
            NewInit::None => {
                // An array of a const-default-constructible class is
                // default-initialized element by element ([dcl.init.general]/7).
                if self.ast.types.effective_quals(elem).is_const()
                    && (array_form || self.ast.types.as_record(elem).is_none())
                    && !(array_form && self.const_default_constructible(elem, at))
                {
                    // clang names the whole array type (`const int[]`).
                    let ty = if array_form { array_ty(self) } else { elem };
                    let msg = self.diag(DiagId::sema_default_init_const, at).arg(self.ty_arg(ty));
                    self.emit(msg);
                    return Err(());
                }
                let ty = if array_form { array_ty(self) } else { elem };
                match self.new_class_default(elem, ty, false, at) {
                    Some(Ok(e)) => Ok((Some(e), None)),
                    Some(Err(())) => Err(()),
                    None => Ok((None, None)),
                }
            }
            NewInit::Paren(v, l, r) => {
                if array_form {
                    let t = array_ty(self);
                    // `new char[]("foo")`: a string literal initializes
                    // the array ([dcl.init.general]/16.3, [dcl.init.string];
                    // C++20 P1975), its length completing the bound.
                    let unbounded = matches!(first, Some((None, _)));
                    if self.paren_string_literal(elem, &v) {
                        return self.new_paren_string_init(t, v, l, r, at, unbounded);
                    }
                    if !v.is_empty() {
                        // It begins at its `(` (spec/ast.md §21).
                        let init = self.new_paren_array_init(elem, t, &v, bound, at, r);
                        return init.map(|(e, n)| (e.map(|e| self.keep_paren_list_begin(e, l)), n));
                    }
                    return match self.new_class_default(elem, t, true, at) {
                        Some(Ok(e)) => Ok((Some(e), None)),
                        Some(Err(())) => Err(()),
                        None => Ok((Some(self.builder().implicit_value_init(t)), None)),
                    };
                }
                if self.ast.types.as_record(elem).is_some() {
                    // A constructor call, or an aggregate's parenthesized
                    // initialization ([dcl.init.general]/16.6).
                    let e = if v.is_empty() {
                        match self.value_init_class(elem, at) {
                            Some(e) => e,
                            None => self.builder().implicit_value_init(elem),
                        }
                    } else {
                        self.perform_init(elem, Initializer::Paren(v, l, r), at, false)
                    };
                    if self.is_err_expr(e) {
                        return Err(());
                    }
                    return Ok((Some(e), None));
                }
                match v.len() {
                    0 => Ok((Some(self.builder().implicit_value_init(elem)), None)),
                    1 => {
                        // The initialized entity is "a new value".
                        let entity = self.init_entity.replace(crate::init::entity::NEW);
                        let e = self.perform_init(elem, Initializer::Paren(v, l, r), at, false);
                        self.init_entity = entity;
                        Ok((Some(e), None))
                    }
                    _ => {
                        let msg = self.diag(DiagId::sema_excess_initializers, at).arg("2");
                        self.emit(msg);
                        Err(())
                    }
                }
            }
            NewInit::List(list) => {
                if !array_form {
                    let scalar = self.ast.types.as_record(elem).is_none();
                    let entity = if scalar {
                        self.init_entity.replace(crate::init::entity::NEW)
                    } else {
                        None
                    };
                    let e = self.perform_init(elem, Initializer::List(list), at, true);
                    if scalar {
                        self.init_entity = entity;
                    }
                    return Ok((Some(e), None));
                }
                let lbrace = list.lbrace;
                let rbrace = list.rbrace;
                let t = array_ty(self);
                let e = self.perform_init(t, Initializer::List(list), lbrace, true);
                if self.is_err_expr(e) {
                    return Err(());
                }
                let e = if const_bound.is_none() {
                    self.with_array_filler(e, bound, rbrace)
                } else {
                    e
                };
                // `new T[]{...}`: the bound is the initializer's length.
                let completed = if matches!(first, Some((None, _))) {
                    let ety = self.ast.exprs.get(e).ty();
                    self.ast.types.array_size(ety)
                } else {
                    None
                };
                Ok((Some(e), completed))
            }
        }
    }

    /// [expr.new]/23 with [dcl.init.general]/16.5: before C++20 (P0960) an
    /// array new-expression (`array`: a written bound, or an array type
    /// named by a non-dependent type-id) takes only `()` or a braced list,
    /// also in a template definition: clang's `isLegalArrayNewInitializer`,
    /// "array 'new' cannot have initialization arguments" at the
    /// expression's start `loc`. True if reported.
    fn new_array_args_rejected(&mut self, init: &NewInit, array: bool, loc: Loc) -> bool {
        if self.std >= kiln_lex::Std::Cxx20
            || !array
            || !matches!(init, NewInit::Paren(v, ..) if !v.is_empty())
        {
            return false;
        }
        self.error(DiagId::sema_new_array_init_args, loc);
        true
    }

    /// `new T[n](args...)`: a parenthesized aggregate initialization of the
    /// array (P0960). Like clang's `TryOrBuildParenListInitialization` for
    /// a new-expression, the `CXXParenListInitExpr` of a runtime bound
    /// always carries an array filler (the bound may exceed the
    /// arguments). With no written bound its length completes the array
    /// type and no element is left to value-initialize
    /// ([dcl.init.general]/16.5: as many elements as arguments), so a
    /// class element gets no filler (clang 22 adds one and rejects
    /// `new C[](8, 9)` for a class without a default constructor, GCC
    /// accepts); a non-class element keeps clang's filler. `at` is the allocated
    /// type, where clang reports an element's initialization.
    fn new_paren_array_init(
        &mut self,
        elem: QualType,
        t: QualType,
        args: &[ExprId],
        bound: NewBound,
        at: Loc,
        r: Loc,
    ) -> Result<(Option<ExprId>, Option<u64>), ()> {
        let e = self.paren_aggregate_init(t, args, at, r);
        if self.is_err_expr(e) || self.ast.exprs.get(e).kind() != ExprKind::CXXParenListInitExpr {
            return Err(());
        }
        let ety = self.ast.exprs.get(e).ty();
        // A constant bound's missing elements already have their filler;
        // with one the arguments meet, no element is value-initialized
        // (`new C[2](8, 9)` without a default constructor is valid).
        // With an omitted bound a class element gets no filler (it would
        // demand a default constructor); a non-class element keeps
        // clang's `ImplicitValueInitExpr` filler, which costs nothing.
        let omitted = matches!(bound.first, Some((None, _)));
        let class_elem = self.ast.types.as_record(self.base_element(elem)).is_some();
        let runtime_bound = self.ast.types.array_size(t).is_none() && !(omitted && class_elem);
        let e = if runtime_bound && self.ast.exprs.paren_list_filler(e).is_none() {
            let inits: Vec<ExprId> = {
                let l = self.ast.exprs.paren_list_inits(e);
                self.ast.lists.iter(l).collect()
            };
            let len = inits.len() as u64;
            let filler = self.omitted_element_init(bound, len, |s| s.paren_value_init(elem, at));
            self.builder().paren_list_init(ety, &inits, filler, at, r)
        } else {
            e
        };
        let completed = if omitted { self.ast.types.array_size(ety) } else { None };
        Ok((Some(e), completed))
    }

    /// An array `InitListExpr` for a runtime bound: clang's
    /// `InitListChecker` always gives it an array filler (the elements
    /// past the initializers are value-initialized at run time), except
    /// when it is initialized from a string literal.
    fn with_array_filler(&mut self, e: ExprId, bound: NewBound, rbrace: Loc) -> ExprId {
        let n = *self.ast.exprs.get(e);
        if n.kind() != ExprKind::InitListExpr || !self.ast.types.is_array(n.ty()) {
            return e;
        }
        let extra = *self.ast.exprs.init_list(e);
        if extra.array_filler.is_some() {
            return e;
        }
        let inits: Vec<ExprId> = {
            let l = self.ast.exprs.init_list_inits(e);
            self.ast.lists.iter(l).collect()
        };
        if inits.len() == 1
            && self
                .string_lit_of(inits[0])
                .is_some_and(|_| self.ast.types.is_array(self.ast.exprs.get(inits[0]).ty()))
        {
            return e;
        }
        let elem = self.ast.types.element(n.ty()).unwrap_or(QualType::ERROR);
        let filler = self.with_omitted_init(crate::init::OmittedInit::Trailing(rbrace), |s| {
            s.omitted_element_init(bound, inits.len() as u64, |s| s.filler(elem, rbrace))
        });
        self.builder().init_list(n.ty(), &inits, filler, extra.union_field, n.loc(), extra.rbrace)
    }

    // -- delete ---------------------------------------------------------------

    /// A delete-expression `::`(opt) `delete` (`[]`)(opt) cast-expression
    /// ([expr.delete]); `loc` is its first token. `cxx26` selects the
    /// C++26 rule that deleting a pointer to an incomplete type is
    /// ill-formed (P3144).
    pub fn act_on_cxx_delete(
        &mut self,
        global: bool,
        array_written: bool,
        loc: Loc,
        operand: ExprId,
        cxx26: bool,
    ) -> ExprId {
        let collecting = self.push_attempt_collector();
        let expr = self.act_on_cxx_delete_inner(global, array_written, loc, operand, cxx26);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        if !attempts.is_empty() {
            self.stash_expr_attempts(expr, attempts);
        }
        expr
    }

    #[allow(clippy::too_many_lines, reason = "clang's ActOnCXXDelete, step by step")]
    fn act_on_cxx_delete_inner(
        &mut self,
        global: bool,
        array_written: bool,
        loc: Loc,
        operand: ExprId,
        cxx26: bool,
    ) -> ExprId {
        self.declare_global_new_delete();
        let mut flags = ExprFlags::NONE;
        if global {
            flags = flags.with(ExprFlags::GLOBAL);
        }
        if array_written {
            flags = flags.with(ExprFlags::ARRAY_FORM).with(ExprFlags::ARRAY_AS_WRITTEN);
        }
        if self.is_err_expr(operand) {
            return self.builder().cxx_delete(
                operand,
                None,
                flags,
                false,
                false,
                QualType::VOID,
                loc,
            );
        }
        self.delete_cxx26 = cxx26;
        if self.ast.exprs.get(operand).is_type_dependent() {
            // [temp.dep.expr]: checked when instantiated (clang
            // `ActOnCXXDelete` skips a type-dependent operand).
            return self.builder().cxx_delete(
                operand,
                None,
                flags,
                false,
                false,
                QualType::VOID,
                loc,
            );
        }
        let mut operand = operand;
        let mut ety = self.ast.exprs.get(operand).ty();
        if self.ast.types.as_record(ety).is_some() {
            // [expr.delete]/2: contextually implicitly converted to a
            // pointer to object type (`switch_conv.rs`).
            match self.contextual_class_conversion(ContextualConv::Delete, operand, loc) {
                Some(c) if self.is_err_expr(c) => return c,
                Some(c) => {
                    operand = c;
                    ety = self.ast.exprs.get(c).ty();
                }
                None => {}
            }
        }
        let t = &self.ast.types;
        let pointee = if t.is_pointer(ety) { t.pointee(ety) } else { None };
        let Some(pointee) = pointee.filter(|p| !t.is_function(*p)) else {
            let msg = self.diag(DiagId::sema_delete_operand, loc).arg(self.ty_arg(ety));
            self.emit(msg);
            return self.recover_err(&[operand], loc);
        };
        let mut complete = true;
        if self.ast.types.is_void(pointee) {
            complete = false;
            if cxx26 {
                let msg = self.diag(DiagId::sema_delete_incomplete, loc).arg(self.ty_arg(pointee));
                self.emit(msg);
                return self.recover_err(&[operand], loc);
            }
            let msg = self.diag(DiagId::sema_delete_void_ptr_warn, loc).arg(self.ty_arg(ety));
            self.emit(msg);
        } else if !self.require_complete(pointee, loc) {
            complete = false;
            let id = if cxx26 {
                DiagId::sema_delete_incomplete
            } else {
                DiagId::sema_delete_incomplete_warn
            };
            let msg = self.diag(id, loc).arg(self.ty_arg(pointee));
            self.emit(self.incomplete_note(msg, pointee));
            if cxx26 {
                return self.recover_err(&[operand], loc);
            }
        }
        let mut array = array_written;
        if !array && self.ast.types.is_array(pointee) {
            // [expr.delete]/2: clang deletes the array and warns.
            let msg = self.diag(DiagId::sema_delete_array_type, loc).arg(self.ty_arg(ety));
            self.emit(msg);
            array = true;
            flags = flags.with(ExprFlags::ARRAY_FORM);
        }
        let mut elem = pointee;
        while self.ast.types.is_array(elem) {
            elem = self.ast.types.element(elem).unwrap_or(QualType::ERROR);
        }
        let align =
            if complete { self.query_type_size_align_ref(elem).map_or(1, |(_, a)| a) } else { 1 };
        let aligned = self.aligned_allocation && align > self.abi.default_new_align;
        // [expr.delete]/6: the destructor is invoked. A `delete[]` needs
        // to know first (it decides the size below); a single-object
        // delete chooses the deallocation function first (clang
        // `ActOnCXXDelete`): a destroying operator delete does not invoke
        // a non-virtual destructor (CWG2889, clang 20).
        let destructed = if array && complete {
            match self.delete_dtor(operand, elem, loc) {
                Some(d) => d,
                None => return self.recover_err(&[operand], loc),
            }
        } else {
            false
        };
        // [expr.delete]/10: a usual deallocation function; the sized one
        // when the type is complete and the size is known: a `delete[]`
        // knows it only from an array cookie, i.e. for elements with a
        // non-trivial destructor (clang `CanProvideSize`).
        let want_sized = complete && (!array || destructed);
        let op = if array { OverloadedOperator::ArrayDelete } else { OverloadedOperator::Delete };
        // Unless `::delete`, the class's own `operator delete` is looked
        // up first ([expr.delete]/9).
        self.lmarks.suspend(true);
        let found = self.alloc_fns(elem, op, global || !complete, loc);
        self.lmarks.suspend(false);
        self.note_lookup_mark_at(loc, true);
        let usual = if self.global_ops.seen_type_aware {
            match self.typed_usual_delete(&found, pointee, aligned, want_sized, !array, (loc, true))
            {
                Ok(u) => u,
                Err(()) => return self.recover_err(&[operand], loc),
            }
        } else {
            match self.untyped_usual_delete(&found, aligned, want_sized, !array, (loc, true)) {
                Ok(u) => u,
                Err(()) => return self.recover_err(&[operand], loc),
            }
        };
        if usual.is_none() && found.in_class {
            // A class whose `operator delete` was already diagnosed.
            if !found.fns.iter().any(|&f| self.ast.decls.get(f).has(DeclFlags::INVALID)) {
                self.no_suitable_delete(op, elem, &found.fns, loc);
            }
            return self.recover_err(&[operand], loc);
        }
        let op_delete = usual.map(|u| u.0);
        let sized = usual.is_some_and(|u| u.1);
        // A class's own deallocation function must be accessible
        // ([expr.delete]/12; clang's `CheckAllocationAccess`): a
        // substitution failure in SFINAE context (libc++'s
        // `__can_be_deleted`, constraining `shared_ptr(Y*)`).
        if let (Some(f), Some(naming)) = (op_delete, found.naming)
            && !self.check_member_access(found.found_decl(f), naming, None, loc)
        {
            return self.recover_err(&[operand], loc);
        }
        let destroying = op_delete.is_some_and(|f| self.ast.is_destroying_operator_delete(f));
        if !array
            && complete
            && !(destroying && self.clang_compat >= 22 && !self.has_virtual_dtor(elem))
            && self.delete_dtor(operand, elem, loc).is_none()
        {
            return self.recover_err(&[operand], loc);
        }
        // A deleted deallocation function is used ([dcl.fct.def.delete]/2;
        // clang `DiagnoseUseOfDecl`).
        if let Some(f) = op_delete
            && self.is_deleted_fn(f)
        {
            self.diagnose_deleted_use(f, loc);
            return self.recover_err(&[operand], loc);
        }
        if let Some(f) = op_delete {
            self.mark_function_referenced(f, loc);
        }
        let mut c = conv::lvalue_to_rvalue(self, operand);
        if let Some(f) = op_delete
            && self.ast.is_destroying_operator_delete(f)
            && !self.has_virtual_dtor(elem)
        {
            // [expr.delete]/7.1, /11: a destroying operator delete called
            // non-virtually is passed the operand converted to its first
            // parameter's type `C*` (clang `ActOnCXXDelete`); the
            // destructor is not invoked.
            if let Some((ps, _)) = self.fn_params(f)
                && let Some(&p0) = ps.first()
                && !self.ast.types.same_type(self.ety(c), p0)
            {
                // The operand's cv-qualifiers do not matter: only access
                // and ambiguity are checked (clang `ActOnCXXDelete`).
                let ct = self.ety(c);
                if let Some(pt) = self.ast.types.pointee(ct)
                    && !self.ast.types.effective_quals(pt).is_empty()
                {
                    let up = self.ast.types.unqualified(pt);
                    let unq = self.ast.types.pointer_to(up);
                    c = self.builder().implicit_cast(
                        CastKind::NoOp,
                        c,
                        unq,
                        ValueCategory::PRValue,
                    );
                }
                match conv::implicit_convert(self, c, p0, ConvCtx::Argument) {
                    Ok(x) => c = x,
                    Err(err) => {
                        let msg = err.diag(self, c);
                        self.emit(msg);
                        return self.recover_err(&[c], loc);
                    }
                }
            }
        }
        let op_delete = op_delete.map(|d| self.ast.latest(d));
        let expr =
            self.builder().cxx_delete(c, op_delete, flags, sized, aligned, QualType::VOID, loc);
        if self.records_written_refs() {
            let dtor = if complete
                && !(destroying && !array && !self.has_virtual_dtor(elem))
                && let Some(rec) = self.ast.types.as_record(elem)
            {
                let def = self.class_def(rec);
                self.ast.destructor(def)
            } else {
                None
            };
            self.note_token_less_delete(expr, loc, op_delete, dtor);
        }
        expr
    }
}

/// The expressions of the top-level clauses of `l`.
impl Sema<'_, '_> {
    /// The destructor check of a delete-expression whose operand `operand`
    /// points to (arrays of) `elem` ([expr.delete]/6, /12): whether a
    /// non-trivial destructor is invoked; `None` after an error.
    fn delete_dtor(&mut self, operand: ExprId, elem: QualType, loc: Loc) -> Option<bool> {
        let at = self.expr_loc(operand);
        self.mark_element_dtor_referenced(elem, (at, DiagId::sema_access_dtor), loc)
    }

    /// Whether class type `t` has a virtual destructor ([class.dtor]/10).
    fn has_virtual_dtor(&self, t: QualType) -> bool {
        let Some(def) = self.ast.types.as_record(t).and_then(|r| self.ast.definition(r)) else {
            return false;
        };
        self.ast.destructor(def).is_some_and(|d| crate::class::is_virtual(&self.ast, d))
    }

    /// A new-expression shared by an instantiation odr-uses its
    /// allocation functions and, for an array, the element destructor.
    pub(crate) fn mark_new_referenced(&mut self, x: ExprId, loc: Loc) {
        let n = *self.ast.exprs.new_extra(x);
        for f in [n.operator_new, n.operator_delete].into_iter().flatten() {
            self.mark_function_referenced(f, loc);
        }
        if self.ast.exprs.get(x).has(ExprFlags::ARRAY_FORM) {
            self.mark_replayed_element_dtor(n.allocated_ty, loc);
        }
    }

    /// A delete-expression `x` shared by an instantiation from its
    /// template (not rebuilt): its deallocation function and destructor
    /// are odr-used here too ([expr.delete]/6, [basic.def.odr]/8; clang's
    /// rebuilt `CXXDeleteExpr`), so an implicit destructor gets defined.
    /// Diagnosed where written.
    pub(crate) fn mark_delete_referenced(&mut self, x: ExprId, loc: Loc) {
        if let Some(f) = self.ast.exprs.operator_delete(x) {
            self.mark_function_referenced(f, loc);
        }
        let o = self.ast.exprs.delete_operand(x);
        if let Some(elem) = self.ast.types.pointee(self.ast.exprs.get(o).ty()) {
            self.mark_replayed_element_dtor(elem, loc);
        }
    }

    /// Replays an element destructor's use after substitution shares a
    /// new- or delete-expression whose access checks ran in the pattern.
    fn mark_replayed_element_dtor(&mut self, elem: QualType, loc: Loc) {
        let Some(def) = self.element_class(elem) else { return };
        let trivial = self
            .ast
            .decls
            .record(def)
            .is_some_and(|r| r.defn.contains(DefinitionBits::TRIVIAL_DTOR));
        if !trivial
            && let Selected::Found(m) =
                self.select_special(def, SpecialKind::Dtor, Quals::NONE, Quals::NONE)
        {
            self.mark_function_referenced(m, loc);
        }
    }

    /// Marks the destructor of `elem`'s innermost element class as
    /// referenced (odr-used, [basic.def.odr]/8) when it is non-trivial,
    /// returning whether it is; `None` after diagnosing a deleted
    /// destructor at `loc` (clang `DiagnoseUseOfDecl`, the expression
    /// fails). An inaccessible one is diagnosed with `access` = (location,
    /// diagnostic), clang `CheckDestructorAccess`.
    pub(crate) fn mark_element_dtor_referenced(
        &mut self,
        mut elem: QualType,
        access: (Loc, DiagId),
        loc: Loc,
    ) -> Option<bool> {
        while let Some(e) = self.ast.types.element(elem) {
            elem = e;
        }
        let Some(def) = self.ast.types.as_record(elem).and_then(|r| self.ast.definition(r)) else {
            return Some(false);
        };
        let cflags = self.ast.decls.get(def).flags();
        if cflags.contains(DeclFlags::INVALID) || cflags.contains(DeclFlags::DEPENDENT_CTX) {
            return Some(false);
        }
        let trivial = self
            .ast
            .decls
            .record(def)
            .is_some_and(|r| r.defn.contains(DefinitionBits::TRIVIAL_DTOR));
        match self.select_special(def, SpecialKind::Dtor, Quals::NONE, Quals::NONE) {
            Selected::Found(m) => {
                let msg = self.special_member_access(m, def, |s, prot| {
                    s.diag(access.1, access.0).arg(s.ty_arg(elem)).arg(u8::from(prot))
                });
                if let Some(msg) = msg {
                    self.emit(msg);
                }
                if !trivial {
                    self.mark_function_referenced(m, loc);
                }
            }
            Selected::Deleted(m) => {
                self.diagnose_deleted_use(m, loc);
                return None;
            }
            _ => {}
        }
        Some(!trivial)
    }
}

fn list_exprs(l: &InitList) -> Vec<ExprId> {
    l.items
        .iter()
        .filter_map(|i| if let InitValue::Expr(e) = i.value { Some(e) } else { None })
        .collect()
}

/// `operator new` / `operator new[]`.
fn op_spelling(op: OverloadedOperator) -> &'static str {
    match op {
        OverloadedOperator::ArrayNew => "operator new[]",
        OverloadedOperator::Delete => "operator delete",
        OverloadedOperator::ArrayDelete => "operator delete[]",
        _ => "operator new",
    }
}

impl Sema<'_, '_> {
    /// clang `CheckDestructor`: the deallocation function the deleting
    /// destructor of virtual destructor `dtor` of `class` calls
    /// ([class.dtor]/16, `FindDeallocationFunctionForDestructor`),
    /// recorded in `cold.dtor_delete` for codegen (WP-080).
    pub(crate) fn check_destructor_delete(&mut self, dtor: DeclId, class: DeclId) {
        let first = self.ast.first(dtor);
        let is_virtual = self
            .ast
            .redecls_of(first)
            .any(|r| self.ast.decls.function(r).is_some_and(|f| f.spec.is_virtual()));
        if !is_virtual || self.ast.decls.cold.dtor_delete.contains(first) {
            return;
        }
        let loc = self.ast.decls.get(dtor).loc();
        let Some((op, naming)) = self.dtor_dealloc_fn(class, (loc, true)) else { return };
        // The deallocation function is access-checked at the destructor,
        // from the destructor ([class.dtor]/16, clang `CheckDestructor` →
        // `FindDeallocationFunction`).
        if let Some((naming, via)) = naming {
            self.check_member_access(via, naming, None, loc);
        }
        // A deleted one is used ([dcl.fct.def.delete]/2; clang
        // `FindDeallocationFunction`'s `DiagnoseUseOfDecl`).
        if self.is_deleted_fn(op) {
            self.diagnose_deleted_use(op, loc);
            return;
        }
        self.mark_function_referenced(op, loc);
        if self.ast.is_destroying_operator_delete(op)
            && let Some((ps, _)) = self.fn_params(op)
            && let Some(&p0) = ps.first()
        {
            // A destroying operator delete is passed `this` converted to
            // its first parameter's type ([expr.delete]/7.1; clang
            // `getOperatorDeleteThisArg`).
            // `this` is formed at the parameter (clang `CheckDestructor`),
            // and a failed conversion (a private base) notes the
            // destructor.
            let cls = self.tag_type(class);
            let this_ty = self.ast.types.pointer_to(cls);
            let at = self.param_decls(op).first().map_or(loc, |&p| self.ast.decls.get(p).loc());
            let this = self.builder().this_expr(this_ty, true, at);
            let note = self.diag(DiagId::note_implicit_delete_this_in_destructor_here, loc);
            *self.trailing_notes.borrow_mut() = vec![note.clone()];
            let r = conv::implicit_convert(self, this, p0, ConvCtx::Argument);
            self.trailing_notes.borrow_mut().clear();
            match r {
                Ok(arg) => {
                    let _ = self.ast.decls.cold.dtor_delete_this.insert(first, arg);
                }
                Err(err) => {
                    let msg = err.diag(self, this).with_note(note);
                    self.emit(msg);
                    return;
                }
            }
        }
        let op = self.ast.latest(op);
        let _ = self.ast.decls.cold.dtor_delete.insert(first, op);
    }

    /// The deallocation function the deleting destructor of class
    /// `class` calls and the class naming it (`None` for a global one),
    /// looked up from the class scope ([class.dtor]/16). `None` when
    /// class-scope lookup finds no usual deallocation function.
    fn dtor_dealloc_fn(
        &mut self,
        class: DeclId,
        (loc, diagnose): (Loc, bool),
    ) -> Option<(DeclId, Option<(DeclId, DeclId)>)> {
        self.declare_global_new_delete();
        let ty = self.tag_type(class);
        let align = self.complete_class_align(ty);
        let aligned = self.aligned_allocation && align > self.abi.default_new_align;
        let found = self.alloc_fns(ty, OverloadedOperator::Delete, false, loc);
        let usual = if self.global_ops.seen_type_aware {
            self.typed_usual_delete(&found, ty, aligned, true, true, (loc, diagnose)).ok()??
        } else {
            self.untyped_usual_delete(&found, aligned, true, true, (loc, diagnose)).ok()??
        };
        Some((usual.0, found.naming.map(|n| (n, found.found_decl(usual.0)))))
    }

    /// Whether a virtual destructor of `class` finds an unambiguous,
    /// accessible deallocation function; one that does not is defined as
    /// deleted ([class.dtor]/7.3).
    pub(crate) fn virtual_dtor_delete_usable(&mut self, class: DeclId) -> bool {
        let loc = self.ast.decls.get(class).loc();
        match self.dtor_dealloc_fn(class, (loc, false)) {
            None => false,
            Some((op, _)) if self.is_deleted_fn(op) => false,
            Some((_, Some((naming, via)))) => self.member_accessible_from(via, naming, class),
            Some((_, None)) => true,
        }
    }

    /// `alignof` of class type `ty` (declaration `class`), through the
    /// per-Sema [`kiln_abi::LayoutCache`]: the layout of a complete class,
    /// and that of every class it contains by value (complete too,
    /// [class.mem]/7, [class.derived]/2), is final for the rest of the TU,
    /// so a lattice of `n` classes is laid out once instead of once per
    /// class (clang caches `ASTRecordLayout`s the same way). A class still
    /// being defined (its implicit destructor is declared before `}`) is
    /// laid out over the cached layouts of its bases and members but not
    /// cached itself (`Layouter::into_complete_cache`; WP-450, WP-428).
    fn complete_class_align(&mut self, ty: QualType) -> u64 {
        self.query_complete_class_align(ty)
    }
}
