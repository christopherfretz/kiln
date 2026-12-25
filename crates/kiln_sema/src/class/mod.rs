//! Classes (spec/sema-class.md): the parser-facing entry points of class
//! definitions, complete-class contexts and constructors, and the sema
//! state they share.
//!
//! WP-066a lands the interface only: every entry point that would accept
//! a class feature reports `{what} is not supported yet` (never a panic)
//! and the state is initialised but not yet read. The implementing work
//! packages are named on each item (spec/sema-class.md §9); they fill in
//! the bodies without changing these signatures. Submodules
//! (`access`, `special`, `ctorinit`, `temporary`, `virtual`) arrive with
//! those packages.

mod access;
mod compare;
pub(crate) use compare::CmpOrdRoutes;
mod construct;
mod ctor_select;
mod ctorinit;
pub(crate) mod friend;
mod friend_form;
pub(crate) mod inhctor;
mod member_expr;
pub(crate) mod member_friend;
mod member_name;
mod member_rules;
pub(crate) mod members;
mod object_qualifier;
mod special;
pub(crate) use special::{PendingDeleted, PendingTidUse};
mod temporary;
mod r#virtual;
pub(crate) use r#virtual::VtableUse;

use kiln_ast::decl::{Access, DeclFlags, DeclKind, DefinitionBits, FnSpec, TagKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::types::{ExcSpec, NoexceptValue};
use kiln_ast::written_refs::RefRole;
use kiln_ast::{AttrId, DeclHead, DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator};
use crate::init::Initializer;
use crate::scope::{Scope, ScopeKind};

/// One base-specifier as parsed ([class.derived.general]/1), the input of
/// [`Sema::act_on_base_specifiers`] (spec/sema-class.md §3.1).
#[derive(Clone, Debug)]
pub struct BaseSpecInfo {
    /// The base type as written (a class-or-decltype).
    pub ty: QualType,
    /// Where the base-specifier starts.
    pub loc: Loc,
    /// `virtual` was written.
    pub is_virtual: bool,
    /// The access-specifier as written; [`Access::None`] when absent
    /// (`private` for `class`, else `public`).
    pub access: Access,
    /// The specifier is a pack expansion `B...` (WP-070).
    pub pack_expansion: bool,
    /// Attributes appertaining to the base-specifier.
    pub attrs: Vec<AttrId>,
    /// Written row handle and name token location of the base class name.
    pub type_head: Option<crate::performer::TypeHead>,
}

/// The mem-initializer-id of one mem-initializer ([class.base.init]/2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum MemInitId {
    /// An identifier: a non-static data member, else a base or the class
    /// itself named by an injected-class-name or typedef (lookup decides).
    Ident(Symbol),
    /// A class-or-decltype the parser already resolved to a type (a
    /// qualified name, a template-id, `decltype(...)`).
    Type(QualType),
}

/// One mem-initializer as parsed, the input of
/// [`Sema::act_on_mem_initializers`] (spec/sema-class.md §4.9).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub struct MemInitInfo {
    /// What is initialized.
    pub id: MemInitId,
    /// Where the mem-initializer-id was written (its first token, the
    /// qualifier's if any).
    pub loc: Loc,
    /// The mem-initializer's last token: `)`, `}`, or the `...` of a pack
    /// expansion (spec/ast.md §8.6).
    pub end: Loc,
    /// `( expression-list )` ([`Initializer::Paren`], possibly empty) or a
    /// braced-init-list ([`Initializer::List`]).
    pub init: Initializer,
    /// `B(args)...` (WP-070).
    pub pack_expansion: bool,
    /// Written row handle and name token location of the mem-initializer-id.
    pub head: Option<crate::performer::TypeHead>,
}

/// Per class being defined, innermost last in [`Sema`]'s `classes`
/// (spec/sema-class.md §8.3). Pushed by `act_on_start_record_definition`,
/// popped by `act_on_finish_record_definition`.
#[derive(Clone, Debug)]
pub struct ClassBuild {
    /// The class.
    pub record: DeclId,
    /// The access of the next member ([class.access.spec]): `private` for
    /// `class`, else `public`, until an access-specifier changes it.
    pub access: Access,
    /// Definition bits accumulated as members are declared (§2.9); merged
    /// into `RecordData.defn` at `}`.
    pub bits: DefinitionBits,
    /// The first virtual member function declared (diagnostic anchor,
    /// key-function candidate order).
    pub first_virtual: Option<DeclId>,
    /// Fields of this class whose NSDMI is saved for replay (§2.7).
    pub pending_nsdmi: u32,
    /// Parameters of member functions whose default argument is saved for
    /// replay (§2.7).
    pub pending_default_args: u32,
    /// The first declarations befriended by this class, in order; stored
    /// in `RecordCold.friends` at `}`.
    pub friends: Vec<DeclId>,
    /// Attributes of friend declarations in this class of a member class of
    /// it, each with that class's first declaration: the next declaration
    /// of it here takes them (`Sema::take_held_friend_attrs`).
    pub(crate) held_friend_attrs: Vec<(DeclId, AttrId)>,
    /// The context current where the definition began, current again at
    /// `}` (an out-of-line definition of a member partial specialization
    /// declared in its class is lexically outside it).
    pub outer: DeclId,
    /// The number of open template heads at `{`: a member declaration's
    /// own invented head is above them; those below belong to enclosing
    /// declarations (a generic lambda around a local class).
    pub heads: usize,
    /// The class's declaration extent, open from its head (spec/ast.md
    /// §18.14.11, WP-5055 addendum A1): continued through the completion
    /// at `}`, and ended by every teardown of the build.
    pub(crate) decl_extent: Option<crate::written_keys::MemberExtent>,
}

/// The function being defined when a nested function definition starts
/// (a member function defined inside a local class), and the number of
/// class/namespace scopes entered for an out-of-line member definition.
/// A function definition also sets aside the default member initializers
/// and contract predicates it is nested in (a local class's member
/// function in a lambda there): its `this` is its own, not theirs
/// ([expr.prim.this]/2-3), and so is a watch for `this` in a static member
/// function's declarator (WP-1723); a lambda keeps them.
#[derive(Debug)]
pub(crate) struct SavedFn {
    pub(crate) func: Option<crate::stmt::FnState>,
    pub(crate) pushed: usize,
    pub(crate) nsdmi_this: Vec<(DeclId, QualType)>,
    pub(crate) this_watch: ThisWatch,
    pub(crate) contract_ctx: Vec<crate::contracts::ContractCtx>,
}

