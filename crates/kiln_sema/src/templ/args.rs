//! Template argument checking and conversion ([temp.arg]; spec/sema-
//! templates.md §3): kind checks, converted constant expressions for
//! non-type parameters, default arguments, packs, and the multi-level
//! argument lists the substituter consults (§5.1).

use kiln_ast::decl::DeclKind;
use kiln_ast::ids::{ArgListId, TemplateNameId};
use kiln_ast::types::{ArgView, TemplateArg, TemplateName, TypeFlags, TypeView};
use kiln_ast::written_refs::{RootSlot, SubstDelegation, SubstKind};
use kiln_ast::{DeclId, ExprId, QualType, RawId};
use kiln_diag::DiagId;
use kiln_oven::EvalContext;
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::conv::{self, ConvCtx, FirstStep, SecondStep, StandardConversion};
use crate::overload::Ics;
use crate::overload::address::AddrCtx;
use crate::templ::stack::FrameKind;
use crate::templ::subst::Substituter;
use crate::templ::written::WrittenScope;

/// The converted arguments of a template-id (§3.1): `sugared` keeps the
/// arguments as written (types with their sugar; non-type arguments as
/// values), `canonical` is its canonical list (the specialization key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConvertedArgs {
    /// One argument per parameter (a trailing pack is one `Pack`).
    pub sugared: ArgListId,
    /// `types.canonical_args(sugared)`.
    pub canonical: ArgListId,
    /// A converted non-type argument designates a templated entity. The
    /// template-id is dependent and does not name a specialization yet.
    pub(crate) by_address: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct CheckedArg {
    pub(crate) arg: TemplateArg,
    pub(crate) by_address: bool,
}

impl CheckedArg {
    fn ordinary(arg: TemplateArg) -> Self {
        Self { arg, by_address: false }
    }

    pub(super) fn for_deduction(self, sema: &Sema<'_, '_>, tmpl: DeclId, loc: Loc) -> TemplateArg {
        assert!(
            !self.by_address,
            "explicit argument {:?} of {} at {loc:?} needs dependent template-id formation",
            self.arg,
            sema.decl_name(tmpl),
        );
        self.arg
    }

    fn accumulate(self, by_address: &mut bool) -> TemplateArg {
        *by_address |= self.by_address;
        self.arg
    }
}

/// What a template parameter level does under substitution (§5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum LevelMode {
    /// The level's parameters are replaced by `args`.
    Substitute,
    /// The level's parameters stay parameters, renumbered to the depth
    /// they have once the substituted levels are gone (a member template
    /// of a class template specialization).
    Retain,
}

/// One template parameter level (§5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct Level {
    /// The level's arguments ([`ArgListId::EMPTY`] for a retained level).
    pub args: ArgListId,
    /// The template (or specialization) the level belongs to; the
    /// `associated` decl of the `SubstTemplateTypeParmType`s it produces.
    pub assoc: DeclId,
    /// Substitute or retain.
    pub mode: LevelMode,
}

/// What a parameter at `(depth, index)` becomes (§5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgLookup {
    /// Its argument.
    Arg(TemplateArg),
    /// It stays a parameter, at this new depth.
    Retain(u16),
    /// The level is substituted but has no argument at `index` (an
    /// error already diagnosed while checking the arguments).
    Missing,
}

/// The template arguments of every enclosing level, outermost first,
/// indexed by depth (clang's `MultiLevelTemplateArgumentList`, §5.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct MultiLevelArgs {
    /// `levels[d]` is depth `d`.
    pub levels: Vec<Level>,
}

impl MultiLevelArgs {
    /// No levels: substitution is the identity.
    pub fn new() -> Self {
        MultiLevelArgs::default()
    }

    /// A single substituted level at depth 0.
    pub fn single(args: ArgListId, assoc: DeclId) -> Self {
        MultiLevelArgs { levels: vec![Level { args, assoc, mode: LevelMode::Substitute }] }
    }

    /// Adds the next (inner) level.
    pub fn push(&mut self, args: ArgListId, assoc: DeclId, mode: LevelMode) {
        self.levels.push(Level { args, assoc, mode });
    }

    /// The number of levels.
    pub fn depth(&self) -> usize {
        self.levels.len()
    }

    /// The number of substituted levels.
    pub fn substituted(&self) -> usize {
        self.levels.iter().filter(|l| l.mode == LevelMode::Substitute).count()
    }

    /// The level at `depth`, if any.
    pub fn level(&self, depth: u16) -> Option<&Level> {
        self.levels.get(usize::from(depth))
    }

    /// The new depth of a parameter at `depth` that is not substituted:
    /// `depth` minus the substituted levels outside it.
    pub fn retained_depth(&self, depth: u16) -> u16 {
        let k = self
            .levels
            .iter()
            .take(usize::from(depth))
            .filter(|l| l.mode == LevelMode::Substitute)
            .count();
        depth.saturating_sub(u16::try_from(k).unwrap_or(u16::MAX))
    }

    /// What the parameter at `(depth, index)` becomes, reading element
    /// `i` of an argument list `l` through `arg(l, i)`.
    pub fn lookup(
        &self,
        depth: u16,
        index: u16,
        arg: impl Fn(ArgListId, usize) -> Option<TemplateArg>,
    ) -> ArgLookup {
        match self.level(depth) {
            Some(l) if l.mode == LevelMode::Substitute => {
                match arg(l.args, usize::from(index)) {
                    // Not yet deduced (explicit arguments substituted before
                    // deduction, §6.1 step 1): the parameter stays.
                    Some(a) if matches!(a.view(), ArgView::Null) => {
                        ArgLookup::Retain(self.retained_depth(depth))
                    }
                    Some(a) => ArgLookup::Arg(a),
                    None => ArgLookup::Missing,
                }
            }
            _ => ArgLookup::Retain(self.retained_depth(depth)),
        }
    }
}

/// The `%select` index of a template's kind in
/// `sema_template_arg_list_different_arity`.
fn template_kind_select(k: DeclKind) -> u32 {
    match k {
        DeclKind::ClassTemplate => 0,
        DeclKind::FunctionTemplate => 1,
        DeclKind::VarTemplate => 2,
        DeclKind::TypeAliasTemplate => 3,
        DeclKind::TemplateTemplateParm => 4,
        DeclKind::Concept => 5,
        _ => 6,
    }
}

impl Sema<'_, '_> {
    /// `args` with each merely instantiation-dependent argument (not
    /// dependent: `TC<N>` with `N` a constant local of a function
    /// template) replaced by its canonical form: a specialization is
    /// shared by every use with the same canonical arguments (§3.1), so
    /// sugar naming one function template's locals must not reach the
    /// declaration another use finds (clang builds a specialization from
    /// its canonical converted arguments).
    pub(crate) fn settle_inst_sugar(&mut self, args: ArgListId) -> ArgListId {
        let only_inst = |f: TypeFlags| {
            f.intersects(TypeFlags::INSTANTIATION_DEPENDENT) && !f.intersects(TypeFlags::DEPENDENT)
        };
        if !only_inst(self.ast.types.arg_list_flags(args))
            && !self.ast.types.args(args).iter().any(|&a| only_inst(self.ast.types.arg_flags(a)))
        {
            return args;
        }
        let out: Vec<TemplateArg> = self
            .ast
            .types
            .args(args)
            .iter()
            .map(|&a| {
                if only_inst(self.ast.types.arg_flags(a)) {
                    self.ast.types.canonical_arg(a)
                } else {
                    a
                }
            })
            .collect();
        self.ast.types.arg_list(&out)
    }

    /// The parameter that supplies the default, including defaults inherited
    /// from an earlier redeclaration. Its written `=` bounds occurrences,
    /// and its region describes the default of an instantiated member.
    pub(crate) fn written_default_param(&self, tmpl: DeclId, p: DeclId) -> DeclId {
        use kiln_ast::written_refs::WrittenRefs;

        let ast = &self.ast;
        if !ast.written_refs.has_pattern_nodes() && !ast.written_refs.subst_keys_on() {
            return p;
        }
        let p = WrittenRefs::subst_written_decl(ast, p);
        if let Some(&owner) = ast.templates.inherited_defaults.get(p) {
            return owner;
        }
        if ast.templates.defaults.get(p).is_some() || self.templ.default_locs.contains_key(&p) {
            return p;
        }
        let tmpl = WrittenRefs::subst_written_decl(&self.ast, tmpl);
        let Some(pat) = self.pattern_of(tmpl) else { return p };
        let lists: Vec<Vec<DeclId>> = self
            .ast
            .redecls_of(pat)
            .filter_map(|x| self.ast.described_template(x))
            .map(|x| self.template_params(x))
            .collect();
        let Some(i) = lists.iter().find_map(|l| l.iter().position(|&x| x == p)) else { return p };
        lists
            .iter()
            .filter_map(|l| l.get(i).copied())
            .find(|&o| ast.templates.defaults.get(o).is_some())
            .unwrap_or(p)
    }