impl ClassBuild {
    /// A fresh entry for `record` with the default access of `tag`.
    pub fn new(record: DeclId, tag: TagKind, outer: DeclId) -> Self {
        let access = if tag == TagKind::Class { Access::Private } else { Access::Public };
        ClassBuild {
            record,
            access,
            bits: DefinitionBits::default(),
            first_virtual: None,
            pending_nsdmi: 0,
            pending_default_args: 0,
            friends: Vec::new(),
            held_friend_attrs: Vec::new(),
            outer,
            heads: 0,
            decl_extent: None,
        }
    }
}

pub(crate) use construct::ConstructSite;
pub(crate) use ctor_select::InitStyle;
pub(crate) use ctorinit::MemInitState;
pub(crate) use member_expr::MemberRef;
pub(crate) use object_qualifier::{ObjectClassQualifier, PatternObject};
pub(crate) use special::{
    CtorCall, DeletedAs, DiagSites, InitEntity, SpecialState, SynthContext, SynthKind,
};
// WP-074: the builtin type traits select special members.
pub(crate) use access::AccessScope;
pub(crate) use special::{Selected, SpecialKind};
pub(crate) use r#virtual::{AbstractUse, VirtualSite, ensure_virtuals, is_virtual};

/// Bits of [`Sema`]'s `implicit_declared` map: which implicit special
/// members of a class have been declared (spec/sema-class.md §4.1).
pub mod implicit {
    /// The default constructor.
    pub const DEFAULT_CTOR: u8 = 1;
    /// The copy constructor.
    pub const COPY_CTOR: u8 = 1 << 1;
    /// The move constructor.
    pub const MOVE_CTOR: u8 = 1 << 2;
    /// The copy assignment operator.
    pub const COPY_ASSIGN: u8 = 1 << 3;
    /// The move assignment operator.
    pub const MOVE_ASSIGN: u8 = 1 << 4;
    /// The destructor.
    pub const DTOR: u8 = 1 << 5;
}

/// One access check delayed until the declaration it belongs to exists
/// (spec/sema-class.md §2.4, [class.access]/7; WP-066b).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct AccessCheck {
    /// The member found.
    pub member: DeclId,
    /// The naming class ([class.access.base]/5).
    pub naming_class: DeclId,
    /// The class of the object expression, for [class.protected]
    /// (`None` for a static member or no object).
    pub object_class: Option<DeclId>,
    /// Where the name was written.
    pub loc: Loc,
    /// Made substituting an alias template: reported at every use, even
    /// at the same location (clang re-substitutes the alias each time).
    pub repeat: bool,
    /// Named by a reflect-expression (`^^C::m`): [class.protected]/1
    /// adds no check, as neither an object expression nor a pointer to
    /// member is involved.
    pub reflected: bool,
}

/// Whether the current full-expression needs an `ExprWithCleanups`
/// (spec/sema-class.md §5.3; WP-067b). Saved and reset on entering each
/// full-expression context, restored on exit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub struct CleanupState {
    /// A temporary with a non-trivial destructor was bound.
    pub needs: bool,
    /// The cleanups have side effects (the `ExprWithCleanups` aux bit).
    pub side_effects: bool,
}

/// The NRVO state of a local scope (spec/sema-class.md §5.5; clang 19
/// `Scope::ReturnSlots` / `Scope::NRVO`).
#[derive(Clone, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub struct NrvoState {
    /// The variables declared in this scope that may still occupy the
    /// return slot (clang `ReturnSlots`; parameters are never added).
    pub slots: Vec<DeclId>,
    /// `None`: no `return` reached this scope; `Some(None)`: NRVO is
    /// disabled through it; `Some(Some(x))`: `x` is the candidate.
    pub nrvo: Option<Option<DeclId>>,
}

impl Sema<'_, '_> {
    /// The innermost class being defined, if any.
    pub fn current_class(&self) -> Option<&ClassBuild> {
        self.classes.last()
    }

    /// The class-virt-specifier `final` at `loc` of class `r`
    /// ([class.pre]/1, spec/sema-class.md §2.1 step 2a): called after
    /// `act_on_start_record_definition` and before
    /// [`Sema::act_on_base_specifiers`]. Sets `DefinitionBits::FINAL`,
    /// merged into the definition at `}`.
    pub fn act_on_class_final(&mut self, r: DeclId, loc: Loc) {
        let _ = loc;
        if let Some(c) = self.classes.last_mut()
            && c.record == r
        {
            c.bits = c.bits.with(DefinitionBits::FINAL);
        }
    }

    /// [temp.variadic]/5, /12 for base-specifier `b` as parsed (clang's
    /// `ActOnBaseSpecifier` / `CheckBaseSpecifier`): one that is no pack
    /// expansion must name no pack, "base type contains unexpanded
    /// parameter pack" at the specifier's begin (false: the specifier is
    /// dropped); a pack expansion (`...` at `ellipsis`) must name one,
    /// else "pack expansion does not contain any unexpanded parameter
    /// packs" and the specifier stays as a plain base.
    pub fn check_base_specifier_packs(
        &mut self,
        b: &mut BaseSpecInfo,
        ellipsis: Option<Loc>,
    ) -> bool {
        use crate::templ::pack::PackOperand;
        match ellipsis {
            None => !self.diagnose_unexpanded_operand_written(
                PackOperand::Type(b.ty),
                "base type",
                b.loc,
            ),
            Some(l) => {
                if !self.has_unexpanded_pack(b.ty) {
                    self.error(DiagId::sema_pack_expansion_without_packs, l);
                    b.pack_expansion = false;
                }
                true
            }
        }
    }

    /// The base-clause of class `r` (spec/sema-class.md §3.1; WP-066b,
    /// virtual bases WP-078a). Called once per class definition, after
    /// `act_on_start_record_definition` and before any member, with an
    /// empty slice when there is no base-clause. Invalid specifiers are
    /// diagnosed and dropped; one that fails clang's `CheckBaseSpecifier`
    /// (not a class, a union, incomplete, `final`, or itself invalid)
    /// makes the class invalid (spec/sema-class.md §2.3), a duplicate or
    /// unresolved base name does not.
    pub fn act_on_base_specifiers(&mut self, r: DeclId, specs: &[BaseSpecInfo]) {
        // Annotations on a base-specifier ([dcl.attr.annotation]/1) are
        // recorded by `attach_bases` for each specifier it keeps.
        let _ = self.attach_bases(r, specs);
    }

    /// `public:` / `protected:` / `private:` at `loc` in the class being
    /// defined ([class.access.spec]; WP-066b): changes the current access
    /// and returns the `AccessSpec` declaration (kept for the dump).
    pub fn act_on_access_spec(&mut self, access: Access, loc: Loc) -> Option<DeclId> {
        let c = self.classes.last_mut()?;
        c.access = access;
        let r = c.record;
        Some(self.builder().access_spec(r, access, loc))
    }

    /// A friend declaration in the class being defined ([class.friend];
    /// WP-066b). `d` is the declarator of a friend function declaration
    /// (`friend void f();`, one call per declarator), or `None` for a
    /// friend type (`friend class X;`, `friend T;`) whose type is `base`
    /// (an elaborated `class X` was first passed to `act_on_tag` with
    /// [`crate::TagUse::Friend`]). `base` is the type of the
    /// decl-specifier-seq, as for [`Sema::act_on_declarator`]. Returns the
    /// `Friend` declaration; a friend function's own declaration is its
    /// target, entered in the enclosing namespace with
    /// `LookupFlags::ADL_ONLY` when first declared here.
    pub fn act_on_friend(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: Option<&Declarator>,
        friend_loc: Loc,
    ) -> Option<DeclId> {
        let result = self.act_on_friend_inner(ds, base, d, friend_loc);
        // Every function friend (`d.is_some()`) must produce a `Friend`
        // declaration unless the unit has errors; class-template friends with
        // an unsupported dependent qualifier (`d.is_none()`) are legitimately
        // ignored with `-Wunsupported-friend` (`ignore_dependent_friend_class_template`).
        debug_assert!(
            d.is_none() || result.is_some() || self.has_errors(),
            "act_on_friend returned None for a function friend without an error in the unit"
        );
        result
    }

    fn act_on_friend_inner(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: Option<&Declarator>,
        friend_loc: Loc,
    ) -> Option<DeclId> {
        let base = self.ctad_friend_check(ds, base, d);
        // The friend's redeclaration lookup runs now (spec/ast.md
        // §18.17.1).
        if let Some(d) = d {
            self.note_lookup_mark_at(d.name_loc(), true);
        }
        if let Some(d) = d {
            // A non-default `target_version` friend: clang crashes on a
            // definition and drops a later ordinary definition of the
            // function (src/fmv.rs; docs/status/deviations.md).
            let attrs: Vec<AttrId> = ds.attrs.iter().chain(&d.attrs).copied().collect();
            if let Some(at) = self.fmv_hidden_version(&attrs) {
                let msg = self.diag(DiagId::sema_fmv_hidden_member, at).arg(1u8);
                self.emit(msg);
            }
        }
        let friend = self.declare_friend(ds, base, d, friend_loc)?;
        if d.is_none()
            && let Some(id) = ds.friend_written_ref
        {
            if matches!(self.ast.written_refs.get(id).role, RefRole::Type | RefRole::Template) {
                self.ast.written_refs.set_role(id, RefRole::Elaborated);
                let has_udir_route = self.ast.written_refs.routes(id).iter().any(|r| {
                    matches!(
                        r.kind,
                        kiln_ast::written_refs::RouteKind::Ordinary { udir: Some(_), .. }
                    )
                });
                let row = self.ast.written_refs.get(id);
                if !has_udir_route
                    && row.found.is_none()
                    && row.qualifier.link() == kiln_ast::written_refs::QualLink::None
                {
                    self.ast.written_refs.clear_routes(id);
                }
            }
            self.ast.written_refs.set_declared(id, friend);
        }
        Some(friend)
    }

    /// One friend-type-specifier of a friend-type-specifier-list
    /// (`friend A, struct B, Ts...;`, [class.friend]/3, P2893), whose type
    /// is `base`; `ellipsis` is its `...`, making it a pack expansion
    /// ([temp.variadic]/5.6) that befriends each element when its class
    /// template is instantiated. A `...` after a type that names no pack
    /// is "pack expansion does not contain any unexpanded parameter
    /// packs" at the `...` (nothing is declared). Returns the `Friend`
    /// declaration.
    pub fn act_on_friend_type(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        ellipsis: Option<Loc>,
        friend_loc: Loc,
    ) -> Option<DeclId> {
        let base = match ellipsis {
            Some(at) if !self.is_error_type(base) && !self.has_unexpanded_pack(base) => {
                self.friend_tag = None;
                self.pending_friend_tag_binding = None;
                self.error(DiagId::sema_pack_expansion_without_packs, at);
                return None;
            }
            Some(_) if self.is_error_type(base) => base,
            Some(_) => self.ast.types.pack_expansion(base, None),
            None => base,
        };
        self.act_on_friend(ds, base, None, friend_loc)
    }

    /// `= default;` after the declarator of function `f`
    /// ([dcl.fct.def.default], spec/sema-class.md §4.4; WP-067a). `loc` is
    /// the `default` keyword.
    pub fn act_on_defaulted(&mut self, f: DeclId, loc: Loc) {
        self.no_builtin_defined(f, true);
        let first = self.ast.first(f);
        let fp = self.fp_pragma_state();
        let _ = self.special.fp_at_decl.insert(first, fp);
        self.defaulted_impl(f, loc);
    }

    /// Instantiation of an explicitly defaulted declaration from `pattern`
    /// (`Subst::fn_decl`, spec/sema-class.md §4.4, WP-5466): inherits
    /// `pattern`'s [`special::SpecialState::fp_at_decl`] rather than reading
    /// the ambient FP pragma state at the instantiation site.
    pub(crate) fn act_on_instantiated_defaulted(&mut self, f: DeclId, pattern: DeclId, loc: Loc) {
        self.no_builtin_defined(f, true);
        let first = self.ast.first(f);
        let pfirst = self.ast.first(pattern);
        if let Some(&fp) = self.special.fp_at_decl.get(&pfirst) {
            let _ = self.special.fp_at_decl.insert(first, fp);
        }
        self.defaulted_impl(f, loc);
    }