    /// The parameters of template `tmpl`, in order.
    pub(crate) fn template_params(&self, tmpl: DeclId) -> Vec<DeclId> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("template_params");
        let Some(info) = self.ast.template_info(tmpl).copied() else { return Vec::new() };
        let l = *self.ast.templates.param_list(info.params);
        self.ast.lists.iter::<DeclId>(l.params).collect()
    }

    /// [`Self::template_params`] into `out` (cleared first).
    pub(crate) fn template_params_into(&self, tmpl: DeclId, out: &mut Vec<DeclId>) {
        out.clear();
        if let Some(info) = self.ast.template_info(tmpl) {
            let l = *self.ast.templates.param_list(info.params);
            out.extend(self.ast.lists.iter::<DeclId>(l.params));
        }
    }

    /// The number of `tmpl`'s parameters ([`Self::template_params`]'s
    /// length, without collecting them).
    pub(crate) fn template_param_count(&self, tmpl: DeclId) -> usize {
        self.ast
            .template_info(tmpl)
            .map_or(0, |i| self.ast.lists.get(self.ast.templates.param_list(i.params).params).len())
    }

    /// The depth of `tmpl`'s parameters.
    pub(crate) fn template_param_depth(&self, tmpl: DeclId) -> u16 {
        self.ast.template_info(tmpl).map_or(0, |i| self.ast.templates.param_list(i.params).depth)
    }

    /// Checks the written arguments of the template-id `tmpl<written>`
    /// against its parameters and converts them ([temp.arg]/1, §3.2):
    /// arity, argument kinds, non-type arguments as converted constant
    /// expressions ([temp.arg.nontype]/2), default arguments
    /// ([temp.arg.general]/9) and the trailing pack. `arg_locs[i]` is
    /// where written argument `i` starts (diagnostics point there, as
    /// clang's do); `loc` is the template name. `Err` after a
    /// diagnostic.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub fn check_template_args(
        &mut self,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<ConvertedArgs, ()> {
        let saved = self.inst.template_id_loc.replace(loc);
        // A template-id an instantiation forms has no recorded locations:
        // an expression argument is located at its (substituted)
        // expression, as clang's `TemplateArgumentLoc` of the transformed
        // argument; any other at the template name.
        let substituted: Vec<Loc> = if arg_locs.is_empty() {
            written.iter().map(|&a| self.substituted_arg_loc(a, loc)).collect()
        } else {
            Vec::new()
        };
        let conv = self.enter_conv_spelling(tmpl, arg_locs.is_empty());
        let arg_locs = if arg_locs.is_empty() { &substituted[..] } else { arg_locs };
        // The head's bit (spec/ast.md §18.14.11, WP-5106).
        self.note_class_template_head_bit(tmpl);
        let r = self.check_template_args_at(tmpl, written, arg_locs, loc);
        self.templ.conv_done = std::mem::replace(&mut self.templ.conv_spelling, conv);
        if let (Ok(c), Some(d)) = (&r, self.templ.conv_done.as_mut()) {
            d.args = c.sugared;
        }
        self.inst.template_id_loc = saved;
        if r.is_err() {
            self.discard_resolved_nttp_exprs(written);
        }
        r
    }

    /// Starts the spelling context of converting `tmpl`'s template-id
    /// (spec/ast.md §18.14.13, WP-5118); returns the enclosing one, which
    /// the caller restores.
    pub(crate) fn enter_conv_spelling(
        &mut self,
        tmpl: DeclId,
        formed: bool,
    ) -> Option<crate::templ::ConvSpelling> {
        let template = self.ast.first(tmpl);
        let c = crate::templ::ConvSpelling {
            template,
            written: usize::MAX,
            formed,
            args: ArgListId::EMPTY,
        };
        self.templ.conv_spelling.replace(c)
    }

    /// Runs `f` as the conversion of an argument list of `tmpl` that is
    /// not a template-id's own conversion (a function template's
    /// explicitly specified arguments, a concept-id a normalized
    /// constraint maps): the `NttpType` keys it opens spell their prior
    /// arguments as written (or `formed`), up to a default taken
    /// ([`Self::note_conv_default`]), §18.14.13.
    pub(crate) fn with_conv_spelling<T>(
        &mut self,
        tmpl: DeclId,
        formed: bool,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let saved = self.enter_conv_spelling(tmpl, formed);
        let r = f(self);
        self.templ.conv_spelling = saved;
        r
    }

    /// The conversion takes a default at converted position `at`: the
    /// positions from there on were not written.
    pub(crate) fn note_conv_default(&mut self, at: usize) {
        if let Some(c) = self.templ.conv_spelling.as_mut() {
            c.written = c.written.min(at);
        }
    }

    /// The spelling of a `DefaultArg` or `NttpType` key of `tmpl` opened
    /// with prior arguments `prior` by the innermost conversion
    /// (§18.14.13): how many of them were written, and whether the
    /// template-id was formed. `None` outside a conversion of `tmpl`.
    pub(crate) fn conv_prior_spelling(&self, tmpl: DeclId, prior: usize) -> Option<(usize, bool)> {
        let c = self.templ.conv_spelling?;
        (c.template == self.ast.first(tmpl)).then_some((c.written.min(prior), c.formed))
    }

    /// Where a template argument with no recorded location starts: an
    /// expression argument's begin location, else `loc`.
    fn substituted_arg_loc(&self, a: TemplateArg, loc: Loc) -> Loc {
        match a.view() {
            ArgView::Expr { expr, .. } => {
                let b = self.begin_loc(expr);
                if b.is_valid() { b } else { loc }
            }
            _ => loc,
        }
    }

    fn check_template_args_at(
        &mut self,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<ConvertedArgs, ()> {
        let head = self.head_template(tmpl);
        let tmpl = self.ast.first(tmpl);
        let params = self.template_params(head);
        let depth = self.template_param_depth(head);
        let mut out: Vec<TemplateArg> = Vec::with_capacity(params.len());
        let arg_loc = |i: usize| arg_locs.get(i).copied().unwrap_or(loc);
        // The `>` of the template-id as written, when this is its check
        // (clang `TemplateArgumentListInfo::getRAngleLoc`); the template
        // name otherwise.
        let r_angle = match self.templ.r_angle.take() {
            Some((first, r)) if first == arg_locs.first().copied() => r,
            _ => loc,
        };
        let mut wi = 0usize;
        let mut open_expansion = false;
        let mut by_address = false;
        // `out` with each argument kept as written only for its
        // instantiation-dependence converted, once there is one:
        // the canonical list, and the prior arguments a later default is
        // substituted with (`A = mx<L>::value` after `L = sizeof(member)`
        // names `mx<32>::value`, not a dependent `mx<sizeof(member)>`).
        let mut canon: Option<Vec<TemplateArg>> = None;
        for &p in &params {
            if let Some(tys) = self.expanded_pack_types(p) {
                // An expanded parameter pack takes one argument per
                // element type ([temp.variadic]/5); a pack expansion
                // argument takes the rest, checked once substituted.
                let mut elems = Vec::new();
                let mut open = false;
                let mut taken = 0usize;
                while wi < written.len() && (open || taken < tys.len()) {
                    open |= self.is_pack_expansion_arg(written[wi]);
                    let at = arg_loc(wi);
                    let ty = tys.get(taken).copied().filter(|_| !open);
                    taken += 1;
                    // The first failing argument ends the check (clang's
                    // `CheckTemplateArgumentList`).
                    let checked =
                        self.check_expanded_pack_arg(tmpl, depth, p, written[wi], at, &out, ty)?;
                    elems.push(checked.accumulate(&mut by_address));
                    wi += 1;
                }
                open_expansion |= open;
                if !open && taken < tys.len() {
                    self.diag_template_arity(tmpl, false, loc);
                    return Err(());
                }
                let l = self.ast.types.arg_list(&elems);
                push_arg(&mut out, &mut canon, TemplateArg::pack(l));
                continue;
            }
            let pack = self.ast.template_parm(p).is_some_and(|x| x.pack);
            if pack {
                let mut elems = Vec::new();
                while wi < written.len() {
                    let checked =
                        self.check_template_arg(tmpl, depth, p, written[wi], arg_loc(wi), &out)?;
                    elems.push(checked.accumulate(&mut by_address));
                    wi += 1;
                }
                let l = self.ast.types.arg_list(&elems);
                push_arg(&mut out, &mut canon, TemplateArg::pack(l));
                continue;
            }
            if wi < written.len() {
                // An expansion for a non-pack parameter also covers the
                // later ones: no defaults (clang `PackExpansionIntoNonPack`).
                open_expansion |= self.is_pack_expansion_arg(written[wi]);
                let checked =
                    self.check_template_arg(tmpl, depth, p, written[wi], arg_loc(wi), &out)?;
                let mut a = checked.accumulate(&mut by_address);
                if let (true, ArgView::Expr { expr, .. }) =
                    (self.inst_dependent_nttp_arg(p, a), a.view())
                {
                    let c = canon.get_or_insert_with(|| out.clone());
                    let checked = self.convert_nttp_arg(tmpl, depth, p, expr, arg_loc(wi), c)?;
                    let v = checked.accumulate(&mut by_address);
                    if checked.by_address {
                        a = v;
                    }
                    c.push(v);
                } else if let Some(c) = canon.as_mut() {
                    c.push(a);
                }
                out.push(a);
                wi += 1;
                continue;
            }
            // After a pack expansion argument the remaining parameters'
            // arguments are known only once it is substituted.
            if open_expansion {
                break;
            }
            let Some(def) = self.template_default(p) else {
                self.diag_template_arity(tmpl, false, loc);
                return Err(());
            };
            let prior = canon.as_deref().unwrap_or(&out);
            let checked =
                self.checked_default_template_arg(tmpl, depth, p, def, loc, r_angle, prior)?;
            let a = checked.accumulate(&mut by_address);
            push_arg(&mut out, &mut canon, a);
        }
        if wi < written.len() {
            self.diag_template_arity(tmpl, true, loc);
            return Err(());
        }
        let sugared = self.ast.types.arg_list(&out);
        let Some(canon) = canon else {
            let canonical = self.ast.types.canonical_args(sugared);
            return Ok(ConvertedArgs { sugared, canonical, by_address });
        };
        // The canonical argument is the value ([temp.arg.nontype]/2; clang
        // converts an argument that is not value-dependent), so
        // `enable_if<sizeof(first_t<int, decltype(T::x)>) == 4>` names
        // `enable_if<true>`; the written form is what substitution
        // re-checks ([temp.deduct.general]/8).
        let canon = self.ast.types.arg_list(&canon);
        let canonical = self.ast.types.canonical_args(canon);
        Ok(ConvertedArgs { sugared, canonical, by_address })
    }

    /// Whether checked argument `a` for parameter `p` is a non-type
    /// argument kept as written although not value-dependent: it is
    /// instantiation-dependent through a type or qualifier.
    fn inst_dependent_nttp_arg(&self, p: DeclId, a: TemplateArg) -> bool {
        let ArgView::Expr { expr, .. } = a.view() else { return false };
        self.kind_of(p) == DeclKind::NonTypeTemplateParm
            && !self.is_err_expr(expr)
            && !self.expr_is_value_dependent(expr)
            && !self.ast.types.is_dependent(self.ast.exprs.get(expr).ty())
            && self.type_instantiation_dependent(expr)
    }

    /// The element types of expanded non-type parameter pack `p`
    /// ([temp.variadic]/5; §3.2), or `None` for any other parameter.
    pub(crate) fn expanded_pack_types(&self, p: DeclId) -> Option<Vec<QualType>> {
        let l = *self.templ.expanded_packs.get(&p)?;
        Some(
            self.ast
                .types
                .args(l)
                .iter()
                .map(|a| match a.view() {
                    ArgView::Type(t) => t,
                    _ => QualType::ERROR,
                })
                .collect(),
        )
    }

    /// Checks argument `a` for an element of expanded parameter pack `p`
    /// whose type is `ty` (`None` for an argument whose element is not
    /// known yet: after a pack expansion argument, or past the end).
    #[allow(clippy::too_many_arguments, reason = "check_template_arg plus the element type")]
    pub(crate) fn check_expanded_pack_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        a: TemplateArg,
        at: Loc,
        prior: &[TemplateArg],
        ty: Option<QualType>,
    ) -> Result<CheckedArg, ()> {
        let Some(ty) = ty else {
            return match a.view() {
                ArgView::Expr { expr, .. } if !self.is_err_expr(expr) => {
                    Ok(CheckedArg::ordinary(a))
                }
                _ => self.check_template_arg(tmpl, depth, p, a, at, prior),
            };
        };
        let saved = self.templ.nttp_elem.replace(ty);
        let r = self.check_template_arg(tmpl, depth, p, a, at, prior);
        self.templ.nttp_elem = saved;
        r
    }

    /// The definition-time check of the class template-id `tmpl<args>`
    /// with dependent arguments (clang's `CheckTemplateArgumentList`,
    /// which runs on dependent arguments too; §3.2): the arity, and the
    /// kind of each argument against its parameter (a type for a type
    /// parameter, a template for a template template parameter, whose
    /// parameters are matched as [temp.arg.template]/3 says, an
    /// expression for a non-type parameter). A non-dependent non-type
    /// argument is converted, a value-dependent one only checked for a
    /// conversion its type cannot make; a missing argument takes its
    /// default, substituted with the prior arguments and checked as
    /// they are. A dependent `T::x` for a type
    /// parameter is "did you forget 'typename'?" and the check goes on,
    /// as clang's does; any other failure ends it. Only the arguments
    /// before a pack expansion are checked, and not the arity; a
    /// template-id naming an expanded parameter pack is checked only for
    /// that pack's arity. Reads the pending argument locations and leaves
    /// them for the caller. `Err` after a diagnostic.
    pub(crate) fn check_dependent_template_args(
        &mut self,
        tmpl: DeclId,
        args: &[TemplateArg],
        loc: Loc,
    ) -> Result<(), ()> {
        self.check_dependent_template_args_converted(tmpl, args, loc).map(|_| ())
    }

    /// [`Self::check_dependent_template_args`], with the converted
    /// argument list: every non-dependent non-type argument for a
    /// parameter of a known type before the first pack expansion, and
    /// every non-expansion argument matched to a trailing parameter pack
    /// of known element type, is converted to its value
    /// ([temp.arg.nontype]/1); defaults before a pack are filled in; a
    /// pack expansion that hits a non-pack parameter and every argument
    /// after it stay as written (matching clang's
    /// `CheckTemplateArgumentList`; WP-3321, WP-3689). `Ok(None)` when
    /// an expanded or non-trailing parameter pack prevents forming a
    /// flat converted list.
    pub(crate) fn check_dependent_template_args_converted(
        &mut self,
        tmpl: DeclId,
        args: &[TemplateArg],
        loc: Loc,
    ) -> Result<Option<Vec<TemplateArg>>, ()> {
        let locs = std::mem::take(&mut self.templ.arg_locs);
        let r = self.check_dependent_template_args_at(tmpl, args, &locs, loc);
        self.templ.arg_locs = locs;
        r
    }

    /// [`Self::check_dependent_template_args_converted`] with the
    /// argument locations `locs`.
    pub(crate) fn check_dependent_template_args_at(
        &mut self,
        tmpl: DeclId,
        args: &[TemplateArg],
        locs: &[Loc],
        loc: Loc,
    ) -> Result<Option<Vec<TemplateArg>>, ()> {
        let saved = self.inst.template_id_loc.replace(loc);
        let conv = self.enter_conv_spelling(tmpl, locs.is_empty());
        let r = self.check_dependent_template_args_in(tmpl, args, locs, loc);
        self.templ.conv_done = std::mem::replace(&mut self.templ.conv_spelling, conv);
        self.inst.template_id_loc = saved;
        // Dependent template-ids keep their arguments as written; discard any
        // resolved-expr entries noted while checking non-dependent NTTP args.
        self.discard_resolved_nttp_exprs(args);
        r
    }

    fn check_dependent_template_args_in(
        &mut self,
        tmpl: DeclId,
        args: &[TemplateArg],
        locs: &[Loc],
        loc: Loc,
    ) -> Result<Option<Vec<TemplateArg>>, ()> {
        let ttp_expansion = std::mem::take(&mut self.templ.ttp_written_expansion);
        self.check_expanded_pack_arity(tmpl, args, loc)?;
        let head = self.head_template(tmpl);
        let params = self.template_params(head);
        if params.iter().any(|p| self.templ.expanded_packs.contains_key(p)) {
            return Ok(None);
        }
        // The `>` of the template-id as written (the "while checking a
        // default template argument" frame), as the full check finds it.
        let r_angle = match self.templ.r_angle {
            Some((first, r)) if first == locs.first().copied() => r,
            _ => loc,
        };
        // A pack expansion may cover any number of parameters: the
        // arguments before it are checked, the arity is not. Once a
        // trailing parameter pack is reached, every remaining argument
        // belongs to that pack and non-expansion elements are checked
        // and converted individually (clang `CheckTemplateArgumentList`,
        // WP-3689).
        let expansion = args.iter().position(|&a| self.is_pack_expansion_arg(a));
        let checked = expansion.unwrap_or(args.len());
        let depth = self.template_param_depth(head);
        let tmpl = self.ast.first(tmpl);
        let arg_loc = |i: usize| locs.get(i).copied().unwrap_or(loc);
        let mut prior: Vec<TemplateArg> = Vec::with_capacity(params.len().max(args.len()));
        let mut failed = false;
        let mut wi = 0usize;
        let mut open = false;
        let mut non_trailing_pack = false;
        // A pack expansion is checked against the parameters only as
        // written: substitution forms the template-id of an element that
        // is itself an expansion (`remove_const_t<Ts...>` for `_Types` :=
        // `{Ts...}` in a fold) on the way to re-forming the expansion.
        let written = self.inst.stack.is_empty();
        for (pi, &p) in params.iter().enumerate() {
            if self.ast.template_parm(p).is_some_and(|x| x.pack) {
                if pi + 1 == params.len() {
                    failed |= self.check_dependent_trailing_pack(
                        tmpl, depth, p, args, locs, loc, &mut wi, &mut prior,
                    )?;
                } else {
                    while wi < checked {
                        let (f, _) = self.check_dependent_arg(
                            tmpl,
                            depth,
                            p,
                            args[wi],
                            arg_loc(wi),
                            &prior,
                        )?;
                        failed |= f;
                        wi += 1;
                    }
                    non_trailing_pack = true;
                }
                open = true;
                break;
            }
            if wi >= checked {
                // After a pack expansion the rest are known once it is
                // substituted; an alias template or a concept takes no
                // pack expansion for a parameter that is not a pack
                // ([temp.alias]/2, CWG1430; clang's
                // `err_template_expansion_into_fixed_list`).
                if expansion.is_some() {
                    let alias = match self.kind_of(tmpl) {
                        _ if !written && !ttp_expansion => None,
                        DeclKind::TypeAliasTemplate => Some(0u32),
                        DeclKind::Concept => Some(1),
                        _ => None,
                    };
                    if let Some(k) = alias {
                        let d = self
                            .diag(DiagId::sema_template_expansion_into_fixed_list, arg_loc(wi))
                            .arg(k);
                        let d = self.note_param_here(d, p);
                        self.emit(d);
                        return Err(());
                    }
                    prior.extend_from_slice(&args[wi..]);
                    wi = args.len();
                    open = true;
                    break;
                }
                // A default is substituted with the arguments before it
                // and checked, as for a non-dependent template-id.
                let Some(def) = self.template_default(p) else {
                    self.diag_template_arity(tmpl, false, loc);
                    return Err(());
                };
                let checked =
                    self.checked_default_template_arg(tmpl, depth, p, def, loc, r_angle, &prior)?;
                prior.push(checked.arg);
                continue;
            }
            let (f, a) = self.check_dependent_arg(tmpl, depth, p, args[wi], arg_loc(wi), &prior)?;
            failed |= f;
            prior.push(a);
            wi += 1;
        }
        // Too many even before a pack expansion (`R<int, int, int, T...>`
        // for two parameters), or a pack expansion left over.
        if wi < checked || (written && !open && wi < args.len()) {
            self.diag_template_arity(tmpl, true, loc);
            return Err(());
        }
        if failed {
            return Err(());
        }
        if !non_trailing_pack && wi < args.len() {
            prior.extend_from_slice(&args[wi..]);
        }
        Ok((!non_trailing_pack).then_some(prior))
    }

    /// Checks and converts the arguments matched to trailing parameter
    /// pack `p` in [`Self::check_dependent_template_args_in`]: pack
    /// expansions stay as written, every non-expansion argument is checked
    /// and converted against `p` using only the fixed parameters in
    /// `prior` (WP-3689). Returns whether a recoverable error occurred.
    #[allow(clippy::too_many_arguments)]
    fn check_dependent_trailing_pack(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        args: &[TemplateArg],
        locs: &[Loc],
        loc: Loc,
        wi: &mut usize,
        prior: &mut Vec<TemplateArg>,
    ) -> Result<bool, ()> {
        let fixed_len = prior.len();
        let mut failed = false;
        while *wi < args.len() {
            let arg = args[*wi];
            if self.is_pack_expansion_arg(arg) {
                prior.push(arg);
            } else {
                let at = locs.get(*wi).copied().unwrap_or(loc);
                let (f, a) =
                    self.check_dependent_arg(tmpl, depth, p, arg, at, &prior[..fixed_len])?;
                failed |= f;
                prior.push(a);
            }
            *wi += 1;
        }
        Ok(failed)
    }

    /// One argument of [`Self::check_dependent_template_args`], with the
    /// argument it converts to: `Ok((true, a))` after the recoverable
    /// missing-`typename` error, `Err` after any other.
    fn check_dependent_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        a: TemplateArg,
        at: Loc,
        prior: &[TemplateArg],
    ) -> Result<(bool, TemplateArg), ()> {
        match (self.kind_of(p), a.view()) {
            (DeclKind::TemplateTypeParm, ArgView::Expr { expr, .. })
                if self.ast.exprs.get(expr).kind()
                    == kiln_ast::expr::ExprKind::DependentScopeDeclRefExpr =>
            {
                let d = self.diag(DiagId::sema_template_arg_must_be_type_suggest, at);
                let d = self.note_param_here(d, p);
                self.emit(d);
                Ok((true, a))
            }
            // A parameter whose type needs dependent prior arguments, or
            // the pattern of a parameter pack's types (`template<Ts...
            // a>`), takes its argument once substituted.
            (DeclKind::NonTypeTemplateParm, ArgView::Expr { .. })
                if self.nttp_type_pending(p, prior) =>
            {
                Ok((false, a))
            }
            // A non-type argument is converted, a value-dependent one
            // only checked for its conversion (the dependent template-id
            // keeps its arguments as written).
            (_, ArgView::Type(_) | ArgView::Template(_) | ArgView::Expr { .. }) => self
                .check_template_arg(tmpl, depth, p, a, at, prior)
                .map(|checked| (false, checked.arg)),
            // A profiled or substituted value is checked when the
            // template-id is.
            _ => Ok((false, a)),
        }
    }

    /// Whether the type of non-type parameter `p` is dependent and cannot
    /// be substituted with `prior` yet: they are dependent, or `p`'s
    /// declared type is itself a pack expansion (`template<Ts... a>`,
    /// not an expanded one, §3.2).
    fn nttp_type_pending(&self, p: DeclId, prior: &[TemplateArg]) -> bool {
        if self.templ.nttp_elem.is_some() {
            return false;
        }
        let declared = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        self.is_instantiation_dependent_type(declared)
            && (self.ast.types.qflags(declared).contains(TypeFlags::UNEXPANDED_PACK)
                || prior.iter().any(|&a| {
                    self.ast
                        .types
                        .arg_flags(a)
                        .intersects(TypeFlags::DEPENDENT | TypeFlags::UNEXPANDED_PACK)
                }))
    }

    /// The arity check of the dependent template-id `tmpl<args>` whose
    /// parameters include an expanded parameter pack (a member template
    /// `template<Ts... a>` of a specialization, §3.2): clang's
    /// `CheckTemplateArgumentList` checks it even with dependent
    /// arguments. An expanded pack of `n` types takes at most `n`
    /// arguments, a pack expansion counting as one; it may take fewer
    /// once a pack expansion was among them. `O<>::A<a...>` and
    /// `O<int>::A<1, a...>` are "too many template arguments". `Err`
    /// after the diagnostic.
    pub(crate) fn check_expanded_pack_arity(
        &self,
        tmpl: DeclId,
        args: &[TemplateArg],
        loc: Loc,
    ) -> Result<(), ()> {
        let params = self.template_params(self.head_template(tmpl));
        if !params.iter().any(|p| self.templ.expanded_packs.contains_key(p)) {
            return Ok(());
        }
        let mut wi = 0usize;
        for &p in &params {
            if let Some(tys) = self.expanded_pack_types(p) {
                let mut open = false;
                let mut taken = 0usize;
                while wi < args.len() && taken < tys.len() {
                    open |= self.is_pack_expansion_arg(args[wi]);
                    taken += 1;
                    wi += 1;
                }
                if !open && taken < tys.len() {
                    self.diag_template_arity(tmpl, false, loc);
                    return Err(());
                }
                continue;
            }
            // A parameter pack takes the rest; a pack expansion for a
            // single parameter leaves the rest unknown; a missing
            // argument is the full check's (defaults).
            if self.ast.template_parm(p).is_some_and(|x| x.pack)
                || wi >= args.len()
                || self.is_pack_expansion_arg(args[wi])
            {
                return Ok(());
            }
            wi += 1;
        }
        if wi < args.len() {
            self.diag_template_arity(tmpl, true, loc);
            return Err(());
        }
        Ok(())
    }

    /// A type-constraint `C<A...>` (a constrained template parameter, a
    /// constrained placeholder, a return-type-requirement) names the
    /// concept-id `C<X, A...>` with the constrained type `X` first
    /// ([temp.param]/4, [dcl.type.auto.deduct]/4,
    /// [expr.prim.req.compound]/1.3.1): its arguments are checked as that
    /// list is ([temp.arg.general]/1, [temp.variadic]/10), at the
    /// type-constraint, before any argument is substituted (clang's
    /// `CheckConceptTemplateId` from `BuildTypeConstraint`). A pack
    /// expansion `Us...` must correspond to the concept's parameter pack or
    /// to parameters after its last one: onto a non-pack parameter it is
    /// "pack expansion used as argument for non-pack parameter of concept"
    /// at the expansion, as for a written concept-id; with no `<>` and a
    /// second parameter without a default it is clang's "requires more
    /// than 1 template argument"; otherwise too few or too many is the
    /// arity error at the concept's name. `written`: a `<...>` list was
    /// written; `full`: check the list (a constrained template parameter,
    /// a function parameter's placeholder, a return-type-requirement);
    /// otherwise (a variable's or a return type's placeholder) only the
    /// missing list is checked here and the rest when the placeholder is
    /// deduced ([`Sema::check_placeholder_constraint`]), as clang does.
    /// `loc`: the concept's name; the arguments' locations are the parsed
    /// list's. False after a diagnostic: the constraint is dropped
    /// (WP-1610).
    pub fn check_type_constraint_args(
        &mut self,
        concept: DeclId,
        args: &[TemplateArg],
        written: bool,
        full: bool,
        loc: Loc,
    ) -> bool {
        if self.kind_of(concept) == DeclKind::Concept {
            if self.concept_definition_pending(concept) {
                self.diagnose_concept_self_reference(concept, loc);
                return false;
            }
            // [basic.link]/14: a type-constraint's concept-name names its
            // concept (a TU-local one in a module interface, WP-1855).
            self.module_note_use(self.ast.first(concept), loc);
            // It reads the concept's definition (spec/ast.md §18.14.11,
            // WP-5062).
            self.probe_named_extent(concept);
        }
        if !full {
            if written || self.kind_of(concept) != DeclKind::Concept {
                return true;
            }
            let params = self.template_params(self.head_template(concept));
            let needs_more = params.get(1).is_some_and(|&p| {
                !self.ast.template_parm(p).is_some_and(|x| x.pack)
                    && self.template_default(p).is_none()
            });
            if needs_more {
                let d = self
                    .diag(DiagId::sema_type_constraint_missing_arguments, loc)
                    .arg(self.unqualified_decl_name(concept));
                self.emit(d);
            }
            return !needs_more;
        }
        let locs = if self.templ.arg_locs.len() == args.len() {
            self.templ.arg_locs.clone()
        } else {
            Vec::new()
        };
        self.type_constraint_args_ok(concept, args, written, &locs, loc)
    }

    /// [`Sema::check_type_constraint_args`]'s check of the list `args`
    /// (packs of substituted arguments flattened), located at `locs` (or
    /// at `loc` without them).
    pub(crate) fn type_constraint_args_ok(
        &mut self,
        concept: DeclId,
        args: &[TemplateArg],
        written: bool,
        locs: &[Loc],
        loc: Loc,
    ) -> bool {
        if self.kind_of(concept) != DeclKind::Concept {
            return true;
        }
        let mut flat = Vec::with_capacity(args.len());
        for &a in args {
            match a.view() {
                ArgView::Pack(l) => flat.extend_from_slice(self.ast.types.args(l)),
                _ => flat.push(a),
            }
        }
        let locs = if flat.len() == locs.len() { locs } else { &[] };
        let args = &flat[..];
        let params = self.template_params(self.head_template(concept));
        let is_pack = |s: &Self, p: DeclId| s.ast.template_parm(p).is_some_and(|x| x.pack);
        let pack = params.iter().position(|&p| is_pack(self, p));
        let fixed = pack.unwrap_or(params.len());
        let arg_loc = |i: usize| locs.get(i).copied().unwrap_or(loc);
        for (i, &a) in args.iter().enumerate() {
            if !self.is_pack_expansion_arg(a) {
                continue;
            }
            // The parameter the expansion's first element would take.
            let pi = i + 1;
            if pi < fixed {
                let d = self
                    .diag(DiagId::sema_template_expansion_into_fixed_list, arg_loc(i))
                    .arg(1u32);
                let d = self.note_param_here(d, params[pi]);
                self.emit(d);
                return false;
            }
            if pack.is_none() && pi >= params.len() {
                self.diag_template_arity(concept, true, loc);
                return false;
            }
            // The expansion covers any number of the parameters left.
            return true;
        }
        let total = args.len() + 1;
        if pack.is_none() && total > params.len() {
            self.diag_template_arity(concept, true, loc);
            return false;
        }
        let required =
            params[..fixed].iter().filter(|&&p| self.template_default(p).is_none()).count();
        if total < required {
            if written {
                self.diag_template_arity(concept, false, loc);
            } else {
                let d = self
                    .diag(DiagId::sema_type_constraint_missing_arguments, loc)
                    .arg(self.unqualified_decl_name(concept));
                self.emit(d);
            }
            return false;
        }
        true
    }

    pub(crate) fn diag_template_arity(&self, tmpl: DeclId, too_many: bool, loc: Loc) {
        // clang prints the `TemplateDecl` unqualified: `A`, also for a
        // member template of a specialization (`O<int, char>::A`).
        let name = self.unqualified_decl_name(tmpl);
        // The most recent (non-friend) declaration, as name lookup finds
        // it: a redeclaration after the definition, not the definition
        // (clang notes the found `TemplateDecl`).
        let at = self
            .pattern_of(self.visible_template(tmpl))
            .and_then(|p| {
                self.ast.redecls_of(p).find(|&x| {
                    self.ast.decls.get(x).misc().friend() == kiln_ast::decl::FriendKind::None
                        && self.ast.described_template(x).is_some()
                })
            })
            // An alias template is located at its `using` (clang's
            // `TypeAliasTemplateDecl` location).
            .map_or_else(
                || self.ast.decls.get(tmpl).loc(),
                |p| {
                    self.templ
                        .alias_using_loc
                        .get(&p)
                        .copied()
                        .unwrap_or_else(|| self.ast.decls.get(p).loc())
                },
            );
        let d = self
            .diag(DiagId::sema_template_arg_list_different_arity, loc)
            .arg(u32::from(too_many))
            .arg(template_kind_select(self.kind_of(tmpl)))
            .arg(name)
            .note(DiagId::note_template_decl_here, Span::empty(at));
        self.emit(d);
    }

    /// The template a template argument names: also a template template
    /// parameter's declaration (`B2<TT>` inside `TT`'s template).
    pub(crate) fn arg_template_decl(&self, name: TemplateNameId) -> Option<DeclId> {
        self.ast.types.template_decl(name).or_else(|| {
            match self.ast.types.template_name_view(name) {
                TemplateName::TemplateTemplateParm { decl, .. } => Some(decl),
                _ => None,
            }
        })
    }

    /// A concept named alone as a template-argument before clang 22
    /// (which parses it as a concept-id with no arguments): "too few
    /// template arguments for concept 'C'" at `loc`; an erroneous
    /// expression argument.
    pub fn act_bare_concept_template_arg(&mut self, c: DeclId, loc: Loc) -> TemplateArg {
        self.diag_template_arity(c, false, loc);
        let e = self.recover_err(&[], loc);
        self.builder().template_arg_expr(e)
    }

    /// A variable template, concept (clang 22 parses either as a
    /// template name, P2841) or template template parameter named
    /// without arguments where a type is expected: "use of variable
    /// template 'v' requires template arguments" with the template's
    /// note (clang's `diagnoseMissingTemplateArguments`). False for any
    /// other template name.
    fn var_or_concept_arg_missing_args(&mut self, name: TemplateNameId, at: Loc) -> bool {
        let Some(d) = self.arg_template_decl(name) else { return false };
        let what = match self.kind_of(d) {
            DeclKind::VarTemplate => "variable template",
            DeclKind::Concept => "concept",
            DeclKind::TemplateTemplateParm => "template template parameter",
            _ => return false,
        };
        let qual = match self.ast.types.template_name_view(name) {
            TemplateName::Qualified { nns, .. } => Some(nns),
            _ => None,
        };
        self.missing_template_args(d, what, qual, at);
        true
    }

    /// "use of <what> 'name' requires template arguments" at `at` with
    /// "template is declared here" at template `d` (clang's
    /// `diagnoseMissingTemplateArguments`); the name is printed with
    /// qualifier `qual` as written.
    pub(crate) fn missing_template_args(
        &mut self,
        d: DeclId,
        what: &str,
        qual: Option<kiln_ast::ids::NnsId>,
        at: Loc,
    ) {
        // An alias template's note is at its `using` (`conflict_loc`).
        let note = self.diag(DiagId::note_template_decl_here, self.conflict_loc(d));
        let q = qual.map(|n| self.nns_str(n)).unwrap_or_default();
        let msg = self
            .diag(DiagId::sema_template_requires_args, at)
            .arg(what.to_owned())
            .arg(format!("'{q}{}'", self.decl_name(d)))
            .with_note(note);
        self.emit(msg);
    }

    fn note_param_here(&self, d: kiln_diag::Diag, p: DeclId) -> kiln_diag::Diag {
        d.note(DiagId::note_template_param_here, Span::empty(self.ast.decls.get(p).loc()))
    }

    /// C++03 [temp.arg.type]/2: no local or unnamed type, or a type
    /// compounded from one, is a template argument; C++11 allows them.
    /// Before C++11 clang's `ext_template_arg_local_type` (a tag declared
    /// directly in a function) or `ext_template_arg_unnamed_type` (a tag
    /// without a name for linkage purposes, with a note at it), at the
    /// argument (clang `UnnamedLocalNoLinkageFinder`, through pointers,
    /// references, arrays and function return types). Checked where
    /// written; clang repeats it on instantiation.
    fn check_cxx98_type_arg(&mut self, t: QualType, at: Loc) {
        if self.std >= kiln_lex::Std::Cxx11 || self.is_c() || !self.inst.stack.is_empty() {
            return;
        }
        let ty = &self.ast.types;
        let mut q = ty.canonical(t);
        let tag = loop {
            if let Some(p) = ty.pointee(q).or_else(|| ty.element(q)) {
                q = p;
            } else if let Some(f) = ty.proto(q) {
                q = f.ret();
            } else {
                break ty.as_record(q).or_else(|| ty.as_enum(q));
            }
        };
        let Some(tag) = tag else { return };
        let parent = self.ast.decls.get(tag).ctx();
        let d = if parent.is_some_and(|c| self.kind_of(c).is_function()) {
            self.diag(DiagId::sema_ext_template_arg_local_type, at).arg(self.ty_arg(q))
        } else if self.decl_name(tag).is_empty()
            && self.ast.decls.typedef_for_anon(tag).is_none()
            && self.ast.closure_lambda(tag).is_none()
        {
            let note_at = self.ast.decls.get(tag).loc();
            self.diag(DiagId::sema_ext_template_arg_unnamed_type, at)
                .with_note(self.diag(DiagId::note_template_unnamed_type_here, note_at))
        } else {
            return;
        };
        self.emit(d);
    }

    /// Checks and converts one written argument for parameter `p`
    /// (§3.2). `prior` holds the converted arguments of the parameters
    /// before `p` (a non-type parameter's type may name them).
    pub(crate) fn check_template_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        a: TemplateArg,
        at: Loc,
        prior: &[TemplateArg],
    ) -> Result<CheckedArg, ()> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("check_template_arg");
        match (self.kind_of(p), a.view()) {
            // A variably modified type (GNU C++ VLAs) is no template
            // argument (clang's `err_variably_modified_template_arg`; a
            // coroutine with a parameter of one fails forming
            // `std::coroutine_traits<R, P...>`, [dcl.fct.def.coroutine]/4).
            (DeclKind::TemplateTypeParm, ArgView::Type(t))
                if self.ast.types.qflags(t).contains(TypeFlags::VARIABLY_MODIFIED) =>
            {
                let d =
                    self.diag(DiagId::sema_variably_modified_template_arg, at).arg(self.ty_arg(t));
                self.emit(d);
                Err(())
            }
            // `W<E[N]>` is the same class as `W<E[3]>`, which may be laid out
            // already (WP-6345).
            (DeclKind::TemplateTypeParm, ArgView::Type(t))
                if self.kind_of(tmpl) == DeclKind::ClassTemplate
                    && self.check_cured_array(t, at) =>
            {
                Err(())
            }
            (DeclKind::TemplateTypeParm, ArgView::Type(t)) => {
                self.check_cxx98_type_arg(t, at);
                // Before C++17 an argument's exception specification is not part
                // of its canonical type (spec/types.md §5.4). Under clang 22+,
                // alias templates substitute their sugared arguments directly
                // (`conv.sugared`), preserving a written exception specification
                // (including dependent `noexcept(expr)`) while `conv.canonical`
                // still strips it (WP-4238).
                let arg_ty = if self.clang_compat >= 22
                    && self.kind_of(tmpl) == DeclKind::TypeAliasTemplate
                {
                    t
                } else {
                    self.ast.types.without_exc_sugar(t)
                };
                Ok(TemplateArg::ty(arg_ty))
            }
            (DeclKind::TemplateTypeParm, ArgView::Template(name))
                if self.var_or_concept_arg_missing_args(name, at) =>
            {
                Err(())
            }
            (DeclKind::TemplateTypeParm, ArgView::Template(name))
                if self.template_arg_missing_args(name, at) =>
            {
                Err(())
            }
            // An erroneous argument (`T<undeclared>`) was diagnosed when
            // it was formed (clang's `RecoveryExpr` makes the template-id
            // invalid without a second error).
            (DeclKind::TemplateTypeParm, ArgView::Expr { expr, .. }) if self.is_err_expr(expr) => {
                Err(())
            }
            (DeclKind::TemplateTypeParm, _) => {
                let d = self.diag(DiagId::sema_template_arg_must_be_type, at);
                let d = self.note_param_here(d, p);
                self.emit(d);
                Err(())
            }
            // A value-dependent argument is evaluated when it is
            // substituted ([temp.res.general]/6), and so is an
            // instantiation-dependent one (`is_same<void,
            // void_t<decltype(e)>>::value`): folding it now would drop the
            // substitution failure of `e` ([temp.deduct.general]/8; clang
            // keeps it as written). One of a known type is checked for its
            // conversion now (§3.2).
            (DeclKind::NonTypeTemplateParm, ArgView::Expr { expr, .. })
                if self.expr_is_value_dependent(expr)
                    || self.type_instantiation_dependent(expr) =>
            {
                self.check_value_dependent_nttp_arg(tmpl, depth, p, expr, at, prior).map(|()| a)
            }
            (DeclKind::NonTypeTemplateParm, ArgView::Expr { expr, .. }) => {
                return self.convert_nttp_arg(tmpl, depth, p, expr, at, prior);
            }
            (DeclKind::NonTypeTemplateParm, ArgView::Value { ty, value }) => {
                self.check_value_nttp_arg(p, ty, value, at, a)
            }
            (DeclKind::NonTypeTemplateParm, _) => {
                let d = self.diag(DiagId::sema_template_arg_must_be_expr, at);
                let d = self.note_param_here(d, p);
                self.emit(d);
                Err(())
            }
            (DeclKind::TemplateTemplateParm, ArgView::Template(n)) => {
                let Some(d) = self.arg_template_decl(n) else { return Ok(CheckedArg::ordinary(a)) };
                // [temp.arg.template]/1, /3: the argument's kind is the
                // parameter's (a variable template or concept for a type
                // template template parameter is rejected as clang 22
                // does, P2841R7).
                match self.template_arg_kind(d) {
                    Some(k) if k == self.ttp_kind(p) => {
                        let args = self.prior_levels(tmpl, depth, prior);
                        if !self.check_template_template_arg(p, d, at, &args) {
                            return Err(());
                        }
                        Ok(a)
                    }
                    Some(_) => {
                        let want = self.ttp_kind(p);
                        self.reject_ttp_arg_kind(want, d, at);
                        Err(())
                    }
                    None => {
                        self.error(DiagId::sema_template_arg_must_be_template, at);
                        Err(())
                    }
                }
            }
            // A pack expansion `TT...` (a partial specialization's
            // `E<B, Bs...>`) is checked by its pattern and kept as the
            // expansion ([temp.arg.template]/1, [temp.variadic]/5).
            (DeclKind::TemplateTemplateParm, ArgView::TemplateExpansion { name, .. }) => {
                let pattern = TemplateArg::template(name);
                self.check_template_arg(tmpl, depth, p, pattern, at, prior).map(|_| a)
            }
            // An erroneous argument was diagnosed when it was formed.
            (DeclKind::TemplateTemplateParm, ArgView::Expr { expr, .. })
                if self.is_err_expr(expr) =>
            {
                Err(())
            }
            (DeclKind::TemplateTemplateParm, _) => {
                self.error(DiagId::sema_template_arg_must_be_template, at);
                Err(())
            }
            _ => Err(()),
        }
        .map(CheckedArg::ordinary)
    }

    /// The type of non-type parameter `p` given the arguments before it
    /// (its declared type with those substituted). A substituted array or
    /// function type is adjusted to a pointer ([temp.param]/10, as at the
    /// declaration; clang `CheckNonTypeTemplateParameterType`).
    pub(crate) fn nttp_type(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        prior: &[TemplateArg],
        at: Loc,
    ) -> Result<QualType, ()> {
        self.nttp_type_at_element(tmpl, depth, p, prior, at, None)
    }

    /// Substitute the parameter type of one element of a deduced pack.
    /// The prior arguments include the packs expanded by its type.
    pub(super) fn nttp_type_at_element(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        prior: &[TemplateArg],
        at: Loc,
        element: Option<u32>,
    ) -> Result<QualType, ()> {
        let mut ty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        if element.is_some()
            && let Some(pattern) = crate::templ::pack::type_pattern(self, ty)
        {
            ty = pattern;
        }
        if !self.is_instantiation_dependent_type(ty) {
            return Ok(ty);
        }
        let args = self.prior_levels(tmpl, depth, prior);
        let scope = self.nttp_written_scope(p, None, at);
        self.in_template_context(tmpl, |s| {
            let mut s = Substituter::new(s, &args);
            s.final_subst = true;
            s.pack_index = element;
            // Its type starts at its decl-specifiers when known (so a
            // declarator like `auto (*P)(typename T::X)` finds names written
            // after `P`; spec/sema-templates.md §5.8).
            s.with_written_scope(scope, |s| s.ty(ty, at)).map_err(|_| ())
        })
        .map(|t| self.adjust_nttp_type(t))
    }

    /// Runs `f` with the declaration context of template `tmpl` current
    /// ([temp.dep.candidate], [temp.res.general]): the names its
    /// parameter types, function parameter types and default template
    /// arguments use were looked up from the template's scope, and a
    /// name substitution looks up again (`mk<T>()` with explicit
    /// arguments) is too, not from the scope of the use (`n::f<int>()`
    /// outside `n`; clang `SubstDefaultTemplateArgument` and
    /// `SubstituteExplicitTemplateArguments` enter the template's
    /// context), as for its signature and body. A template in a local
    /// scope keeps the use's scopes: they are the only ones that hold its
    /// function's names. Either way the access context `f` sets
    /// ([`Sema::access_ctx`]) ends with it: the use's is restored, as
    /// [`Sema::in_inst_context`] does (WP-1726: the local template's
    /// signature context leaked into the rest of the translation unit).
    pub(crate) fn in_template_context<R>(
        &mut self,
        tmpl: DeclId,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("in_template_context");
        if self.decl_in_local_scope(tmpl) {
            let access_ctx = self.access_ctx;
            let r = f(self);
            self.access_ctx = access_ctx;
            return r;
        }
        let ctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
        self.in_inst_context(ctx, f)
    }

    /// The levels for substituting into parameter `depth` of `tmpl`:
    /// outer levels retained, this level's `prior` arguments.
    pub(crate) fn prior_levels(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        prior: &[TemplateArg],
    ) -> MultiLevelArgs {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("prior_levels");
        let mut m = Self::outer_levels(tmpl, depth);
        let l = self.ast.types.arg_list(prior);
        m.push(l, tmpl, LevelMode::Substitute);
        m
    }

    /// The levels enclosing `tmpl`'s own parameters (`depth` of them):
    /// the arguments of the class template specialization `tmpl` is a
    /// member of, else retained.
    pub(crate) fn outer_levels(tmpl: DeclId, depth: u16) -> MultiLevelArgs {
        let mut m = MultiLevelArgs::new();
        for _ in 0..depth {
            m.push(ArgListId::EMPTY, tmpl, LevelMode::Retain);
        }
        m
    }

    /// Runs `f`, a conversion of a converted constant expression, as part
    /// of that manifestly constant-evaluated expression: no run-time
    /// behavior warnings (`-Wnull-dereference` on the load).
    fn in_cce<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.constant_full_expr += 1;
        let r = f(self);
        self.constant_full_expr -= 1;
        r
    }

    /// Whether a written type argument still needs substitution after
    /// canonicalization erases its dependence, as in `void_t<T>`.
    pub(super) fn has_erased_type_arg_dependence(&self, list: ArgListId) -> bool {
        let types = &self.ast.types;
        types.arg_list_flags(list).contains(TypeFlags::INSTANTIATION_DEPENDENT)
            && types.args(list).iter().any(|arg| {
                let ArgView::Type(t) = arg.view() else { return false };
                self.is_instantiation_dependent_type(t)
                    && !self.is_instantiation_dependent_type(types.canonical(t))
            })
    }

    /// Written arguments of a resolved variable template-id that must still
    /// be substituted, and the primary template that checks them.
    pub(super) fn var_ref_args_to_substitute(&self, e: ExprId) -> Option<(DeclId, ArgListId)> {
        let exprs = &self.ast.exprs;
        let node = exprs.get(e);
        if node.kind() != kiln_ast::expr::ExprKind::DeclRefExpr
            || !node.is_instantiation_dependent()
        {
            return None;
        }
        let list = exprs.decl_ref_extra(e)?.template_args?;
        let (_, spec) = self.ast.spec_info(exprs.decl(e))?;
        (self.kind_of(spec.template) == DeclKind::VarTemplate
            && self.has_erased_type_arg_dependence(list))
        .then_some((spec.template, list))
    }

    /// Whether `e` is instantiation-dependent through a type or a
    /// qualifier (`is_same<void, void_t<decltype(x)>>::value`), whose
    /// substitution can fail; a written template argument or type operand counts
    /// (`sizeof(void_t<decltype(x)>*)`, `__is_same(U, first_t<int,
    /// decltype(x)>)`; WP-465). References to non-dependent locals of a
    /// template (`constexpr int N = 3; TC<N>`) carry `ExprDeps::LOCAL`
    /// rather than `ExprDeps::INSTANTIATION`, so clang and kiln both fold
    /// them here.
    fn type_instantiation_dependent(&self, e: ExprId) -> bool {
        use kiln_ast::expr::{ExprDeps, ExprKind};
        let (x, t) = (&self.ast.exprs, &self.ast.types);
        let inst = |q: QualType| t.flags(q.ty()).contains(TypeFlags::INSTANTIATION_DEPENDENT);
        let mut stack = vec![e];
        while let Some(e) = stack.pop() {
            if !x.get(e).deps().contains(ExprDeps::INSTANTIATION) {
                continue;
            }
            let operand = match x.get(e).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr => x.trait_type_arg(e).is_some_and(inst),
                ExprKind::TypeTraitExpr => {
                    self.ast.lists.iter::<QualType>(x.type_trait_args(e)).any(inst)
                }
                _ => false,
            };
            if operand
                || inst(x.get(e).ty())
                || self.var_ref_args_to_substitute(e).is_some()
                || x.decl_ref_extra(e)
                    .and_then(|d| d.qualifier)
                    .is_some_and(|q| t.nns_flags(q).contains(TypeFlags::INSTANTIATION_DEPENDENT))
            {
                return true;
            }
            x.children_into(e, &self.ast.lists, &mut stack);
        }
        false
    }

    /// The type of non-type parameter `p` for an argument at `at`: its
    /// declared type (an expanded pack's element type), or that type
    /// substituted with the `prior` arguments and checked. `Err` after a
    /// diagnostic or for an erroneous type.
    #[allow(
        clippy::too_many_lines,
        reason = "opens and closes NttpType key scope around substitution"
    )]
    fn nttp_arg_param_type(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        at: Loc,
        prior: &[TemplateArg],
    ) -> Result<QualType, ()> {
        // A type substituted from prior arguments is substituted under a
        // frame and checked at the parameter (clang `CheckTemplateArgument`:
        // `CheckNonTypeTemplateParameterType(NTTPType, NTTP->getLocation())`).
        // An element of an expanded pack has its own, known type.
        let elem = self.templ.nttp_elem.take();
        let declared =
            elem.unwrap_or_else(|| self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR));
        let substituted = elem.is_none() && self.is_instantiation_dependent_type(declared);
        let mut nttp_key = None;
        let mut expected_key = None;
        let mut nttp_deleg = None;
        let mut parent_owner = None;
        let mut errors_before = 0;
        let mut trapped = 0;
        let mut saved_first = None;
        let mut attempt_mark = None;
        let mut lambdas = 0;
        let mut prior_list = ArgListId::EMPTY;
        if substituted {
            prior_list = self.ast.types.arg_list(prior);
            let mut param_source = p;
            let mut parent = None;
            if self.ast.written_refs.subst_keys_on() {
                param_source =
                    kiln_ast::written_refs::WrittenRefs::subst_written_decl(&self.ast, p);
                let owns_key = depth == 0
                    && (matches!(
                        self.kind_of(tmpl),
                        DeclKind::ClassTemplate
                            | DeclKind::VarTemplate
                            | DeclKind::TypeAliasTemplate
                            | DeclKind::Concept
                    ) || (self.kind_of(tmpl) == DeclKind::FunctionTemplate
                        && !self.in_own_function_deduction(tmpl)));
                let delegation =
                    self.nttp_type_delegation(tmpl, param_source, prior_list, owns_key);
                parent_owner = delegation.and_then(|_| self.written_key_owner_for_nttp(p));
                nttp_deleg = delegation;
                parent = delegation.and_then(|d| {
                    if self.default_arg_prior_is_dependent(d.args) {
                        self.written_key_scope_for_nttp(p)
                    } else {
                        if let Some(scope) = self.written_key_scope_for_nttp(p) {
                            self.key_scope_delegate_to(scope, d.kind, d.template, d.args, d.extra);
                        }
                        None
                    }
                });
                if owns_key {
                    expected_key = delegation;
                }
            }
            let poi = self.inst.template_id_loc.unwrap_or(at);
            if !self.push_inst_frame(FrameKind::PriorArgSubstitution, p, tmpl, poi) {
                return Err(());
            }
            if let Some(d) = nttp_deleg {
                let refs = &self.ast.written_refs;
                let committed = refs.subst_key_of(d.kind, d.template, d.args, d.extra).is_some();
                if committed || !self.delegation_trivial(d) {
                    nttp_key = self.key_scope_open_with_region(
                        d.kind,
                        d.template,
                        param_source,
                        d.args,
                        d.extra,
                        None,
                    );
                    if let Some(key) = nttp_key {
                        self.key_scope_defer_parent(key, parent);
                        if let Some((written, formed)) =
                            self.conv_prior_spelling(tmpl, self.ast.types.args(prior_list).len())
                        {
                            self.key_scope_set_spelling(
                                key,
                                prior_list,
                                written,
                                formed,
                                kiln_ast::written_refs::SpellingRest::Default,
                            );
                        }
                    }
                }
            }
            if nttp_key.is_some() || expected_key.is_some() {
                errors_before = self.diags.error_count();
                trapped = self.sfinae_errors();
                if nttp_key.is_some() {
                    if self.inst.stack.is_sfinae() {
                        saved_first = self.save_outer_sfinae_first(trapped);
                    }
                    attempt_mark = self.written_substitution_attempt_mark();
                    lambdas = self.ast.exprs.lambdas.len();
                }
            }
            self.set_frame_args(prior_list);
        }
        let r = elem.map_or_else(|| self.nttp_type(tmpl, depth, p, prior, at), Ok).and_then(|t| {
            if substituted && !self.is_error_type(t) && !self.ast.types.is_dependent(t) {
                let ploc = self.ast.decls.get(p).loc();
                let _ = self.require_complete_silent(t, ploc);
                if !self.check_nttp_type(t, ploc) {
                    return Err(());
                }
            }
            if self.is_error_type(t) { Err(()) } else { Ok(t) }
        });
        if substituted {
            let sfinae_trapped =
                (nttp_key.is_some() || expected_key.is_some()) && self.sfinae_errors() > trapped;
            if let Some(key) = nttp_key
                && let Ok(t) = r
                && !sfinae_trapped
            {
                if self.key_scope_records(key)
                    && let Some(d) = nttp_deleg
                {
                    let dependent_args = self.default_arg_prior_is_dependent(d.args);
                    let root = if dependent_args {
                        Some(self.ast.types.canonical_keeping_arg_exprs(t))
                    } else if prior_list == d.args {
                        Some(t)
                    } else {
                        let canon_prior = self.ast.types.args(d.args).to_vec();
                        self.replay_alias_key_root(|s| {
                            s.nttp_type(tmpl, depth, p, &canon_prior, at)
                                .map_err(|()| crate::templ::subst::SubstFail)
                        })
                    };
                    if let Some(root_ty) = root {
                        self.key_scope_set_root(key, &[RootSlot::ty(root_ty)]);
                        if dependent_args {
                            self.key_scope_set_spelling_root(key, t);
                        }
                    } else {
                        self.key_scope_poison_missing_root(key);
                    }
                } else {
                    self.check_skip_root_type(key, t);
                    let dependent =
                        nttp_deleg.is_some_and(|d| self.default_arg_prior_is_dependent(d.args));
                    self.key_scope_check_spelling_root(key, t, dependent);
                }
            }
            self.pop_inst_frame();
            self.finish_nttp_type_key(
                nttp_key,
                expected_key,
                nttp_deleg,
                parent_owner,
                r,
                errors_before,
                sfinae_trapped,
                saved_first,
                attempt_mark,
                lambdas,
            );
        }
        r
    }

    /// Whether `nttp_arg_param_type` is running for function template `tmpl`'s
    /// own parameter during `tmpl`'s own deduction (stays transparent inside
    /// `tmpl`'s `Deduction` key scope; WP-4720).
    fn in_own_function_deduction(&self, tmpl: DeclId) -> bool {
        if self.kind_of(tmpl) != DeclKind::FunctionTemplate {
            return false;
        }
        let ft_first = self.ast.first(tmpl);
        for f in self.inst.stack.frames.iter().rev() {
            if f.kind == FrameKind::DeducedArgSubstitution {
                return self.ast.first(f.entity) == ft_first;
            }
            match f.kind {
                FrameKind::DefaultTemplateArg | FrameKind::DefaultArgChecking
                    if self.ast.first(f.template) == ft_first && f.sfinae != Some(true) => {}
                FrameKind::LambdaSubstitution
                | FrameKind::BindingInit
                | FrameKind::RequirementInstantiation => {}
                _ => return false,
            }
        }
        false
    }

    fn nttp_type_delegation(
        &mut self,
        tmpl: DeclId,
        source: DeclId,
        args: ArgListId,
        owns_key: bool,
    ) -> Option<SubstDelegation> {
        if !self.ast.written_refs.subst_keys_on()
            || !owns_key
            || self.kind_of(tmpl) == DeclKind::TemplateTemplateParm
        {
            return None;
        }
        if self.default_arg_prior_is_dependent(args) && self.has_template_template_argument(args) {
            return None;
        }
        Some(SubstDelegation {
            kind: SubstKind::NttpType,
            template: self.ast.first(tmpl),
            args: self.ast.types.canonical_args(args),
            extra: source.raw(),
        })
    }

    #[allow(clippy::too_many_arguments, reason = "closes NTTP-type key with attempt state")]
    fn finish_nttp_type_key(
        &mut self,
        key: Option<crate::written_keys::KeyScopeId>,
        expected: Option<SubstDelegation>,
        deleg: Option<SubstDelegation>,
        parent: Option<crate::written_keys::KeyScopeId>,
        result: Result<QualType, ()>,
        errors_before: u32,
        sfinae_trapped: bool,
        saved_first: Option<kiln_diag::Diag>,
        attempt_mark: Option<(usize, usize)>,
        lambdas: usize,
    ) {
        if key.is_none() && expected.is_none() {
            return;
        }
        let failed_reason = if key.is_some() {
            self.finish_nested_sfinae_reason(saved_first)
        } else {
            kiln_ast::written_refs::FailReason::MISMATCH
        };
        let subst_failed = result.is_err() || sfinae_trapped;
        if let Some(key) = key {
            let close = if subst_failed {
                if self.inst.stack.is_sfinae() && !self.inst.fatal {
                    crate::written_keys::CloseKind::Failed {
                        reason: failed_reason,
                        reached: &[],
                        stable: self.ast.exprs.lambdas.len() == lambdas,
                    }
                } else {
                    crate::written_keys::CloseKind::Aborted
                }
            } else {
                crate::written_keys::CloseKind::Completed(
                    kiln_ast::written_refs::SubstOutcome::Substituted,
                )
            };
            let committed = self.close_attempt_key(key, close);
            let covered_key = committed.or_else(|| {
                (!subst_failed)
                    .then(|| {
                        deleg.and_then(|d| {
                            self.ast.written_refs.subst_key_of(d.kind, d.template, d.args, d.extra)
                        })
                    })
                    .flatten()
            });
            if let Some(key_id) = covered_key {
                self.cover_attempt_occurrences_with_key(attempt_mark, key_id);
                if subst_failed
                    && let Some(d) = deleg
                    && self.ast.written_refs.subst_key(key_id).outcome
                        == kiln_ast::written_refs::SubstOutcome::Failed
                {
                    self.note_failed_child_delegation(parent, d);
                }
            }
        }
        if !subst_failed
            && self.diags.error_count() == errors_before
            && let Some(d) = expected
            && (!self.default_arg_prior_is_dependent(d.args)
                || self
                    .ast
                    .written_refs
                    .subst_key_of(d.kind, d.template, d.args, d.extra)
                    .is_some())
        {
            self.note_completed_written_substitution(Some(d));
        }
    }

    /// The definition-time check of value-dependent argument `e` for
    /// non-type parameter `p` (clang `CheckConvertedConstantExpression`,
    /// which runs on a value-dependent argument whose type is known,
    /// [temp.arg.nontype]/2, [expr.const]/12; §3.2): with no implicit
    /// conversion sequence to the parameter's type it is "not implicitly
    /// convertible"; a sequence a converted constant expression may not
    /// use is "not allowed". A value-dependent integral argument may
    /// still be a null pointer constant, so it converts to a pointer,
    /// member pointer or `std::nullptr_t` only by a disallowed
    /// conversion. Narrowing is checked once the value is known; a
    /// type-dependent argument, a parameter of dependent, deduced or
    /// class type are checked once substituted. `Err` after a
    /// diagnostic.
    fn check_value_dependent_nttp_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        e: ExprId,
        at: Loc,
        prior: &[TemplateArg],
    ) -> Result<(), ()> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("check_value_dependent_nttp_arg");
        let ety = self.ast.exprs.get(e).ty();
        if self.is_err_expr(e) || ety == QualType::OVERLOAD || self.ast.types.is_dependent(ety) {
            return Ok(());
        }
        // A type substituted from dependent prior arguments stays
        // dependent: checked once they are substituted.
        if self.nttp_type_pending(p, prior) {
            self.note_written_spec_init_list_expr_dependent(e);
            return Ok(());
        }
        let pty = self.nttp_arg_param_type(tmpl, depth, p, at, prior)?;
        let t = &self.ast.types;
        if !t.is_dependent(pty) && t.as_record(pty).is_some() {
            // [temp.arg.nontype]/2: the initialization of the parameter's
            // object from the argument is checked now (clang's
            // `CheckTemplateArgument`); the value when it is substituted.
            return self.convert_dependent_class_nttp_arg(pty, e, at).map(|_| ());
        }
        if t.is_dependent(pty)
            || matches!(t.canonical_view(pty), TypeView::Auto { .. })
            || self.is_ctad_placeholder(pty)
            || self.placeholder_keyword(pty).is_some()
        {
            self.note_written_spec_init_list_expr_dependent(e);
            return Ok(());
        }
        let from = self.begin_loc(e);
        let from = if from.is_valid() { from } else { at };
        let pdecl = Some(self.ast.decls.get(p).loc());
        let t = &self.ast.types;
        let src = conv::strip_cv(self, ety);
        let nullish = t.is_integral(src)
            && (t.is_pointer(pty) || self.is_member_pointer(pty) || self.is_nullptr_type(pty));
        let (disallowed, reads_value) = if nullish {
            (true, false)
        } else {
            let info = self.arg_info(e);
            let ics = self.try_implicit_conversion(&info, pty, crate::overload::IcsOptions::NONE);
            if ics.is_bad() {
                let d = self
                    .diag(DiagId::sema_cce_not_implicitly_convertible, from)
                    .arg(self.ty_arg(ety))
                    .arg(self.ty_arg(pty))
                    .range(self.expr_range(e));
                let d = self.note_nttp_param(d, pdecl);
                self.emit(d);
                return Err(());
            }
            let reads_value =
                matches!(&ics, Ics::Standard(s) if s.first == FirstStep::LValueToRValue);
            let scs = match ics {
                Ics::Standard(s) => Some(s),
                Ics::UserDefined(u) => Some(u.after),
                _ => None,
            };
            let to = conv::strip_cv(self, pty);
            let t = &self.ast.types;
            let int_like = |q| t.is_integral(q) || t.as_enum(q).is_some();
            let disallowed = scs.is_some_and(|scs| !self.cce_second_allowed(&scs))
                || (int_like(to) && t.is_floating(src))
                || (t.is_floating(to) && int_like(src));
            (disallowed, reads_value)
        };
        if disallowed {
            let d = self
                .diag(DiagId::sema_cce_conversion_not_allowed, from)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(pty));
            let d = self.note_nttp_param(d, pdecl);
            self.emit(d);
            return Err(());
        }
        if reads_value && self.expr_is_value_dependent(e) {
            self.defer_nttp_pattern_reads(e);
        }
        self.extra_parens_template_arg(e, pty);
        Ok(())
    }

    /// `e` converted to the type of non-type parameter `p` as a
    /// converted constant expression ([temp.arg.nontype]/2) and
    /// evaluated. A value designating a templated entity retains the
    /// dependent expression for substitution ([temp.dep.temp]/3).
    fn convert_nttp_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        e: ExprId,
        at: Loc,
        prior: &[TemplateArg],
    ) -> Result<CheckedArg, ()> {
        let mut named = None;
        let r = self.convert_nttp_arg_inner(tmpl, depth, p, e, at, prior, &mut named);
        if r.is_ok()
            && let Some(f) = named
        {
            // Converted here once: an instantiation of the enclosing
            // definition replays the odr-use.
            self.note_template_arg_use(f, self.eloc(e));
        }
        let arg = r?;
        if let ArgView::Value { value, .. } = arg.view()
            && self.const_designates_templated(value)
        {
            return Ok(CheckedArg {
                arg: self.builder().template_arg_by_address(e),
                by_address: true,
            });
        }
        Ok(CheckedArg::ordinary(arg))
    }

    /// Whether `value` points or refers to a templated entity or one of
    /// its subobjects, holds a pointer to such a member, or contains one
    /// of those addresses in an aggregate ([temp.pre]/8).
    pub(crate) fn const_designates_templated(&self, value: kiln_ast::ids::ConstValueId) -> bool {
        use kiln_ast::consts::{PtrBase, Scalar, ValueKind};
        let consts = &self.ast.consts;
        let one = |value| {
            let Some(
                Scalar::Pointer { base: PtrBase::Decl(decl) | PtrBase::Function(decl), .. }
                | Scalar::MemberPtr { member: decl, .. },
            ) = consts.scalar(value)
            else {
                return false;
            };
            self.ast.decls.get(decl).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
        };
        match consts.kind(value) {
            ValueKind::Pointer | ValueKind::MemberPtr => one(value),
            ValueKind::Aggregate => consts.relocs(value).iter().any(|reloc| one(reloc.value)),
            _ => false,
        }
    }

    /// The canonical list is the specialization key: it cannot point to
    /// a pattern's entity. A newly dependent conversion must take the
    /// dependent template-id path before getting here.
    pub(crate) fn assert_specialization_args(&self, tmpl: DeclId, conv: ConvertedArgs, loc: Loc) {
        assert!(
            !conv.by_address && !self.args_designate_templated(conv.canonical),
            "specialization of {} at {loc:?} uses an address from a template pattern",
            self.decl_name(tmpl),
        );
    }

    fn args_designate_templated(&self, args: ArgListId) -> bool {
        self.ast.types.args(args).iter().any(|arg| match arg.view() {
            ArgView::Value { value, .. } => self.const_designates_templated(value),
            ArgView::Pack(pack) => self.args_designate_templated(pack),
            _ => false,
        })
    }

    /// The usual fast path does not trial-convert function template
    /// arguments. Only a nondependent argument naming a local or a
    /// member of a templated entity could need that conversion.
    pub(crate) fn explicit_args_name_templated(&self, args: ArgListId) -> bool {
        use kiln_ast::expr::ExprDeps;
        self.ast.types.args(args).iter().any(|arg| {
            let ArgView::Expr { expr, .. } = arg.view() else { return false };
            let deps = self.ast.exprs.get(expr).deps();
            deps.intersects(ExprDeps::LOCAL.with(ExprDeps::INSTANTIATION))
                && !deps.intersects(
                    ExprDeps::TYPE
                        .with(ExprDeps::VALUE)
                        .with(ExprDeps::ERROR)
                        .with(ExprDeps::UNEXPANDED_PACK),
                )
        })
    }

    /// Convert explicit arguments against the overload set before
    /// deciding whether the template-id is dependent ([temp.dep.temp]/3).
    /// A hit in any candidate suffices. Trap conversion diagnostics and
    /// discard overload or initializer resolutions from the trial.
    pub(crate) fn by_address_fn_args(
        &mut self,
        decls: &[DeclId],
        list: ArgListId,
        loc: Loc,
    ) -> Option<ArgListId> {
        if !self.explicit_args_name_templated(list) {
            return None;
        }
        let written = self.ast.types.args(list).to_vec();
        for &decl in decls {
            let decl = self.ast.strip_shadow(decl);
            if !matches!(self.kind_of(decl), DeclKind::FunctionTemplate | DeclKind::VarTemplate) {
                continue;
            }
            let tmpl = self.ast.first(decl);
            let params = self.template_params(tmpl);
            let depth = self.template_param_depth(tmpl);
            let _ = self.in_sfinae(FrameKind::ExplicitArgSubstitution, tmpl, None, loc, |s| {
                let capture =
                    crate::templ::NttpCapture::for_args(&s.ast, &written, s.inst.stack.len());
                s.nttp_resolve.capture.push(capture);
                let _ = s.trial_explicit_args(tmpl, depth, &params, &written, loc);
                let _ = s.nttp_resolve.capture.pop();
            });
        }
        let marked = self.by_address_written_list(list);
        (marked != list).then_some(marked)
    }

    fn trial_explicit_args(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        params: &[DeclId],
        written: &[TemplateArg],
        loc: Loc,
    ) -> Result<(), ()> {
        let mut prior = Vec::new();
        let mut rest = written;
        for &parm in params {
            if rest.is_empty() {
                break;
            }
            let arg = if let Some(types) = self.expanded_pack_types(parm) {
                let count = types.len().min(rest.len());
                let (pack, next) = rest.split_at(count);
                let mut args = Vec::with_capacity(count);
                for (&arg, ty) in pack.iter().zip(types) {
                    args.push(
                        self.check_expanded_pack_arg(
                            tmpl,
                            depth,
                            parm,
                            arg,
                            loc,
                            &prior,
                            Some(ty),
                        )?
                        .arg,
                    );
                }
                rest = next;
                TemplateArg::pack(self.ast.types.arg_list(&args))
            } else if self.ast.template_parm(parm).is_some_and(|p| p.pack) {
                for &arg in rest {
                    self.check_template_arg(tmpl, depth, parm, arg, loc, &prior)?;
                }
                break;
            } else {
                let arg = self.check_template_arg(tmpl, depth, parm, rest[0], loc, &prior)?.arg;
                rest = &rest[1..];
                arg
            };
            prior.push(arg);
        }
        Ok(())
    }

    /// Give every written argument marked during conversion its new
    /// dependent profile, retaining the spelling and argument order.
    pub(crate) fn by_address_written_list(&mut self, list: ArgListId) -> ArgListId {
        let args = self.ast.types.args(list);
        let mut out = None;
        for i in 0..args.len() {
            let arg = self.ast.types.args(list)[i];
            if let ArgView::Expr { expr, .. } = arg.view()
                && self.expr_is_value_dependent(expr)
                && !self.ast.types.arg_flags(arg).intersects(TypeFlags::DEPENDENT)
            {
                let out = out.get_or_insert_with(|| self.ast.types.args(list).to_vec());
                out[i] = self.builder().template_arg_expr(expr);
            }
        }
        out.map_or(list, |args| self.ast.types.arg_list(&args))
    }

    /// A converted list has one argument per parameter. A dependent
    /// class template-id keeps the pack elements at their written depth.
    pub(super) fn flat_template_args(&self, list: ArgListId) -> Vec<TemplateArg> {
        let mut result = Vec::new();
        for &arg in self.ast.types.args(list) {
            if let ArgView::Pack(elems) = arg.view() {
                result.extend_from_slice(self.ast.types.args(elems));
            } else {
                result.push(arg);
            }
        }
        result
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    fn convert_nttp_arg_inner(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        e: ExprId,
        at: Loc,
        prior: &[TemplateArg],
        named: &mut Option<DeclId>,
    ) -> Result<TemplateArg, ()> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("convert_nttp_arg");
        if self.is_err_expr(e) {
            return Err(());
        }
        let mut pty = self.nttp_arg_param_type(tmpl, depth, p, at, prior)?;
        if self.ast.types.is_dependent(pty) {
            // `template<class T, T V>` with a dependent `T`: converted
            // when substituted.
            return Ok(self.builder().template_arg_expr(e));
        }
        if let Some(arg) = self.substituted_int_nttp_arg(e, pty) {
            return Ok(arg);
        }
        // P2308R1 ([temp.arg.nontype]/1): a braced-init-list
        // copy-list-initializes the parameter (its type deduced first for
        // a class template placeholder).
        let orig_e = e;
        let mut resolved_written: Option<ExprId> = None;
        let e = match self.braced_template_arg(e) {
            Some(l) => {
                if !self.is_ctad_placeholder(pty) && self.placeholder_keyword(pty).is_some() {
                    // `template<auto V>`: deduced as for `auto v = {..};`,
                    // a `std::initializer_list`, never structural (clang
                    // words it as for a missing <initializer_list>).
                    let d = self.diag(DiagId::sema_auto_init_list_deduction, l.lbrace);
                    self.emit(d);
                    return Err(());
                }
                if self.is_ctad_placeholder(pty) {
                    let init = crate::init::Initializer::List(l.clone());
                    pty = self.ctad_for_initializer(pty, &init, false, at).ok_or(())?;
                }
                let note = Some(self.param_decl_note(p));
                let to = conv::strip_cv(self, pty);
                let c = self.init_list_entity(to, &l, l.lbrace, ConvCtx::Argument, note);
                if self.is_err_expr(c) || self.has_errors_in(c) {
                    return Err(());
                }
                resolved_written = Some(c);
                c
            }
            None => e,
        };
        let ety = self.ast.exprs.get(e).ty();
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::tally(
            "nttp",
            format!(
                "{:?} {} <- {}",
                self.ast.exprs.get(e).kind(),
                self.ty_str(pty),
                self.ty_str(ety)
            ),
        );
        let placeholder = pty;
        if matches!(
            self.ast.types.canonical_view(pty),
            TypeView::Auto { keyword: kiln_ast::types::AutoKeyword::Auto, .. }
        ) {
            // `template<auto V>` ([temp.arg.nontype]/1): the type is
            // deduced from the argument (decayed, unqualified); clang's
            // `DeduceAutoType` resolves a function template-id again (when
            // `ety == QualType::OVERLOAD`, `conv::decay` performs that
            // single resolution directly).
            if ety != QualType::OVERLOAD {
                self.rerun_template_id_single(e);
            }
            let d = conv::decay(self, e);
            if self.is_err_expr(d) {
                return Err(());
            }
            pty = conv::strip_cv(self, self.ast.exprs.get(d).ty());
        } else if self.is_ctad_placeholder(pty) {
            // `template<C V>` of a class template `C`
            // ([temp.param]/6.3, [dcl.type.class.deduct]/1): deduced as
            // for a variable `C x = e;`.
            let init = crate::init::Initializer::Expr(e);
            pty = self.ctad_for_initializer(pty, &init, false, at).ok_or(())?;
        } else if self.placeholder_keyword(pty).is_some() {
            // `auto&`, `auto*`, `decltype(auto)`, `const auto&`
            // ([temp.param]/6.3): deduced as for a variable
            // `T x = e;` ([dcl.type.auto.deduct]).
            if let Ok(t) = self.deduce_auto(pty, &[Some(e)], super::auto::AutoInit::Expr) {
                pty = t;
            } else {
                let d = self
                    .diag(DiagId::sema_nttp_deduction_failed, at)
                    .arg(self.decl_name(p))
                    .arg(self.ty_arg(pty))
                    .arg(self.ty_arg(ety))
                    .note(
                        DiagId::note_template_param_here,
                        Span::empty(self.ast.decls.get(p).loc()),
                    );
                self.emit(d);
                return Err(());
            }
        }
        // A deduced array or function type is adjusted to a pointer
        // ([temp.param]/10: `template<decltype(auto) V>` with `D<arr>`
        // has a `T*` parameter; clang's `CheckNonTypeTemplateParameterType`
        // decays it), and top-level cv-qualifiers are ignored ([temp.param]/6).
        if pty != placeholder {
            pty = self.adjust_param_type(pty);
        }
        // A deduced type is checked at the argument ([temp.param]/6.3),
        // naming the parameter (clang `CheckTemplateArgument`).
        if pty != placeholder
            && !self.check_nttp_type_noting(pty, at, Some(self.ast.decls.get(p).loc()))
        {
            return Err(());
        }
        if pty != placeholder {
            pty = self.adjust_nttp_type(pty);
        }
        let t = &self.ast.types;
        if t.as_record(pty).is_some() {
            // [temp.param]/8: a template parameter object (§6.10).
            let r = self.convert_class_nttp_arg(pty, e, at);
            if r.is_ok()
                && let Some(rw) = resolved_written
            {
                self.note_resolved_nttp_expr(orig_e, rw);
            }
            return r;
        }
        if t.is_reference(pty) {
            let r = self.convert_ref_nttp_arg(pty, e, at, Some(self.ast.decls.get(p).loc()));
            if r.is_ok()
                && let Some(rw) = resolved_written
            {
                self.note_resolved_nttp_expr(orig_e, rw);
            }
            return r;
        }
        // An overload set resolves against the parameter's type
        // ([temp.arg.nontype]/2, [over.over]/1.5); with no match it has no
        // implicit conversion (`A<f>` for an `int`, a non-template
        // `g<int>` recovered from a typo; WP-420).
        let (e, ety) = if ety == QualType::OVERLOAD && !t.is_dependent(pty) {
            let r = self.address_match(e, pty).and_then(|_| {
                self.resolve_address_of_overloaded(e, pty, false, AddrCtx::Convert, at)
            });
            let Some(r) = r else {
                let d = self
                    .diag(DiagId::sema_cce_not_implicitly_convertible, self.begin_loc(e))
                    .arg(self.ty_arg(ety))
                    .arg(self.ty_arg(pty))
                    .range(self.expr_range(e));
                let d = self.note_nttp_param(d, Some(self.ast.decls.get(p).loc()));
                self.emit(d);
                return Err(());
            };
            if self.is_err_expr(r) {
                return Err(());
            }
            self.forget_template_id(r);
            resolved_written = Some(r);
            (r, self.ast.exprs.get(r).ty())
        } else {
            (e, ety)
        };
        if self.in_template() && self.unevaluated == 0 {
            *named = self.referenced_decl_of_callee(e).filter(|&f| self.kind_of(f).is_function());
        }
        let t = &self.ast.types;
        // clang `CheckConvertedConstantExpression`: an argument with no
        // implicit conversion sequence to the parameter's type
        // ([temp.arg.nontype]/2, [expr.const]/12) is diagnosed as such.
        if ety != QualType::OVERLOAD && !t.is_dependent(ety) {
            let info = self.arg_info(e);
            let ics = self.try_implicit_conversion(&info, pty, crate::overload::IcsOptions::NONE);
            if ics.is_bad() {
                // At the argument (`From->getBeginLoc()`), also when the
                // template-id is substituted.
                let from = self.begin_loc(e);
                let from = if from.is_valid() { from } else { at };
                // A function template-id resolved early is still clang's
                // overload set (`A<tf<int>>`, `A<&tf<int>>`).
                let shown =
                    if self.overload_set_of(e).is_some() { QualType::OVERLOAD } else { ety };
                let d = self
                    .diag(DiagId::sema_cce_not_implicitly_convertible, from)
                    .arg(self.ty_arg(shown))
                    .arg(self.ty_arg(pty))
                    .range(self.expr_range(e));
                let d = self.note_nttp_param(d, Some(self.ast.decls.get(p).loc()));
                self.emit(d);
                return Err(());
            }
            // clang `CheckConvertedConstantConversions` ([expr.const]/12):
            // a pointer or member pointer conversion only from
            // `std::nullptr_t` (so not `S*` to `const void*` or to a base
            // pointer), a boolean conversion only from an integral or
            // unscoped enumeration type. The sequence after a user-defined
            // conversion is the one checked.
            let scs = match ics {
                Ics::Standard(s) => Some(s),
                Ics::UserDefined(u) => Some(u.after),
                _ => None,
            };
            if let Some(scs) = scs
                && !self.cce_second_allowed(&scs)
            {
                let from = self.begin_loc(e);
                let from = if from.is_valid() { from } else { at };
                let shown =
                    if self.overload_set_of(e).is_some() { QualType::OVERLOAD } else { ety };
                let d = self
                    .diag(DiagId::sema_cce_conversion_not_allowed, from)
                    .arg(self.ty_arg(shown))
                    .arg(self.ty_arg(pty));
                let d = self.note_nttp_param(d, Some(self.ast.decls.get(p).loc()));
                self.emit(d);
                return Err(());
            }
        }
        let t = &self.ast.types;
        if t.is_array(ety) && !t.is_pointer(pty) {
            // An array converts only to a pointer, a class (above) or a
            // reference (above) parameter; to `bool` the conversion is not
            // allowed (above): no conversion remains ([temp.arg.nontype]/2,
            // [expr.const]/12), as for an argument whose type is still
            // dependent where the conversion was not tried.
            let d = self
                .diag(DiagId::sema_cce_not_implicitly_convertible, self.begin_loc(e))
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(pty))
                .range(self.expr_range(e));
            let d = self.note_nttp_param(d, Some(self.ast.decls.get(p).loc()));
            self.emit(d);
            return Err(());
        }
        let pty = conv::strip_cv(self, pty);
        let c = self.in_cce(|s| conv::lvalue_to_rvalue(s, e));
        let cty = conv::strip_cv(self, self.ast.exprs.get(c).ty());
        let t = &self.ast.types;
        let int_like = |q| t.is_integral(q) || t.as_enum(q).is_some();
        if (int_like(pty) && t.is_floating(cty)) || (t.is_floating(pty) && int_like(cty)) {
            let d = self
                .diag(DiagId::sema_cce_conversion_not_allowed, at)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(pty));
            let d = self.note_nttp_param(d, Some(self.ast.decls.get(p).loc()));
            self.emit(d);
            return Err(());
        }
        // C++98 has no converted constant expressions: an argument
        // converts as an initialization, narrowing allowed ([temp.arg.nontype]/5
        // in C++03; clang checks narrowing only since C++11).
        let cxx11 = self.std >= kiln_lex::Std::Cxx11;
        // The operand whose value a narrowing check reads; folded only
        // once the full-expression has ended (below), when its odr-uses
        // are decided and its temporaries' cleanups are attached (as a
        // case value, WP-1606): a fold before would compile the operand
        // as it stood then.
        let narrow_from = (cxx11 && t.is_integral(pty) && int_like(cty)).then_some(c);
        let c = match self.in_cce(|s| conv::implicit_convert(s, c, pty, ConvCtx::Initialization)) {
            Ok(c) => c,
            Err(err) => {
                self.emit_conv_error(err, at);
                return Err(());
            }
        };
        // If `[over.over]` retargeted an early-resolved function template-id
        // during conversion, record the rewritten expression so the written
        // template argument AST agrees with `written_refs` (WP-5027).
        if resolved_written.is_none() && self.overload_set_of(orig_e).is_some() {
            let mut rw = c;
            while self.ast.exprs.get(rw).kind() == kiln_ast::expr::ExprKind::ImplicitCastExpr {
                rw = self.ast.exprs.operand(rw);
            }
            if rw != orig_e {
                resolved_written = Some(rw);
            }
        }
        // After a user-defined conversion the standard conversion that
        // follows it narrows from the conversion function's result
        // (`Z<CI{}>` with `operator int` to `bool`; clang
        // `getNarrowingKind` on `ICS.UserDefined.After`).
        let udc_from = if cxx11
            && self.ast.types.as_record(cty).is_some()
            && self.ast.types.is_integral(pty)
        {
            let from = self.ignore_paren_imp_casts(c);
            let t = &self.ast.types;
            let fty = conv::strip_cv(self, self.ast.exprs.get(from).ty());
            (from != c && (t.is_integral(fty) || t.as_enum(fty).is_some())).then_some(from)
        } else {
            None
        };
        let outer = std::mem::replace(&mut self.capture_reads_variable, true);
        let c = self.act_on_constant_full_expr(c);
        self.capture_reads_variable = outer;
        if let Some(from) = udc_from
            && let Some(raw) = self.fold_int(from)
            && !self.int_fits(pty, raw)
        {
            let d = self
                .diag(DiagId::sema_cce_narrowing_value, at)
                .arg("non-type template argument")
                .arg(raw.to_string())
                .arg(self.ty_arg(pty));
            self.emit(d);
        }
        // After the full-expression's conversion warnings, as in clang
        // (`BuildConvertedConstantExpression`): `ext_cce_narrowing` (a
        // `-Wc++11-narrowing` error by default) recovers with the
        // converted value.
        let narrowed =
            narrow_from.and_then(|n| self.fold_int(n)).filter(|&r| !self.int_fits(pty, r));
        if let Some(raw) = narrowed {
            let d = self
                .diag(DiagId::sema_cce_narrowing_value, at)
                .arg("non-type template argument")
                .arg(raw.to_string())
                .arg(self.ty_arg(pty));
            self.emit(d);
        }
        if self.is_err_expr(c) {
            return Err(());
        }
        if let Some(v) = self.defining_class_member_ptr(c, pty) {
            if self.invalid_immediate_template_arg(v, false, at) {
                return Err(());
            }
            if let Some(rw) = resolved_written {
                self.note_resolved_nttp_expr(orig_e, rw);
            }
            return Ok(TemplateArg::value(self.ast.types.canonical(pty), v));
        }
        match self.eval_const(c, EvalContext::converted(at)) {
            Ok(v) if self.invalid_template_arg_base(v, false, at) => Err(()),
            Ok(v) if self.pre_cxx20_address_arg(v, e, pty, Some(self.ast.decls.get(p).loc())) => {
                Err(())
            }
            Ok(v) => {
                if let Some(rw) = resolved_written {
                    self.note_resolved_nttp_expr(orig_e, rw);
                }
                let rej = self.last_eval_rejected();
                self.note_expr_eval_rejected(e, rej);
                // Integral values are re-interned at the canonical type so
                // equal arguments have equal ids (the specialization key).
                let canon = self.ast.types.canonical(pty);
                let t = &self.ast.types;
                let v = match self.const_int(v) {
                    Some(i) if t.is_integral(canon) || t.as_enum(canon).is_some() => {
                        self.int_const(canon, i)
                    }
                    _ => self.undecayed_void_ptr_arg(v),
                };
                self.note_reflection_arg_key(v, at)?;
                Ok(TemplateArg::value(canon, v))
            }
            // clang does not evaluate an argument that contains errors: a
            // variable whose initializer names an invalid declaration (a
            // variable template specialization that failed to
            // instantiate) was already diagnosed.
            Err(_) if self.refers_to_invalid_var(c) => Err(()),
            Err(f) => {
                let d = self.diag(DiagId::sema_expr_not_cce, at).arg("non-type template argument");
                let d = Self::with_failure_notes(d, f);
                self.emit(d);
                Err(())
            }
        }
    }

    pub(super) fn note_reflection_arg_key(
        &mut self,
        value: kiln_ast::ConstValueId,
        at: Loc,
    ) -> Result<(), ()> {
        if self.ast.reflections.len() == 1 {
            return Ok(());
        }
        let key = self.ast.consts.reflection_arg_key(value).map_err(|_| {
            self.emit(self.diag(DiagId::sema_expr_not_cce, at).arg("non-type template argument"));
        })?;
        self.ast.types.note_reflection_arg_key(value, key);
        Ok(())
    }

    /// [temp.arg.nontype]/6: a pointer argument `v` (or the address a
    /// `reference` argument binds), and every pointer or reference
    /// subobject of a class-type (or array) argument `v` at any depth
    /// (bases, members, array elements, a union's active member), must
    /// not point to a string literal, the result of a `typeid`
    /// expression, a predefined `__func__` variable or a temporary object
    /// (or a subobject of one). The object of a tuple-like binding's
    /// holding variable under CWG 3135 is that variable's, not a temporary
    /// ([`kiln_ast::Ast::holding_object`]).
    /// Diagnosed at `at` as clang's `err_constexpr_invalid_template_arg`
    /// ("pointer to subobject of string literal is not allowed in a
    /// template argument"), once, for the first such subobject in layout
    /// order (clang `CheckEvaluationResult` stops at the first); in a
    /// deduction it is the substitution failure of the explicitly
    /// specified argument.
    pub(crate) fn invalid_template_arg_base(
        &mut self,
        v: kiln_ast::ids::ConstValueId,
        reference: bool,
        at: Loc,
    ) -> bool {
        let found = match self.ast.consts.aggregate(v) {
            Some(img) => img.relocs.iter().find_map(|r| self.invalid_arg_pointer(r.value, false)),
            None => self.invalid_arg_pointer(v, reference),
        };
        let Some((reference, sub, what)) = found else {
            return false;
        };
        let d = self
            .diag(DiagId::sema_constexpr_invalid_template_arg, at)
            .arg(if reference { "reference" } else { "pointer" })
            .arg(if sub { "subobject of " } else { "" })
            .arg(what);
        self.emit(d);
        true
    }

    fn check_value_nttp_arg(
        &mut self,
        p: DeclId,
        ty: QualType,
        value: kiln_ast::ids::ConstValueId,
        at: Loc,
        a: TemplateArg,
    ) -> Result<TemplateArg, ()> {
        let reference = self.ast.types.is_reference(ty)
            || self.ast.decls.get(p).ty().is_some_and(|q| self.ast.types.is_reference(q));
        if self.invalid_immediate_template_arg(value, reference, at) {
            return Err(());
        }
        self.note_reflection_arg_key(value, at)?;
        Ok(a)
    }

    /// [expr.const]/13-14 before P4101R1: a non-type template argument value
    /// (scalar pointer, reference, member pointer, or an aggregate holding one
    /// at any depth) must not point to, refer to, or name an immediate
    /// function. Covers fast paths (`defining_class_member_ptr`) and cached
    /// `ArgView::Value` arguments formed before an immediate-escalating
    /// specialization was defined.
    pub(crate) fn invalid_immediate_template_arg(
        &mut self,
        v: kiln_ast::ids::ConstValueId,
        reference: bool,
        at: Loc,
    ) -> bool {
        if self.reflection {
            return false;
        }
        let Some((is_ref, f)) = self.first_immediate_fn_in_const(v, reference, at) else {
            return false;
        };
        let what = if is_ref { "reference" } else { "pointer" };
        let d = self
            .diag(DiagId::sema_expr_not_cce, at)
            .arg("non-type template argument")
            .note(
                format!("{what} to a consteval declaration is not a constant expression"),
                Span::empty(at),
            )
            .note("declared here", Span::empty(self.ast.decls.get(f).loc()));
        self.emit(d);
        true
    }

    fn first_immediate_fn_in_const(
        &mut self,
        v: kiln_ast::ids::ConstValueId,
        reference: bool,
        at: Loc,
    ) -> Option<(bool, DeclId)> {
        use kiln_ast::consts::{ConstValue, MemberKind, PtrBase, Scalar};
        let mut stack = vec![(v, reference)];
        let mut seen_vals = kiln_source::fx::FxHashSet::default();
        let mut seen_decls = kiln_source::fx::FxHashSet::default();
        while let Some((cur, is_ref)) = stack.pop() {
            match self.ast.consts.get(cur) {
                ConstValue::Aggregate(_) if !seen_vals.insert(cur) => {}
                ConstValue::Aggregate(img) => {
                    let relocs: Vec<_> = img.relocs.iter().map(|r| (r.value, false)).collect();
                    stack.extend(relocs.into_iter().rev());
                }
                ConstValue::Scalar(Scalar::Pointer { ty, base, .. }) => match base {
                    PtrBase::Function(f) => {
                        let r = is_ref || self.ast.types.is_reference(ty);
                        if self.ensure_immediate_fn_checked(f, at) {
                            return Some((r, f));
                        }
                    }
                    PtrBase::Decl(d) | PtrBase::Temporary(d) => {
                        if seen_decls.insert(d)
                            && let Some(ov) = self.ast.object_value(d)
                        {
                            stack.push((ov, false));
                        }
                    }
                    PtrBase::Const(cv) => stack.push((cv, false)),
                    _ => {}
                },
                ConstValue::Scalar(Scalar::MemberPtr {
                    member,
                    kind: MemberKind::Function,
                    ..
                }) => {
                    if self.ensure_immediate_fn_checked(member, at) {
                        return Some((false, member));
                    }
                }
                ConstValue::Scalar(_) => {}
            }
        }
        None
    }

    pub(crate) fn ensure_immediate_fn_checked(&mut self, f: DeclId, at: Loc) -> bool {
        let may_escalate = self.ast.decls.function(f).is_some_and(|x| {
            x.spec.constexpr_kind() != kiln_ast::decl::ConstexprKind::Consteval
                && !x.spec.escalated()
                && (x.spec.constexpr_kind() == kiln_ast::decl::ConstexprKind::Constexpr
                    || x.spec.defaulted() != kiln_ast::decl::Defaulted::No)
        });
        if may_escalate && self.ast.definition(f).is_none() {
            self.instantiate_function_definition(f, at);
        }
        self.is_immediate_fn(f)
            || self.ast.definition(f).is_some_and(|def| def != f && self.is_immediate_fn(def))
    }

    /// Before C++20, the address a pointer or reference argument `v`
    /// (written as `e`, for a parameter of type `pty`) designates: C++17
    /// [temp.arg.nontype]/2 forbids a subobject (a base, a member, an
    /// array element other than the first one an array decays to, one
    /// past the end; clang `err_non_type_template_arg_subobject`); C++98
    /// to C++14 [temp.arg.nontype]/1 require the form `&`id-expression,
    /// an id-expression of array or function type, or for a reference an
    /// id-expression (clang `CheckTemplateArgumentAddressOfObjectOrFunction`:
    /// "does not refer to any declaration", "must have its address
    /// taken", noting the parameter at `ploc`), and before C++11 no null
    /// pointer; a substituted parameter stands for its argument's form
    /// (`&x`), so a value-dependent argument is checked once
    /// substituted (`*q` for `int& R`). Before C++17 a pointer to member
    /// is checked by [`Self::pre_cxx17_member_pointer_arg`]; before C++11
    /// extra parentheses are an extension. True when diagnosed. From C++20
    /// on nothing is checked.
    pub(crate) fn pre_cxx20_address_arg(
        &mut self,
        v: kiln_ast::ids::ConstValueId,
        e: ExprId,
        pty: QualType,
        ploc: Option<Loc>,
    ) -> bool {
        use kiln_ast::consts::{PtrBase, Scalar};
        use kiln_ast::expr::ExprKind;
        if self.std >= kiln_lex::Std::Cxx20 {
            return false;
        }
        self.extra_parens_template_arg(e, pty);
        if self.std < kiln_lex::Std::Cxx17 && self.is_member_pointer(pty) {
            return self.pre_cxx17_member_pointer_arg(v, e);
        }
        let scalar = self.ast.consts.scalar(v);
        if self.std < kiln_lex::Std::Cxx11
            && matches!(scalar, Some(Scalar::Null { .. }))
            && self.ast.types.is_pointer(pty)
        {
            // C++03 [temp.arg.nontype]/1 has no null pointer form.
            let x = self.address_arg_operand(e, false).0;
            let d = self.diag(DiagId::sema_template_arg_not_decl_ref, self.begin_loc(x));
            let d = self.note_nttp_param(d, ploc);
            self.emit(d);
            return true;
        }
        let Some(Scalar::Pointer { ty, base, offset, past, designated, .. }) = scalar else {
            return false;
        };
        let t = &self.ast.types;
        let reference = t.is_reference(pty);
        if self.std >= kiln_lex::Std::Cxx17 {
            let PtrBase::Decl(d) = base else { return false };
            let Some(whole) = self.ast.decls.get(d).ty() else { return false };
            let whole = t.canonical(whole).without_quals();
            let Some(obj) = designated.or_else(|| t.pointee(ty)) else { return false };
            let obj = t.canonical(obj).without_quals();
            let decayed = !reference
                && t.element(whole).is_some_and(|el| t.canonical(el).without_quals() == obj);
            if offset == 0 && !past && (obj == whole || decayed) {
                return false;
            }
            let mut what = String::new();
            let opts = kiln_ast::consts::PrintOptions::with_style(
                kiln_ast::consts::PrintStyle::TemplateArg,
            );
            self.ast.consts.print(v, &self.ast.strings, &self.ast, &opts, &mut what);
            let d = self
                .diag(DiagId::sema_non_type_template_arg_subobject, self.begin_loc(e))
                .arg(what);
            self.emit(d);
            return true;
        }
        if !matches!(base, PtrBase::Decl(_) | PtrBase::Function(_)) {
            return false;
        }
        let (x, address_taken) = self.address_arg_operand(e, !reference);
        let at = self.begin_loc(x);
        let id = self.ignore_paren_imp_casts(x);
        // An overload set names a function too (resolved against the
        // parameter after this form is read, for a reference).
        let names = |k| matches!(k, ExprKind::DeclRefExpr | ExprKind::UnresolvedLookupExpr);
        if address_taken {
            if names(self.ast.exprs.get(x).kind()) {
                return false;
            }
        } else if names(self.ast.exprs.get(id).kind()) {
            let xty = self.ast.exprs.get(id).ty();
            let t = &self.ast.types;
            if reference || xty == QualType::OVERLOAD || t.is_array(xty) || t.is_function(xty) {
                return false;
            }
            let d = self.diag(DiagId::sema_template_arg_not_address_of, at).arg(self.ty_arg(pty));
            let d = self.note_nttp_param(d, ploc);
            self.emit(d);
            return true;
        }
        let d = self.diag(DiagId::sema_template_arg_not_decl_ref, at);
        let d = self.note_nttp_param(d, ploc);
        self.emit(d);
        true
    }

    /// The operand of the address form of a pointer, reference or pointer
    /// to member argument `e` ([temp.arg.nontype]/1 before C++17, "ignoring
    /// parentheses"; clang `CheckTemplateArgumentAddressOfObjectOrFunction`):
    /// implicit conversions and parentheses dropped, a substituted
    /// parameter replaced by its argument, and with `addr` a leading `&`
    /// taken off (then substituted parameters again). The flag is whether
    /// the `&` was there.
    fn address_arg_operand(&self, e: ExprId, addr: bool) -> (ExprId, bool) {
        use kiln_ast::expr::{ExprKind, UnaryOp};
        let mut x = self.ignore_parens(self.ignore_imp_casts_only(e));
        x = self.strip_subst_nttp(x);
        let mut taken = false;
        if addr
            && self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == UnaryOp::AddrOf
        {
            x = self.strip_subst_nttp(self.ast.exprs.operand(x));
            taken = true;
        }
        (x, taken)
    }

    /// `e` with its implicit casts (and `ConstantExpr` wrappers) dropped,
    /// parentheses kept (clang `IgnoreImpCasts`).
    fn ignore_imp_casts_only(&self, e: ExprId) -> ExprId {
        use kiln_ast::expr::ExprKind;
        let mut e = e;
        for _ in 0..256 {
            match self.ast.exprs.get(e).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr => {
                    e = self.ast.exprs.operand(e);
                }
                _ => break,
            }
        }
        e
    }

    /// A substituted non-type parameter replaced by its argument, the
    /// argument's implicit casts dropped, repeatedly.
    fn strip_subst_nttp(&self, e: ExprId) -> ExprId {
        use kiln_ast::expr::ExprKind;
        let mut e = e;
        for _ in 0..256 {
            if self.ast.exprs.get(e).kind() != ExprKind::SubstNonTypeTemplateParmExpr {
                break;
            }
            e = self.ignore_imp_casts_only(self.ast.exprs.subst_replacement(e));
        }
        e
    }

    /// Before C++11, parentheses around a pointer, reference or pointer
    /// to member argument `e` (C++03 [temp.arg.nontype]/1 has none; C++11
    /// allows them): clang's `ext_template_arg_extra_parens`, once, at the
    /// outermost parenthesis. Also for a value-dependent argument, which
    /// is checked again once substituted.
    pub(crate) fn extra_parens_template_arg(&mut self, e: ExprId, pty: QualType) {
        if self.std >= kiln_lex::Std::Cxx11 {
            return;
        }
        let t = &self.ast.types;
        if !(t.is_pointer(pty) || t.is_reference(pty) || self.is_member_pointer(pty)) {
            return;
        }
        let x = self.ignore_imp_casts_only(e);
        if self.ast.exprs.get(x).kind() == kiln_ast::expr::ExprKind::ParenExpr {
            let d = self
                .diag(DiagId::sema_ext_template_arg_extra_parens, self.begin_loc(x))
                .per_instantiation();
            self.emit(d);
        }
    }

    /// Before C++17, a pointer to member argument `e` of value `v`
    /// ([temp.arg.nontype]/1: "a pointer to member expressed as described
    /// in [expr.unary.op]", i.e. `&C::m`, or the name of a non-type
    /// template parameter; from C++11 also a null member pointer value;
    /// clang `CheckTemplateArgumentPointerToMember`): any other form is
    /// clang's `err_template_arg_not_pointer_to_member_form` at the
    /// argument. A substituted parameter stands for its argument. True
    /// when diagnosed.
    fn pre_cxx17_member_pointer_arg(&mut self, v: kiln_ast::ids::ConstValueId, e: ExprId) -> bool {
        use kiln_ast::consts::Scalar;
        use kiln_ast::expr::{ExprKind, UnaryOp};
        let x0 = self.ignore_parens(self.ignore_imp_casts_only(e));
        let x = self.strip_subst_nttp(x0);
        if x != x0 {
            return false;
        }
        let ok = match self.ast.exprs.get(x).kind() {
            ExprKind::UnaryOperator if self.ast.exprs.unary_op(x) == UnaryOp::AddrOf => {
                let r = self.ast.exprs.operand(x);
                self.ast.exprs.get(r).kind() == ExprKind::DeclRefExpr
                    && self.ast.exprs.decl_ref_extra(r).is_some_and(|x| x.qualifier.is_some())
            }
            ExprKind::DeclRefExpr => {
                self.kind_of(self.ast.exprs.decl(x)) == DeclKind::NonTypeTemplateParm
            }
            _ => false,
        };
        let null = self.std >= kiln_lex::Std::Cxx11
            && matches!(self.ast.consts.scalar(v), Some(Scalar::Null { .. }));
        if ok || null {
            return false;
        }
        let d = self.diag(DiagId::sema_template_arg_not_pointer_to_member_form, self.begin_loc(x));
        self.emit(d);
        true
    }

    /// Whether the pointer or reference value `v` points to an object a
    /// template argument may not designate ([temp.arg.nontype]/6): the
    /// diagnostic's `(reference, subobject, what)` when it does. A
    /// reference subobject's value has the reference type.
    fn invalid_arg_pointer(
        &self,
        v: kiln_ast::ids::ConstValueId,
        reference: bool,
    ) -> Option<(bool, bool, String)> {
        use kiln_ast::consts::{PtrBase, Scalar};
        let Some(Scalar::Pointer { ty, base, offset, past, .. }) = self.ast.consts.scalar(v) else {
            return None;
        };
        let t = &self.ast.types;
        let reference = reference || t.is_reference(ty);
        let pointee = t.pointee(ty).map(|p| t.canonical(p).without_quals());
        let to_array = pointee.is_some_and(|p| t.is_array(p));
        // A subobject when the designator path is not empty (clang
        // "subobject of"): the pointer is offset, past the end, or of
        // another type than the complete object (`&tmp.first`).
        let whole = |obj: Option<QualType>| {
            offset == 0
                && !past
                && obj.is_some_and(|o| Some(t.canonical(o).without_quals()) == pointee)
        };
        let (what, sub) = match base {
            PtrBase::StringLit { origin, .. } => {
                let what = match self.predefined_of(origin) {
                    Some(k) => format!("predefined '{}' variable", k.spelling()),
                    None => "string literal".to_owned(),
                };
                (what, !to_array || offset != 0 || past)
            }
            PtrBase::TypeInfo(_) => ("type_info object".to_owned(), offset != 0 || past),
            // The object of a CWG 3135 holding variable (a tuple-like
            // binding whose `get` returns a prvalue) is that variable, no
            // temporary object ([dcl.struct.bind]/7; WP-1829).
            PtrBase::Temporary(d) if self.ast.holding_object(d).is_some() => return None,
            PtrBase::Temporary(d) => {
                ("temporary object".to_owned(), !whole(self.ast.decls.get(d).ty()))
            }
            _ => return None,
        };
        Some((reference, sub, what))
    }

    /// The kind of the `PredefinedExpr` (`__func__`) whose value is the
    /// `StringLiteral` `lit`, if any: [`Sema::act_on_predefined_expr`]
    /// builds the literal immediately before its `PredefinedExpr`.
    fn predefined_of(&self, lit: ExprId) -> Option<kiln_ast::expr::PredefinedKind> {
        use kiln_ast::expr::ExprKind;
        use kiln_ast::ids::RawId;
        let next = ExprId::from_raw(lit.raw().checked_add(1)?)?;
        if next.raw() as usize > self.ast.exprs.len()
            || self.ast.exprs.get(next).kind() != ExprKind::PredefinedExpr
            || self.ast.exprs.predefined_name(next) != Some(lit)
        {
            return None;
        }
        Some(self.ast.exprs.predefined_kind(next))
    }

    /// The value of `c`, a converted argument of member pointer type
    /// `pty`, when it is `&C::m` (of exactly that type) and `C` is still
    /// being defined (boost.intrusive's `member_hook<C, H, &C::hook>` in
    /// `C`'s own body): the member itself, as clang's
    /// `APValue::MemberPointer` holds it. The Oven would need `C`'s
    /// layout, which it does not have yet (WP-726). `None` otherwise.
    fn defining_class_member_ptr(
        &mut self,
        c: ExprId,
        pty: QualType,
    ) -> Option<kiln_ast::ids::ConstValueId> {
        use kiln_ast::consts::{MemberKind, Scalar};
        use kiln_ast::expr::{ExprKind, UnaryOp};
        let canon = self.ast.types.canonical(pty);
        let TypeView::MemberPointer { class, .. } = self.ast.types.view(canon.ty()) else {
            return None;
        };
        if self.is_complete(QualType::unqual(class)) {
            return None;
        }
        let x = self.ignore_paren_imp_casts(c);
        if self.ast.types.canonical(self.ety(x)) != canon
            || self.ast.exprs.get(x).kind() != ExprKind::UnaryOperator
            || self.ast.exprs.unary_op(x) != UnaryOp::AddrOf
        {
            return None;
        }
        let r = self.ast.exprs.operand(x);
        if self.ast.exprs.get(r).kind() != ExprKind::DeclRefExpr {
            return None;
        }
        let d = self.ast.exprs.decl(r);
        let kind = match self.kind_of(d) {
            DeclKind::Field => MemberKind::Data,
            DeclKind::CXXMethod => MemberKind::Function,
            _ => return None,
        };
        let member = self.ast.first(d);
        self.ast
            .consts
            .push_scalar(Scalar::MemberPtr { ty: canon, member, kind, derived: false, path: &[] })
            .ok()
    }

    /// The converted argument of an integral parameter of type `pty` for
    /// `e`, an already-substituted parameter whose value is a plain
    /// integer literal of exactly that type (`get<I>` with `I` from an
    /// enclosing specialization): the value the full conversion below
    /// computes, without building and evaluating the converted constant
    /// expression (WP-657). `None` falls back to the full path, as does
    /// anything the full path would act on beyond `e` itself (pending
    /// member references, deleted-function notes, misaligned members,
    /// potential captures) and [`Sema::full_deduction`].
    fn substituted_int_nttp_arg(&mut self, e: ExprId, pty: QualType) -> Option<TemplateArg> {
        use kiln_ast::expr::ExprKind;
        if self.full_deduction
            || self.ast.exprs.get(e).kind() != ExprKind::SubstNonTypeTemplateParmExpr
            || !self.member_refs.is_empty()
            || self.special.has_pending()
            || !self.misaligned.is_empty()
            || !self.potential_caps.is_empty()
        {
            return None;
        }
        let r = self.ast.exprs.subst_replacement(e);
        if self.ast.exprs.get(r).kind() != ExprKind::IntegerLiteral {
            return None;
        }
        let v = i128::from(self.ast.exprs.int_value(r)?);
        let canon = self.ast.types.canonical(conv::strip_cv(self, pty));
        let same = |s: &Self, x: ExprId| {
            let q = conv::strip_cv(s, s.ast.exprs.get(x).ty());
            s.ast.types.canonical(q) == canon
        };
        let t = &self.ast.types;
        if !t.is_integral(canon)
            || t.as_enum(canon).is_some()
            || t.builtin(canon).is_none()
            || !same(self, e)
            || !same(self, r)
            || !self.int_fits(canon, v)
        {
            return None;
        }
        Some(TemplateArg::value(canon, self.int_const(canon, v)))
    }

    /// Whether the second conversion of `scs` may appear in a converted
    /// constant expression of pointer, member pointer, reference or
    /// `bool` type ([expr.const]/12; clang
    /// `CheckConvertedConstantConversions`, its pointer, derived-to-base,
    /// boolean and floating-integral rows: the callers also compare the
    /// argument's own type, which misses the floating-integral step after
    /// a user-defined conversion; narrowing is checked by them). A reference bound to a base subobject of its
    /// referent is a derived-to-base conversion ([over.ics.ref]/1), not
    /// one of the conversions [expr.const]/12 lists (WP-561).
    pub(crate) fn cce_second_allowed(&self, scs: &StandardConversion) -> bool {
        match scs.second {
            // [expr.const]/12 lists no floating-integral conversion, also
            // after a user-defined conversion (`operator double()` for an
            // `int` parameter; clang `ICK_Floating_Integral`).
            SecondStep::DerivedToBase | SecondStep::FloatingIntegral => false,
            SecondStep::PointerConversion | SecondStep::MemberPointerConversion => {
                self.is_nullptr_type(scs.from)
            }
            SecondStep::BooleanConversion => {
                self.ast.types.is_integral(scs.from) || conv::is_unscoped_enum(self, scs.from)
            }
            _ => true,
        }
    }

    /// The default argument of parameter `p`, substituted with the
    /// arguments before it ([temp.arg.general]/9) and converted.
    ///
    /// In a cleanup context of its own: the temporaries of the default are
    /// not those of the full-expression whose overload resolution uses it
    /// (clang `SubstDefaultTemplateArgument` enters a `ConstantEvaluated`
    /// context; spec/sema-class.md §5.3), with its own pending odr-uses.
    pub(crate) fn default_template_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        def: TemplateArg,
        loc: Loc,
        prior: &[TemplateArg],
    ) -> Result<TemplateArg, ()> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("default_template_arg");
        // A default taken outside a template-id's argument list (template
        // template argument deduction, default-argument checking) reads
        // the template's head bit across all template kinds
        // (spec/ast.md §18.14.11, WP-5106, WP-5095).
        self.note_template_head_bit(tmpl);
        self.default_template_arg_impl(tmpl, depth, p, def, loc, None, prior)
            .map(|checked| checked.arg)
    }

    /// [`Self::default_template_arg`] with prior arguments that came from
    /// `rest` (a specialization's, or a deduction's) rather than from a
    /// template-id's conversion: the spelling of the default's key
    /// (spec/ast.md §18.14.13).
    #[allow(clippy::too_many_arguments, reason = "mirrors default_template_arg")]
    pub(crate) fn default_template_arg_from(
        &mut self,
        rest: kiln_ast::written_refs::SpellingRest,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        def: TemplateArg,
        loc: Loc,
        prior: &[TemplateArg],
    ) -> Result<TemplateArg, ()> {
        let saved = self.templ.default_rest.replace(rest);
        let r = self.default_template_arg(tmpl, depth, p, def, loc, prior);
        self.templ.default_rest = saved;
        r
    }

    /// [`Self::default_template_arg`] for a template-id's argument list
    /// (clang `CheckTemplateArgumentList`): the substituted default is
    /// checked under a "while checking a default template argument used
    /// here" frame at the template-id's `>`, `r_angle`
    /// (`DefaultTemplateArgumentChecking`); substituting it is the
    /// "in instantiation of default argument" frame at the name, `loc`.
    #[allow(clippy::too_many_arguments, reason = "mirrors default_template_arg")]
    fn checked_default_template_arg(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        def: TemplateArg,
        loc: Loc,
        r_angle: Loc,
        prior: &[TemplateArg],
    ) -> Result<CheckedArg, ()> {
        self.note_conv_default(prior.len());
        self.default_template_arg_impl(tmpl, depth, p, def, loc, Some(r_angle), prior)
    }

    #[allow(clippy::too_many_arguments, reason = "mirrors default_template_arg")]
    fn default_template_arg_impl(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        def: TemplateArg,
        loc: Loc,
        checking: Option<Loc>,
        prior: &[TemplateArg],
    ) -> Result<CheckedArg, ()> {
        self.push_cleanups();
        // Nor are the pending odr-use checks of that full-expression its
        // own: a name the call's arguments use, such as a constexpr local
        // named in a lambda, is resolved at the end of the call's
        // full-expression ([basic.def.odr]/5), not here.
        let outer_odr = std::mem::take(&mut self.pending_odr);
        let outer_tid = std::mem::take(&mut self.special.pending_tid_uses);
        let r = self.default_template_arg_in(tmpl, depth, p, def, loc, checking, prior);
        let inner = std::mem::replace(&mut self.pending_odr, outer_odr);
        self.pending_odr.extend(inner);
        let inner = std::mem::replace(&mut self.special.pending_tid_uses, outer_tid);
        self.special.pending_tid_uses.extend(inner);
        self.pop_cleanups();
        r
    }

    /// Whether default argument `def` of parameter `p` of `tmpl` is
    /// substituted at each use: `(dependent, retargetable)`. A
    /// non-dependent early-resolved multi-template function template-id
    /// default whose parameter type is dependent
    /// (`template<class Sig, Sig P = m<int>>`) can retarget to different
    /// templates per instantiation, so it needs its own
    /// `DefaultTemplateArg` substitution / key scope (WP-5027). Neither:
    /// the default is used as written.
    pub(crate) fn default_arg_substitution(
        &self,
        tmpl: DeclId,
        p: DeclId,
        def: TemplateArg,
    ) -> (bool, bool) {
        self.default_arg_substitution_with(def, self.default_param_is_dependent(tmpl, p))
    }

    fn default_arg_substitution_with(&self, def: TemplateArg, param_dep: bool) -> (bool, bool) {
        let dependent = self
            .ast
            .types
            .arg_flags(def)
            .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK);
        let retargetable = !dependent
            && param_dep
            && matches!(def.view(), ArgView::Expr { expr, .. } if self.is_retargetable_template_id(expr));
        (dependent, retargetable)
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "mirrors default_template_arg with delegation and substitution"
    )]
    fn default_template_arg_in(
        &mut self,
        tmpl: DeclId,
        depth: u16,
        p: DeclId,
        def: TemplateArg,
        loc: Loc,
        checking: Option<Loc>,
        prior: &[TemplateArg],
    ) -> Result<CheckedArg, ()> {
        // Where the prior arguments came from, when no conversion formed
        // them (§18.14.13); nested defaults set their own.
        let prior_rest = self.templ.default_rest.take();
        let param_dep = self.default_param_is_dependent(tmpl, p);
        let (dependent, retargetable_default) = self.default_arg_substitution_with(def, param_dep);
        let subst_default = dependent || retargetable_default;
        // Errors point into the default argument, as clang's do.
        let at = self.templ.default_locs.get(&p).copied().unwrap_or(loc);
        // Its occurrences are after the `=` of the declaration that wrote
        // it, also when `p` inherits it (the occurrence scope only;
        // diagnostics keep `at`).
        let source = if subst_default { self.written_default_param(tmpl, p) } else { p };
        // `templ.default_locs` is filled only while parsing, so a template
        // imported from a module image has no entry: search from the
        // parameter that wrote the default (just before its `=`), not from
        // `at`, which may be the template's declarator-id after it.
        let written_at = self.templ.default_locs.get(&source).copied().unwrap_or_else(|| {
            let l = self.decl_loc(source);
            if l.is_valid() { l } else { at }
        });
        let mut default_key = None;
        let mut expected_key = None;
        let mut default_deleg = None;
        let mut parent_owner = None;
        let mut errors_before = 0;
        let mut trapped = 0;
        let mut saved_first = None;
        let mut attempt_mark = None;
        let mut lambdas = 0;
        let a = if subst_default {
            let so_far = self.ast.types.arg_list(prior);
            let owns_key = matches!(
                self.kind_of(tmpl),
                DeclKind::ClassTemplate | DeclKind::VarTemplate | DeclKind::TypeAliasTemplate
            );
            let delegation = self.default_arg_delegation(tmpl, source, so_far, owns_key);
            parent_owner = delegation.and_then(|_| self.written_key_owner());
            default_deleg = delegation;
            let parent = delegation.and_then(|d| {
                if self.default_arg_prior_is_dependent(d.args) {
                    self.written_key_scope()
                } else {
                    self.key_scope_delegate(d.kind, d.template, d.args, d.extra);
                    None
                }
            });
            if owns_key {
                expected_key = delegation;
            }
            if !self.push_inst_frame(FrameKind::DefaultTemplateArg, p, tmpl, loc) {
                return Err(());
            }
            if let Some(d) = delegation {
                let refs = &self.ast.written_refs;
                let committed = refs.subst_key_of(d.kind, d.template, d.args, d.extra).is_some();
                // A repeated substitution holds a Skip scope so its rows stay
                // keyed, its outcome is checked for divergence, and failed
                // child defaults link to enclosing attempts.
                if committed || retargetable_default || !self.delegation_trivial(d) {
                    default_key = self.key_scope_open_with_region(
                        d.kind, d.template, source, d.args, d.extra, None,
                    );
                    if let Some(key) = default_key {
                        self.key_scope_defer_parent(key, parent);
                        if checking.is_some()
                            && let Some((written, formed)) =
                                self.conv_prior_spelling(tmpl, prior.len())
                        {
                            self.key_scope_set_spelling(
                                key,
                                so_far,
                                written,
                                formed,
                                kiln_ast::written_refs::SpellingRest::Default,
                            );
                        } else if checking.is_none()
                            && let Some(rest) = prior_rest
                        {
                            self.key_scope_set_spelling(key, so_far, 0, false, rest);
                        }
                    }
                }
            }
            if default_key.is_some() || expected_key.is_some() {
                errors_before = self.diags.error_count();
                trapped = self.sfinae_errors();
                if default_key.is_some() {
                    if self.inst.stack.is_sfinae() {
                        saved_first = self.save_outer_sfinae_first(trapped);
                    }
                    attempt_mark = self.written_substitution_attempt_mark();
                    lambdas = self.ast.exprs.lambdas.len();
                }
            }
            self.set_frame_args(so_far);
            let r = if dependent {
                let args = self.prior_levels(tmpl, depth, prior);
                // A declarator error names the parameter, at the default's
                // innermost written `*`/`[` (clang's `TypeLoc` of the default).
                let name = self.ast.decls.get(p).name().as_ident().map(|n| (n, self.decl_loc(p)));
                let chunk = self.inner_chunk_locs.get(&p).copied();
                // In the template's scope, not the use's (`n::f<int>()`
                // outside `n`).
                // A lambda in it is a new closure type at each use, numbered
                // then in the template's scope (clang 19 and 22: `f() + f()`
                // calls `f<UlvE_>` and `f<UlvE0_>`; WP-1062).
                let saved = self.act_on_start_template_param_default();
                // Its access checks are made in the template's context now,
                // not delayed to the declaration that uses the default
                // ([temp.param]/12; clang's `ContextRAII` in
                // `SubstDefaultTemplateArgument` pushes an undelayed state).
                let delayed = std::mem::take(&mut self.delayed_access_depth);
                // A local template's class (a generic lambda's closure type, a
                // local class): the closure type is created and numbered there
                // (clang's `ContextRAII(Template->getDeclContext())`: `[]<auto F
                // = [] {}>() {}` calls `...clIXtlNS_UlvE_EEEEEDav`).
                let class = self.ast.decls.get(tmpl).ctx().filter(|&c| {
                    self.kind_of(c) == DeclKind::CXXRecord && self.decl_in_local_scope(c)
                });
                let r = self
                    .in_template_context(tmpl, |s| {
                        let outer = class.map(|c| std::mem::replace(&mut s.ctx, c));
                        let mut sub = Substituter::new(s, &args);
                        sub.declarator_name = name;
                        sub.chunk_loc = chunk;
                        // Written after the parameter's name, from its `=`
                        // when that was recorded (spec/sema-templates.md §5.8).
                        let scope =
                            WrittenScope { anchor: at, ..WrittenScope::expansion(written_at) };
                        let r = sub.with_written_scope(scope, |sub| sub.template_arg(def, at));
                        if let Some(c) = outer {
                            s.ctx = c;
                        }
                        r
                    })
                    .map_err(|_| ());
                self.delayed_access_depth = delayed;
                self.act_on_end_template_param_default(saved);
                r
            } else {
                Ok(def)
            };
            if checking.is_none() {
                let r = r.and_then(|a| {
                    let cap_expr = match a.view() {
                        ArgView::Expr { expr, .. } => Some(expr),
                        _ => None,
                    };
                    let mut armed_spec = None;
                    if let Some(expr) = cap_expr {
                        let orig_p = self.written_default_param(tmpl, p);
                        armed_spec = self.rearm_carried_member_default_spec(tmpl, p, orig_p, expr);
                        let inst_depth = self.inst.stack.len();
                        self.nttp_resolve
                            .capture
                            .push(crate::templ::NttpCapture::for_expr(expr, inst_depth, false));
                    }
                    let res = self.check_template_arg(tmpl, depth, p, a, at, prior);
                    if let Some(u) = armed_spec {
                        let _ = self.ast.written_refs.take_spec_outcome(u);
                    }
                    let popped_cap = cap_expr.and_then(|_| self.nttp_resolve.capture.pop());
                    if retargetable_default {
                        if let Some(cap) = popped_cap.as_ref()
                            && !cap.refs.is_empty()
                        {
                            for &(x, d, found, naming) in &cap.refs {
                                self.note_retargetable_default_resolved(x, d, found, naming);
                            }
                        } else if !popped_cap.as_ref().is_some_and(|c| c.retargeted_spec)
                            && let Some(expr) = cap_expr
                        {
                            self.note_retargetable_default_spec(expr);
                        }
                    }
                    res
                });
                self.pop_inst_frame();
                self.finish_default_arg_key(
                    default_key,
                    expected_key,
                    default_deleg,
                    parent_owner,
                    r.map(|checked| checked.arg),
                    errors_before,
                    trapped,
                    saved_first,
                    attempt_mark,
                    lambdas,
                    false,
                );
                return r;
            }
            // Substituted: the instantiation frame ends here (clang
            // `SubstDefaultTemplateArgument`).
            self.pop_inst_frame();
            if r.is_err() {
                self.finish_default_arg_key(
                    default_key,
                    expected_key,
                    default_deleg,
                    parent_owner,
                    r,
                    errors_before,
                    trapped,
                    saved_first,
                    attempt_mark,
                    lambdas,
                    false,
                );
                return Err(());
            }
            r?
        } else {
            // A non-dependent default is used as written: what it names is
            // odr-used by this specialization, as clang marks it during
            // `TreeTransform` (spec/sema.md §5.2).
            self.mark_used_default_template_arg(def);
            def
        };
        // Always capture when checking an expression default so resolved-expr
        // entries never leak into `resolved_exprs` (and dependent defaults
        // never patch the pattern's `written_refs` row).
        if let Some(r_angle) = checking
            && !self.push_inst_frame(FrameKind::DefaultArgChecking, p, tmpl, r_angle)
        {
            self.finish_default_arg_key(
                default_key,
                expected_key,
                default_deleg,
                parent_owner,
                Err(()),
                errors_before,
                trapped,
                saved_first,
                attempt_mark,
                lambdas,
                true,
            );
            return Err(());
        }
        if let Some(id) = default_key {
            self.key_scope_transfer_to_frame(id);
        }
        let cap_expr = match a.view() {
            ArgView::Expr { expr, .. } => Some(expr),
            _ => None,
        };
        let mut armed_spec = None;
        if let Some(expr) = cap_expr {
            let orig_p = self.written_default_param(tmpl, p);
            armed_spec = self.rearm_carried_member_default_spec(tmpl, p, orig_p, expr);
            let inst_depth = self.inst.stack.len();
            self.nttp_resolve.capture.push(crate::templ::NttpCapture::for_expr(
                expr,
                inst_depth,
                !subst_default,
            ));
        }
        let r = self.check_template_arg(tmpl, depth, p, a, at, prior);
        if let Some(u) = armed_spec {
            let _ = self.ast.written_refs.take_spec_outcome(u);
        }
        let popped_cap = cap_expr.and_then(|_| self.nttp_resolve.capture.pop());
        if retargetable_default {
            if let Some(cap) = popped_cap.as_ref()
                && !cap.refs.is_empty()
            {
                for &(x, d, found, naming) in &cap.refs {
                    self.note_retargetable_default_resolved(x, d, found, naming);
                }
            } else if !popped_cap.as_ref().is_some_and(|c| c.retargeted_spec)
                && let Some(expr) = cap_expr
            {
                self.note_retargetable_default_spec(expr);
            }
        }
        if checking.is_some() {
            self.pop_inst_frame();
        }
        self.finish_default_arg_key(
            default_key,
            expected_key,
            default_deleg,
            parent_owner,
            r.map(|checked| checked.arg),
            errors_before,
            trapped,
            saved_first,
            attempt_mark,
            lambdas,
            false,
        );
        if let Some(cap) = popped_cap
            && r.is_ok()
            && !subst_default
            && !param_dep
        {
            // Keep `TemplateTables::defaults` as the written
            // `UnresolvedLookupExpr` (matching clang and keeping AST/PCH/BMI
            // independent of use order), and patch only `written_refs`.
            for (x, d, found, _) in cap.refs {
                if self.ast.instantiated_from(tmpl).is_none()
                    || self.ast.instantiated_from(self.winner_lookup_key(d)).is_none()
                {
                    self.resolve_pending_written_ref(x, d, found);
                }
            }
            for (early, to) in cap.repoints {
                let early_peeled = self.written_target_peeled(early);
                if self.written_walk_prov.spec_repoints.contains_key(&early_peeled) {
                    self.repoint_written_spec(early, to);
                } else {
                    self.repoint_primary_written_name(early, to, true);
                }
            }
            for e in cap.confirms {
                let early = self.addr_operand(e);
                let early_peeled = self.written_target_peeled(early);
                if !self.written_walk_prov.spec_repoints.contains_key(&early_peeled) {
                    self.confirm_primary_written_template_id_routes(e);
                }
            }
        }
        r
    }

    /// Owning class, variable and alias templates record definition-time
    /// substitutions as well as concrete ones. A function default can only
    /// delegate a concrete substitution (WP-4465).
    fn default_arg_delegation(
        &mut self,
        tmpl: DeclId,
        source: DeclId,
        args: ArgListId,
        owns_key: bool,
    ) -> Option<SubstDelegation> {
        if !self.ast.written_refs.subst_keys_on()
            || (!owns_key && self.written_key_scope().is_none())
            || matches!(
                self.kind_of(tmpl),
                DeclKind::TemplateTemplateParm | DeclKind::FunctionTemplate
            )
        {
            return None;
        }
        if self.default_arg_prior_is_dependent(args)
            && (!owns_key || self.has_template_template_argument(args))
        {
            return None;
        }
        Some(SubstDelegation {
            kind: SubstKind::DefaultArg,
            template: self.ast.first(tmpl),
            args: self.ast.types.canonical_args(args),
            extra: source.raw(),
        })
    }

    fn default_arg_prior_is_dependent(&self, args: ArgListId) -> bool {
        self.ast
            .types
            .arg_list_flags(args)
            .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
    }

    pub(super) fn has_template_template_argument(&self, args: ArgListId) -> bool {
        let types = &self.ast.types;
        types.args(args).iter().any(|arg| match arg.view() {
            ArgView::Template(name) | ArgView::TemplateExpansion { name, .. } => matches!(
                types.template_name_view(types.canonical_template_name(name)),
                TemplateName::CanonTemplateTemplateParm { .. }
            ),
            ArgView::Pack(inner) => self.has_template_template_argument(inner),
            _ => false,
        })
    }

    #[allow(clippy::too_many_arguments, reason = "closes default-argument key with attempt state")]
    fn finish_default_arg_key(
        &mut self,
        key: Option<crate::written_keys::KeyScopeId>,
        expected: Option<SubstDelegation>,
        deleg: Option<SubstDelegation>,
        parent: Option<crate::written_keys::KeyScopeId>,
        result: Result<TemplateArg, ()>,
        errors_before: u32,
        trapped: u32,
        saved_first: Option<kiln_diag::Diag>,
        attempt_mark: Option<(usize, usize)>,
        lambdas: usize,
        aborted: bool,
    ) {
        if key.is_none() && expected.is_none() {
            return;
        }
        let sfinae_trapped = self.sfinae_errors() > trapped;
        let failed_reason = if key.is_some() {
            self.finish_nested_sfinae_reason(saved_first)
        } else {
            kiln_ast::written_refs::FailReason::MISMATCH
        };
        let subst_failed = result.is_err() || sfinae_trapped;
        if let Some(key) = key {
            if !aborted && self.key_scope_records(key) {
                let tmpl = self.key_scopes.scopes[key.0 as usize].template;
                let ctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
                let pairs = self.inst_context_pairs(ctx);
                if let Ok(arg) = result
                    && !sfinae_trapped
                {
                    self.replay_member_default_arg_rows(key, &pairs, false);
                    let args = self.ast.types.arg_list(&[arg]);
                    self.key_scope_set_root(key, &[RootSlot::args(args)]);
                } else if subst_failed && self.inst.stack.is_sfinae() {
                    self.replay_member_default_arg_rows(key, &pairs, true);
                }
            } else if !aborted
                && let Ok(arg) = result
                && !sfinae_trapped
            {
                let args = self.ast.types.arg_list(&[arg]);
                self.check_skip_root_args(key, args);
            }
            let close = if aborted {
                crate::written_keys::CloseKind::Aborted
            } else if subst_failed {
                if self.inst.stack.is_sfinae() && !self.inst.fatal {
                    crate::written_keys::CloseKind::Failed {
                        reason: failed_reason,
                        reached: &[],
                        stable: self.ast.exprs.lambdas.len() == lambdas,
                    }
                } else {
                    crate::written_keys::CloseKind::Aborted
                }
            } else {
                crate::written_keys::CloseKind::Completed(
                    kiln_ast::written_refs::SubstOutcome::Substituted,
                )
            };
            let committed = self.close_attempt_key(key, close);
            let covered_key = committed.or_else(|| {
                (!subst_failed && !aborted)
                    .then(|| {
                        deleg.and_then(|d| {
                            self.ast.written_refs.subst_key_of(d.kind, d.template, d.args, d.extra)
                        })
                    })
                    .flatten()
            });
            if let Some(key_id) = covered_key {
                self.cover_attempt_occurrences_with_key(attempt_mark, key_id);
                if subst_failed
                    && !aborted
                    && let Some(d) = deleg
                    && self.ast.written_refs.subst_key(key_id).outcome
                        == kiln_ast::written_refs::SubstOutcome::Failed
                {
                    self.note_failed_child_delegation(parent, d);
                }
            }
        }
        if !subst_failed
            && !aborted
            && self.diags.error_count() == errors_before
            && let Some(d) = expected
            && (!self.default_arg_prior_is_dependent(d.args)
                || self
                    .ast
                    .written_refs
                    .subst_key_of(d.kind, d.template, d.args, d.extra)
                    .is_some())
        {
            self.note_completed_written_substitution(Some(d));
        }
    }

    /// Whether the pattern parameter where `p`'s default argument was written
    /// has a dependent type: for a member template instantiated from a class
    /// template (`O<T>::I`), `p`'s type has already been substituted, so check
    /// the originating pattern template's parameter instead (WP-3826).
    fn default_param_is_dependent(&self, tmpl: DeclId, p: DeclId) -> bool {
        let mut orig_tmpl = tmpl;
        for _ in 0..64 {
            let Some(from) = self.ast.instantiated_from(orig_tmpl) else {
                break;
            };
            orig_tmpl = from;
        }
        let orig_p = if orig_tmpl == tmpl {
            Some(p)
        } else {
            let idx = self.ast.template_parm(p).map(|pi| pi.index as usize);
            idx.and_then(|i| {
                let params = self.template_params(self.head_template(orig_tmpl));
                if params
                    .iter()
                    .take(i)
                    .any(|&q| self.ast.template_parm(q).is_some_and(|pi| pi.pack))
                {
                    return None;
                }
                params.get(i).copied()
            })
        };
        orig_p.is_none_or(|op| {
            self.ast.decls.get(op).ty().is_some_and(|t| self.is_instantiation_dependent_type(t))
        })
    }

    /// Whether integer `v` is representable in integral type `ty`.
    pub(crate) fn int_fits(&self, ty: QualType, v: i128) -> bool {
        crate::constfold::int_info(&self.ast, ty)
            .is_none_or(|(bits, signed)| crate::constfold::fits(v, bits, signed))
    }
}