    /// `= delete;` / `= delete("msg");` after the declarator of function
    /// `f` ([dcl.fct.def.delete], spec/sema-class.md §4.4; WP-067a). `msg`
    /// is the C++26 string-literal message.
    pub fn act_on_deleted(&mut self, f: DeclId, loc: Loc, msg: Option<ExprId>) {
        self.no_builtin_defined(f, true);
        // clang's `SetDeclDeleted`: on a valid first declaration.
        if self.ast.prev(f).is_none() && !self.ast.decls.get(f).has(DeclFlags::INVALID) {
            self.check_deleted_main(f, loc);
        }
        self.deleted_impl(f, loc, msg);
    }

    /// The default argument `e` of parameter `p` ([dcl.fct.default]),
    /// write-once: called by the parser when it replays a saved one in a
    /// complete-class context (spec/sema-class.md §2.7, the parameter then
    /// carries `ParamData::DEFAULT_ARG_PENDING`); one parsed in place goes
    /// through [`Sema::act_on_param_default_init`]. WP-066b (temporaries in
    /// defaults: WP-067b).
    pub fn act_on_param_default_arg(&mut self, p: DeclId, e: ExprId, eq: Loc) {
        self.unparsed_default_args.remove(&p);
        // [temp.variadic]/12, as `act_on_param_default_init`.
        let at = self.begin_loc(e);
        let op = crate::templ::pack::PackOperand::Expr(e);
        if self.lambdas.is_empty() && self.diagnose_unexpanded_pack(op, "default argument", at) {
            self.invalidate(p);
            let _ = self.ast.decls.set_default_arg(p, e);
            return;
        }
        // [dcl.fct.default]/3: dropped from a parameter pack (`eq` is
        // the replayed `=`; invalid for an instantiated argument).
        let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        if eq.is_valid() && !self.has_errors_in(e) && self.reject_param_pack_default(pty, eq) {
            return;
        }
        // [dcl.fct.default]/1, as `act_on_param_default_init`.
        let ploc = self.ast.decls.get(p).loc();
        if eq.is_valid() {
            let param_perf = self.decl_type_performer(p);
            let param_place = param_perf.is_placed().then_some(param_perf);
            let collecting = self.push_attempt_collector();
            let bad =
                self.with_selection_place(param_place, |s| s.incomplete_class_rejected(pty, ploc));
            if collecting {
                let attempts = self.pop_attempt_collector();
                self.finish_param_default_attempts(Some(p), ploc, param_place, None, attempts);
            }
            if bad {
                self.invalidate(p);
                let _ = self.ast.decls.set_default_arg(p, e);
                return;
            }
        }
        self.attach_default_arg(p, e);
    }

    /// A call at `callee` to `f` that uses the default argument of `p`
    /// before its complete-class context was parsed ([class.mem.general]/7;
    /// clang `CheckCXXDefaultArgExpr`): "use of default argument to
    /// function ... that is declared later in class ...", noted at the
    /// argument. Returns true then.
    pub(crate) fn diagnose_unparsed_default_arg(
        &mut self,
        f: DeclId,
        p: DeclId,
        callee: ExprId,
    ) -> bool {
        let Some(&at) = self.unparsed_default_args.get(&p) else { return false };
        if self.ast.decls.param(p).is_none_or(|x| x.default_arg.is_some()) {
            return false;
        }
        let class = self.ast.decls.get(f).ctx().map(|c| self.decl_arg(c)).unwrap_or_default();
        let note = self.diag(DiagId::note_default_arg_declared_here, at);
        let fname = self.decl_arg(f);
        let msg = self
            .diag(DiagId::sema_default_arg_declared_later, self.begin_loc(callee))
            .arg(fname)
            .arg(class);
        self.emit(msg.with_note(note));
        true
    }

    /// The braced default argument `= { ... }` of parameter `p`
    /// ([dcl.fct.default]/1, [dcl.init.list]): copy-list-initializes
    /// the parameter's type, as one parsed in place does. Called by the
    /// parser for a replayed member function default argument, and by
    /// instantiation for a pattern's dependent braced default argument
    /// (WP-136). Write-once, like [`Sema::act_on_param_default_arg`].
    pub fn act_on_param_default_list(&mut self, p: DeclId, l: &crate::init::InitList) {
        self.unparsed_default_args.remove(&p);
        let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        if self.ast.types.is_dependent(pty) || self.init_list_type_dependent(l) {
            // Kept as written (clang's dependent `InitializationSequence`):
            // instantiation list-initializes the substituted type, as
            // `act_on_param_default_init` does for one parsed in place
            // (`const O (&)[N] = {}` binds to a `const O[N]`, WP-782).
            let e = self.dependent_init_list(l);
            self.note_default_init_full_expr();
            let e = self.act_on_full_expr(e);
            let _ = self.ast.decls.set_default_arg(p, e);
            return;
        }
        let loc = self.ast.decls.get(p).loc();
        let note = Some(self.param_decl_note(p));
        let param_perf = self.decl_type_performer(p);
        let param_place = param_perf.is_placed().then_some(param_perf);
        let collecting = self.push_attempt_collector();
        let e = self.with_selection_place(param_place, |s| {
            s.defer_default_arg_uses(|s| {
                let e = s.init_list_entity(pty, l, loc, crate::conv::ConvCtx::Argument, note);
                s.note_default_init_full_expr();
                s.act_on_full_expr(e)
            })
        });
        if collecting {
            let attempts = self.pop_attempt_collector();
            let udc = self.udc_performer_of_new_expr(e);
            self.finish_param_default_attempts(Some(p), loc, param_place, udc, attempts);
        }
        let _ = self.ast.decls.set_default_arg(p, e);
    }

    /// The replayed *noexcept-specifier* of member function `f`, whose
    /// type held `ExcSpec::Deferred(f)` and which sat in `unparsed_exc`
    /// (spec/sema-class.md §2.7; WP-066b). `spec` comes from
    /// [`Sema::act_on_noexcept_spec`] or
    /// [`Sema::act_on_dynamic_exception_spec`].
    pub fn act_on_exception_spec(&mut self, f: DeclId, spec: ExcSpec) {
        if self.is_static_method(f)
            && let ExcSpec::NoexceptExpr { expr, .. } = spec
        {
            let _ = self.check_this_in_static_exception_spec(expr);
        }
        self.set_member_exception_spec(f, spec);
    }

    /// Replays a late-parsed exception specification on friend declaration
    /// `fd` (whose target function, if any, is `f`, or `f == fd` when the
    /// friend target is a dependent type; WP-3784). Returns the declaration
    /// that owns the parsed specification (`f` when `f` had a deferred
    /// specification slot, else `fd`, whose `written_decl_type` keeps `spec`
    /// when it contains a written expression).
    pub fn act_on_friend_exception_spec(&mut self, fd: DeclId, f: DeclId, spec: ExcSpec) -> DeclId {
        if f != fd && self.set_member_exception_spec_applied(f, spec) {
            return f;
        }
        let target_decl = match self.ast.decls.friend_target(fd) {
            kiln_ast::decl::FriendTarget::Decl(t) => Some(t),
            kiln_ast::decl::FriendTarget::Type { .. } => None,
        };
        let Some(base_ty) = self
            .ast
            .decls
            .written_decl_type(fd)
            .or_else(|| match self.ast.decls.friend_target(fd) {
                kiln_ast::decl::FriendTarget::Type { ty, .. } => Some(ty),
                kiln_ast::decl::FriendTarget::Decl(t) => {
                    let t = self.pattern_of(t).unwrap_or(t);
                    self.ast.decls.get(t).ty()
                }
            })
            .filter(|&t| self.ast.types.is_function(t))
        else {
            return fd;
        };
        let nty = self.with_exc_spec(base_ty, spec);
        if target_decl.is_none() {
            self.ast.decls.set_ty(fd, nty);
        }
        if self.ast.types.has_written_exprs(nty)
            && !self.ast.decls.cold.written_decl_type.refine(fd, nty)
        {
            self.builder().set_written_decl_type(fd, nty);
        }
        // In a class template a friend that depends on none of its
        // parameters is compared too; the instantiation keeps its target.
        let dependent = matches!(
            spec,
            ExcSpec::Deferred(_)
                | ExcSpec::DependentNoexcept(_)
                | ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(_), .. }
        );
        if (!self.in_template() || !dependent && !self.ast.types.is_dependent(nty))
            && let Some(target) = target_decl
        {
            self.compare_friend_exc_spec(target, nty, self.ast.decls.get(fd).loc());
        }
        fd
    }

    /// [except.spec]/4: the exception specification of `ty`, the type a
    /// friend declaration at `loc` writes, against the one of the special
    /// member or function template specialization `target` it names. Any
    /// other function is compared as a redeclaration.
    pub(crate) fn compare_friend_exc_spec(&mut self, target: DeclId, ty: QualType, loc: Loc) {
        let kind = match self.kind_of(target) {
            DeclKind::CXXConstructor => friend::SpecialFriendKind::Ctor,
            DeclKind::CXXDestructor => friend::SpecialFriendKind::Dtor,
            DeclKind::CXXConversion => friend::SpecialFriendKind::Conversion,
            _ => {
                if self.is_function_spec(target) {
                    let _ = self.check_spec_exc_spec(target, ty, loc, None);
                }
                return;
            }
        };
        let _ = self.check_friend_exc_spec(target, kind, ty, loc);
    }

    /// Starts recording the first `this` used (the trailing return type
    /// of a member function declarator, parsed with `this` in scope as
    /// clang's `CXXThisScopeRAII` does whether or not the function is
    /// static, which only the declaration, or for an out-of-line
    /// definition the earlier one, says). Returns what
    /// [`Sema::act_on_end_this_watch`] restores.
    pub fn act_on_start_this_watch(&mut self) -> ThisWatch {
        std::mem::replace(&mut self.this_watch, ThisWatch::On(None))
    }

    /// Ends [`Sema::act_on_start_this_watch`]: the first `this` used, and
    /// whether it was implicit.
    pub fn act_on_end_this_watch(&mut self, saved: ThisWatch) -> Option<(Loc, bool)> {
        match std::mem::replace(&mut self.this_watch, saved) {
            ThisWatch::On(used) => used,
            ThisWatch::Off => None,
        }
    }

    /// Takes the `this` scopes of default member initializers and
    /// declarators and the watch for `this` for an instantiation context:
    /// a static member function's declarator watched for `this`
    /// ([expr.prim.this]/3) does not see the uses in what it instantiates,
    /// a class's members or a function's body (WP-1723).
    pub(crate) fn take_this_state(&mut self) -> (Vec<(DeclId, QualType)>, ThisWatch) {
        (std::mem::take(&mut self.nsdmi_this), std::mem::take(&mut self.this_watch))
    }

    /// Records a use of `this` at `loc` for an active watch.
    pub(crate) fn watch_this_use(&mut self, loc: Loc, implicit: bool) {
        if self.this_watch == ThisWatch::On(None) {
            self.this_watch = ThisWatch::On(Some((loc, implicit)));
        }
    }

    /// [expr.prim.this]/3: `this` shall not appear in the declaration of
    /// static member function `f` (clang
    /// `checkThisInStaticMemberFunctionType`, run once the declaration
    /// knows it is static, also for an out-of-line definition): the first
    /// `this`, written or implicit, in the trailing return type
    /// (`this_use`), then in a *noexcept-specifier* parsed in place (a
    /// deferred one is checked when replayed,
    /// [`Sema::act_on_exception_spec`]), then in the trailing
    /// *requires-clause*, gets `'this' cannot be implicitly used in a
    /// static member function declaration` (WP-1572).
    pub(crate) fn check_this_in_static_declarator(
        &mut self,
        f: DeclId,
        this_use: Option<(Loc, bool)>,
        requires: Option<ExprId>,
    ) {
        if !self.is_static_method(f) && !self.is_static_method(self.ast.first(f)) {
            return;
        }
        if let Some((loc, implicit)) = this_use {
            self.report_this_in_static_declarator(loc, implicit);
            return;
        }
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        if let Some(p) = self.ast.types.proto(ty)
            && let ExcSpec::NoexceptExpr { expr, .. } = self.ast.types.exc_spec(p)
            && self.check_this_in_static_exception_spec(expr)
        {
            return;
        }
        if let Some(r) = requires {
            let _ = self.check_this_in_static_exception_spec(r);
        }
    }

    /// `'this' cannot be [implicitly] used in a static member function
    /// declaration` at `loc` (repeated in each instantiation, as clang).
    pub(crate) fn report_this_in_static_declarator(&mut self, loc: Loc, implicit: bool) {
        let msg = self
            .diag(DiagId::sema_this_static_member_func, loc)
            .arg(u32::from(implicit))
            .per_instantiation();
        self.emit(msg);
    }

    /// [expr.prim.this]/3: `this` shall not appear in a static member
    /// function's declaration. Its replayed *noexcept-specifier* was
    /// parsed with `this` in scope (so a member named in it is found as
    /// `this->m`, clang's `CXXThisScopeRAII`), and the first `this`,
    /// written or implicit, is diagnosed: `'this' cannot be implicitly
    /// used in a static member function declaration` (clang
    /// `checkThisInStaticMemberFunctionExceptionSpec`).
    pub(crate) fn check_this_in_static_exception_spec(&mut self, e: ExprId) -> bool {
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if self.ast.exprs.get(x).kind() == ExprKind::CXXThisExpr {
                let implicit = self.ast.exprs.this_is_implicit(x);
                let loc = self.ast.exprs.get(x).loc();
                // Repeated in each instantiation of the class, as clang.
                let msg = self
                    .diag(DiagId::sema_this_static_member_func, loc)
                    .arg(u32::from(implicit))
                    .per_instantiation();
                self.emit(msg);
                return true;
            }
            let mut kids = self.ast.exprs.children(x, &self.ast.lists);
            kids.reverse();
            stack.extend(kids);
        }
        false
    }

    /// Before the replayed *noexcept-specifier* of member function `f` is
    /// parsed: `this` may appear in it, with `f`'s cv-qualifiers
    /// ([expr.prim.this]/2). A static member function's gets one too, as
    /// in clang, so that a member it names is diagnosed by
    /// [`Sema::act_on_exception_spec`] rather than as a call without an
    /// object. Returns whether a `this` scope was entered, for
    /// [`Sema::act_on_end_this_scope`].
    pub fn act_on_start_delayed_exception_spec(&mut self, f: DeclId) -> bool {
        if matches!(self.kind_of(f), DeclKind::Function | DeclKind::Friend) {
            return false;
        }
        if self.is_static_method(f) {
            return self.act_on_start_this_scope(true, kiln_ast::types::Quals::NONE);
        }
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        let quals = self
            .ast
            .types
            .proto(ty)
            .map_or(kiln_ast::types::Quals::NONE, |p| p.info().this_quals());
        self.act_on_start_this_scope(true, quals)
    }

    /// Starts the replay of a delayed *noexcept-specifier*. The parameter
    /// and complete-class scopes stay open for lookup. Set up `this`
    /// there, then enter the function's declaration context so its
    /// exception specifier and body share a closure numbering stream.
    pub fn act_on_start_delayed_noexcept_replay(&mut self, f: DeclId) -> (DeclId, bool) {
        let this = self.act_on_start_delayed_exception_spec(f);
        let saved = self.ctx;
        // A dependent friend can have a type target instead of a function.
        if self.kind_of(f).is_function() {
            self.ctx = f;
        }
        (saved, this)
    }

    /// Restores the class context after parsing the member's exception spec.
    pub fn act_on_end_delayed_noexcept_replay(&mut self, (saved, this): (DeclId, bool)) {
        self.ctx = saved;
        self.act_on_end_this_scope(this);
    }

    /// The replayed default member initializer of `field`
    /// ([class.mem.general]/11, spec/sema-class.md §2.7): `this` is usable
    /// and the initializer is its own full-expression. WP-066b (temporaries
    /// WP-067b).
    pub fn act_on_field_init(&mut self, field: DeclId, init: Initializer) {
        // [temp.variadic]/12: "initializer contains unexpanded parameter
        // pack", at the `{` of a braced one; the field becomes invalid
        // (clang's `ActOnFinishCXXInClassMemberInitializer`).
        let (es, at) = match &init {
            Initializer::Expr(e) => (vec![*e], None),
            Initializer::Paren(es, l, _) => (es.clone(), Some(*l)),
            Initializer::List(l) => (Self::list_exprs(l), Some(l.lbrace)),
        };
        if es.iter().any(|&e| self.diagnose_unexpanded_written(e, "initializer", at)) {
            self.act_on_failed_field_init(field);
            return;
        }
        let fty = self.ast.decls.get(field).ty().unwrap_or(QualType::ERROR);
        let loc = match &init {
            Initializer::Expr(e) => self.begin_loc(*e),
            // clang's in-class initializer kind is at the initializer.
            Initializer::List(l) => l.lbrace,
            Initializer::Paren(..) => self.ast.decls.get(field).loc(),
        };
        // `= {..}` is copy-list-initialization, `{..}` direct
        // ([dcl.init.general]/15; the style is kept on the field).
        let direct = match &init {
            Initializer::Expr(_) => false,
            Initializer::Paren(..) => true,
            Initializer::List(_) => self
                .ast
                .decls
                .field(field)
                .is_some_and(|f| f.init_style() == kiln_ast::decl::InitStyle::List),
        };
        if self.is_error_type(fty) {
            if let Initializer::Expr(e) = init {
                self.act_on_full_expr(e);
            }
        } else if let Initializer::List(l) = &init
            && (self.ast.types.is_dependent(fty) || self.init_list_type_dependent(l))
        {
            // Initialized when the class is instantiated ([temp.dep.expr]),
            // the list kept as written (as for a variable).
            let e = self.dependent_init_list(l);
            let e = self.act_on_full_expr(e);
            let _ = self.ast.decls.set_field_init(field, e);
        } else {
            let place = self.decl_type_performer(field);
            let e = self.with_selection_place(Some(place), |s| {
                s.with_init_entity(crate::init::entity::MEMBER, |s| {
                    s.perform_init(fty, init, loc, direct)
                })
            });
            self.check_bit_field_init(field, e, loc);
            self.note_default_init_full_expr();
            let e = self.act_on_full_expr(e);
            // clang `ActOnFinishCXXInClassMemberInitializer`: a field whose
            // initializer failed is invalid, so no use of it (a
            // constructor, aggregate initialization, an instantiation)
            // reports again.
            if self.is_err_expr(e) {
                self.invalidate(field);
            }
            let _ = self.ast.decls.set_field_init(field, e);
        }
        self.module_field_init_exposures(field);
        if self.nsdmi_this.last().is_some_and(|&(f, _)| f == field) {
            self.nsdmi_this.pop();
        }
        self.end_odr_dmi(field);
    }

    /// Ends a failed default member initializer. Later constructor and
    /// aggregate recovery can distinguish it from a pending initializer.
    pub fn act_on_failed_field_init(&mut self, field: DeclId) {
        if self.nsdmi_this.last().is_some_and(|&(f, _)| f == field) {
            self.nsdmi_this.pop();
        }
        self.end_odr_dmi(field);
        self.invalidate(field);
    }

    /// Before the replayed default member initializer of `field` is
    /// parsed (spec/sema-class.md §2.7): `this` has type `C*`
    /// ([expr.prim.this]/2).
    pub fn act_on_start_field_init(&mut self, field: DeclId) {
        self.note_init_fp(field);
        let class = self.ast.decls.get(field).ctx().unwrap_or(self.ctx);
        let t = self.this_class_type(class);
        let p = self.ast.types.pointer_to(t);
        self.nsdmi_this.push((field, p));
        self.begin_odr_dmi(field);
    }

    /// After the outermost class `r` (not nested in a class being defined)
    /// and all its complete-class contexts are parsed (spec/sema-class.md
    /// §2.1 step 6; WP-066b/067a): resolves the deferred exception
    /// specifications of explicitly defaulted members and runs clang's
    /// `ActOnFinishCXXNonNestedClass` checks.
    pub fn act_on_finish_class_contexts(&mut self, r: DeclId) {
        self.act_on_virtual_class_contexts(r, 0);
    }

    /// Re-enters the scope of class `r` to replay its saved complete-class
    /// contexts after the outermost class's `}` (spec/sema-class.md §2.7,
    /// clang `ActOnStartDelayedMemberDeclarations`). Returns the previous
    /// context for [`Sema::act_on_finish_delayed_class`]; nests for nested
    /// classes.
    pub fn act_on_start_delayed_class(&mut self, r: DeclId) -> DeclId {
        let prev = self.ctx;
        self.scopes.push(Scope::new(ScopeKind::Record, Some(r)));
        self.ctx = r;
        prev
    }

    /// Leaves the scope entered by [`Sema::act_on_start_delayed_class`],
    /// restoring `prev_ctx`.
    pub fn act_on_finish_delayed_class(&mut self, r: DeclId, prev_ctx: DeclId) {
        if self.scopes.last().is_some_and(|s| s.kind == ScopeKind::Record && s.entity == Some(r)) {
            self.scopes.pop();
        }
        self.ctx = prev_ctx;
    }

    /// The body of function `f` defined in a class is saved for replay
    /// after the outermost class ([class.mem.general]/7): `f` will be a
    /// definition (`Sema::delayed_bodies`).
    pub fn act_on_delayed_body(&mut self, f: DeclId) {
        self.delayed_bodies.insert(f);
    }

    /// Re-enters the parameter scope of member function `f` to replay its
    /// default arguments and *noexcept-specifier* (spec/sema-class.md §2.7,
    /// clang `ActOnReenterCXXMethodParameter`): the earlier parameters are
    /// visible ([basic.scope.param]). Paired with
    /// [`Sema::act_on_finish_delayed_method`].
    pub fn act_on_start_delayed_method(&mut self, f: DeclId) {
        self.act_on_start_delayed_method_params(f, &[]);
    }

    /// Like [`Sema::act_on_start_delayed_method`], falling back to
    /// `extra_params` when `f` has no function payload (such as a
    /// `FriendTarget::Type` friend declaration replaying its late
    /// `noexcept` or contract specifier; WP-3784).
    pub fn act_on_start_delayed_method_params(&mut self, f: DeclId, extra_params: &[DeclId]) {
        self.scopes.push(Scope::new(ScopeKind::Prototype, None));
        let params: Vec<DeclId> = self.ast.decls.function(f).map_or_else(
            || extra_params.to_vec(),
            |x| self.ast.lists.iter::<DeclId>(x.params).collect(),
        );
        for p in params {
            if let Some(sym) = self.ast.decls.get(p).name().as_ident() {
                self.push_local(sym, p);
            }
        }
    }

    /// Leaves the scope entered by [`Sema::act_on_start_delayed_method`].
    pub fn act_on_finish_delayed_method(&mut self, f: DeclId) {
        let _ = f;
        if self.scopes.last().is_some_and(|s| s.kind == ScopeKind::Prototype) {
            self.scopes.pop();
        }
    }

    /// Temporarily enters namespace `ns` for unqualified lookup while
    /// replaying a namespace-qualified friend's late-parsed noexcept-specifier
    /// ([basic.lookup.unqual]/6), keeping `self.ctx` on the befriending class
    /// so its private and later-declared members remain accessible.
    pub fn act_on_enter_friend_ns_scope(&mut self, ns: DeclId) -> bool {
        if self.kind_of(ns) != DeclKind::Namespace || self.encloses(ns, self.ctx) {
            return false;
        }
        self.scopes.push(Scope::new(ScopeKind::Namespace, Some(ns)));
        true
    }

    /// Leaves the namespace scope pushed by
    /// [`Sema::act_on_enter_friend_ns_scope`].
    pub fn act_on_exit_friend_ns_scope(&mut self, entered: bool) {
        if entered && self.scopes.last().is_some_and(|s| s.kind == ScopeKind::Namespace) {
            self.scopes.pop();
        }
    }

    /// `this` at `loc` ([expr.prim.this], spec/sema-class.md §2.5;
    /// WP-066b).
    pub fn act_on_this(&mut self, loc: Loc) -> ExprId {
        if let Some(t) = self.current_this() {
            self.watch_this_use(loc, false);
            self.note_this_use(loc);
            self.build_this(t, false, loc)
        } else {
            let explicit_obj = self.func.as_ref().is_some_and(|f| self.has_explicit_object(f.decl));
            let id = if explicit_obj {
                DiagId::sema_explicit_object_this
            } else {
                DiagId::sema_this_outside_member
            };
            self.error(id, loc);
            self.act_on_error_expr(&[], loc)
        }
    }

    /// The implicit object of a member named without `this->` at `loc`
    /// (`X::~X()` in a member function): `this`, marked implicit as
    /// clang's is.
    pub fn act_on_implicit_this(&mut self, loc: Loc) -> ExprId {
        match self.current_this() {
            Some(t) => {
                self.watch_this_use(loc, true);
                self.note_this_use(loc);
                self.build_this(t, true, loc)
            }
            None => self.act_on_this(loc),
        }
    }

    /// Whether a member access into class `r` may treat it as complete
    /// although it is still being defined: `this` may appear here outside
    /// a member function body (a trailing return type or
    /// noexcept-specifier, [expr.prim.this]/2) and `r` is being defined
    /// (clang `isThisOutsideMemberFunctionBody`). Elsewhere before the
    /// class's `}` (a member's type, a static member's initializer, an
    /// array bound), [expr.ref]/4 needs a complete class:
    /// `member access into incomplete type`. A member function template's
    /// signature substituted for a call (deduction) is such a place too,
    /// also a static one's (clang `SubstFunctionType` sets the `this` type
    /// for every method), and a class whose definition the instantiation
    /// context set aside ([`Sema::suspended_defining`]) is still being
    /// defined: `decltype(f(0))` in `C` deduces `f`'s trailing
    /// `decltype(declval<U const&>().m())` with `U = C` (WP-1722).
    pub(crate) fn this_outside_member_body(&self, r: DeclId) -> bool {
        let first = self.ast.first(r);
        let this_scope = !self.nsdmi_this.is_empty()
            || self.func.as_ref().is_some_and(|f| f.this_override.is_some())
            || self.in_member_template_signature();
        this_scope
            && self
                .defining
                .iter()
                .chain(&self.suspended_defining)
                .any(|&d| self.ast.first(d) == first)
    }

    /// Whether the innermost instantiation frame substitutes arguments
    /// into the signature of a member function template
    /// ([temp.deduct.general]/5, [temp.arg.explicit]).
    fn in_member_template_signature(&self) -> bool {
        self.inst.stack.frames.last().is_some_and(|f| {
            matches!(
                f.kind,
                crate::templ::stack::FrameKind::DeducedArgSubstitution
                    | crate::templ::stack::FrameKind::ExplicitArgSubstitution
            ) && self
                .ast
                .decls
                .get(f.entity)
                .ctx()
                .is_some_and(|c| self.kind_of(c) == DeclKind::CXXRecord)
        })
    }

    /// The type of `this` where an expression is being analysed, if
    /// `this` may appear there ([expr.prim.this]/2-3).
    pub(crate) fn current_this(&self) -> Option<QualType> {
        let t = if let Some(t) = self.func.as_ref().and_then(|f| f.this_override) {
            Some(t)
        } else if let Some(&(_, t)) = self.nsdmi_this.last() {
            Some(t)
        } else {
            self.func.as_ref().and_then(|f| f.this_ty)
        };
        // [expr.prim.this]/2: a pointer to const in a contract predicate.
        if self.contract_ctx.is_empty() { t } else { t.map(|t| self.contract_this(t)) }
    }

    /// Runs `build` with `ast.templates.dependent_depth` set to match
    /// whether `class` carries [`DeclFlags::DEPENDENT_CTX`], then restores
    /// the ambient depth.
    ///
    /// An implicit member of `class` (and its parameters) is in a
    /// dependent context exactly when `class` is ([temp.dep]/1, WP-335,
    /// WP-5466): the first use of a non-template class or concrete
    /// specialization may sit inside a template definition
    /// (`dependent_depth > 0`), and must not stamp `DEPENDENT_CTX` onto
    /// the member or its parameters.
    pub(crate) fn with_class_dependence<R>(
        &mut self,
        class: DeclId,
        build: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let dep = self.ast.decls.get(class).has(DeclFlags::DEPENDENT_CTX);
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = if dep { saved.max(1) } else { 0 };
        let r = build(self);
        self.ast.templates.dependent_depth = saved;
        r
    }

    /// Declares an implicit member of class `h.ctx` following that class's
    /// [`DeclFlags::DEPENDENT_CTX`] ([temp.dep]/1, WP-335, WP-5466), builds
    /// its parameters under the same dependence via `make_params`, and
    /// records [`special::SpecialState::fp_at_decl`] from the ambient FP
    /// pragma state when the class is not dependent (WP-1808).
    pub(crate) fn declare_implicit_member(
        &mut self,
        h: DeclHead,
        kind: DeclKind,
        ty: QualType,
        spec: FnSpec,
        make_params: impl FnOnce(&mut Self, DeclId) -> Vec<DeclId>,
    ) -> DeclId {
        let fp = (!self.ast.decls.get(h.ctx).has(DeclFlags::DEPENDENT_CTX))
            .then(|| self.fp_pragma_state());
        self.declare_implicit_member_with_fp(h, kind, ty, spec, fp, make_params)
    }

    /// Like [`Self::declare_implicit_member`], but records an explicit
    /// [`special::SpecialState::fp_at_decl`] value (`None` records nothing)
    /// instead of reading the ambient FP pragma state.
    pub(crate) fn declare_implicit_member_with_fp(
        &mut self,
        h: DeclHead,
        kind: DeclKind,
        ty: QualType,
        spec: FnSpec,
        fp: Option<kiln_ast::fp::FpOverride>,
        make_params: impl FnOnce(&mut Self, DeclId) -> Vec<DeclId>,
    ) -> DeclId {
        let class = h.ctx;
        self.with_class_dependence(class, |s| {
            let f = s.builder().append_implicit_member(h, kind, ty, spec);
            if let Some(fp) = fp {
                let _ = s.special.fp_at_decl.insert(f, fp);
            }
            let ps = make_params(s, f);
            if !ps.is_empty() {
                let _ = s.builder().set_params(f, &ps);
            }
            f
        })
    }
}

/// A watch for uses of `this` while a declarator part is parsed or
/// substituted ([`Sema::act_on_start_this_watch`]): off, or on with the
/// first use (its location, and whether it was implicit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThisWatch {
    #[default]
    Off,
    On(Option<(Loc, bool)>),
}