/// Appends checked argument `a` to `out` and, once there is one, to the
/// list with the instantiation-dependent arguments converted.
fn push_arg(out: &mut Vec<TemplateArg>, canon: &mut Option<Vec<TemplateArg>>, a: TemplateArg) {
    out.push(a);
    if let Some(c) = canon.as_mut() {
        c.push(a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(n: u32) -> DeclId {
        DeclId::new(n)
    }

    #[test]
    fn retained_depth_skips_substituted_levels() {
        let mut m = MultiLevelArgs::new();
        m.push(ArgListId::EMPTY, d(1), LevelMode::Substitute);
        m.push(ArgListId::EMPTY, d(2), LevelMode::Retain);
        m.push(ArgListId::EMPTY, d(3), LevelMode::Substitute);
        assert_eq!(m.retained_depth(0), 0);
        assert_eq!(m.retained_depth(1), 0);
        assert_eq!(m.retained_depth(2), 1);
        // Below the last level: every substituted level is outside.
        assert_eq!(m.retained_depth(4), 2);
        assert_eq!(m.substituted(), 2);
    }

    #[test]
    fn lookup_reads_substituted_levels_only() {
        let mut m = MultiLevelArgs::new();
        m.push(ArgListId::EMPTY, d(1), LevelMode::Substitute);
        m.push(ArgListId::EMPTY, d(2), LevelMode::Retain);
        let a = TemplateArg::ty(QualType::INT);
        let get = |_, i: usize| [a].get(i).copied();
        assert_eq!(m.lookup(0, 0, get), ArgLookup::Arg(a));
        assert_eq!(m.lookup(0, 1, get), ArgLookup::Missing);
        assert_eq!(m.lookup(1, 0, get), ArgLookup::Retain(0));
        assert_eq!(m.lookup(5, 0, get), ArgLookup::Retain(4));
    }

    #[test]
    fn single_level() {
        let m = MultiLevelArgs::single(ArgListId::EMPTY, d(7));
        assert_eq!(m.depth(), 1);
        assert_eq!(m.level(0).map(|l| l.assoc), Some(d(7)));
        assert!(m.level(1).is_none());
    }
}
