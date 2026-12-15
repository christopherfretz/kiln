//! Explicit and partial class template specializations in the
//! declaration image (spec/modules.md §11.11, "Templates as patterns",
//! WP-1283).
//!
//! A specialization the unit declares is a `Record` record with the
//! template's name and context, listed in [`ClassSpecs`] with its
//! template and arguments:
//!
//! - an explicit specialization (`template<> struct X<int>`,
//!   [temp.expl.spec]) carries the arguments as written; the importer
//!   finds or makes the specialization through `get_class_spec`, as a use
//!   in source does, and declares it explicit there (what
//!   `act_on_explicit_class_spec` does after its checks);
//! - a partial specialization (`template<class T> struct X<T*>`,
//!   [temp.spec.partial]) is a dependent record with its own
//!   template-head (parameter records before it) and its converted
//!   arguments, which name the head's parameters; the importer builds
//!   it with `class_partial_spec`, so matching sees the same partial
//!   specializations in the same order as replay.
//!
//! Neither is in the lookup table: lookup finds the template. The writer
//! refuses what it cannot rebuild exactly: an explicit instantiation, a
//! constrained or nested head, an argument other than a type, a value or
//! a head parameter.

use kiln_ast::decl::{DeclKind, TagKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, BuiltinType, TemplateArg};
use kiln_ast::{DeclHead, DeclId, QualType};

use super::{ArgRec, DEP, Image, LEX_TU, Locs, NONE, Payload, QRef, Rd, Res, W, Wr, Writer, bad};
use crate::Sema;

/// A specialization's argument.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum CArg {
    /// A type or a value.
    Arg(ArgRec),
    /// A non-type parameter of the partial specialization's head (its
    /// record), named alone, or expanded when it is a pack.
    Parm(u32),
    /// An argument pack (only at the top level).
    Pack(Vec<CArg>),
}

/// A partial specialization's template-head.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct PartialHead {
    tloc: u32,
    langle: u32,
    rangle: u32,
    /// Closing angle of the specialization's template-id (`NONE` when
    /// the written argument range was not recorded).
    arg_end: u32,
    params: Vec<u32>,
}

/// One explicit or partial specialization.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct ClassSpec {
    rec: u32,
    /// The class template record.
    template: u32,
    /// A partial specialization's head; `None` for an explicit one.
    head: Option<PartialHead>,
    /// A partial specialization's converted arguments, an explicit one's
    /// as written with each non-type argument the image holds as a value
    /// replaced by its converted value (WP-3100).
    args: Vec<CArg>,
    /// The arguments as written (`TemplateTables::args_as_written`,
    /// spec/ast.md §8.3; WP-3102).
    written: WrittenArgs,
}

/// A specialization's arguments as written (WP-3102): its
/// `TemplateTables::args_as_written` row in the importer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum WrittenArgs {
    /// No row (an explicit specialization of a function template whose
    /// arguments are all deduced, or a row the image cannot hold).
    None,
    /// The row is the entry's `args` (an explicit class specialization
    /// none of whose arguments is an expression).
    Same,
    /// The row: types, values and templates as [`ClassSpec::args`]
    /// carries them, every non-type argument an expression section
    /// (never its value, never a head parameter's record).
    List(Vec<CArg>),
}

impl ClassSpec {
    /// An explicit specialization's entry (WP-1352, [`super::fnspec`]).
    pub(super) fn explicit(rec: u32, template: u32, args: Vec<CArg>, written: WrittenArgs) -> Self {
        ClassSpec { rec, template, head: None, args, written }
    }

    /// The template's record.
    pub(super) fn template_rec(&self) -> u32 {
        self.template
    }
}

/// The specialization section, ascending by record.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct ClassSpecs {
    specs: Vec<ClassSpec>,
}

impl ClassSpecs {
    fn get(&self, rec: u32) -> Option<&ClassSpec> {
        self.specs.binary_search_by_key(&rec, |c| c.rec).ok().map(|k| &self.specs[k])
    }

    /// Drops the entries of records from `n` on (a census rollback).
    pub(super) fn truncate(&mut self, n: u32) {
        self.specs.retain(|c| c.rec < n);
    }

    /// Lists an explicit specialization of a function template
    /// (WP-1352, [`super::fnspec`]).
    pub(super) fn push_fn(&mut self, c: ClassSpec) {
        self.specs.push(c);
    }

    /// The entry of record `rec` (WP-1352, [`super::fnspec`]).
    pub(super) fn get_fn(&self, rec: u32) -> Option<&ClassSpec> {
        self.get(rec)
    }

    /// Lists record `rec` as an explicit specialization of `template`
    /// with type arguments `args` (WP-1352's tests).
    #[cfg(test)]
    pub(super) fn push_explicit(&mut self, rec: u32, template: u32, args: &[QRef]) {
        let args = args.iter().map(|&q| CArg::Arg(ArgRec::Type(q))).collect();
        self.specs.push(ClassSpec { rec, template, head: None, args, written: WrittenArgs::Same });
    }
}

/// The template record of `rec` when it is a carried partial
/// specialization.
pub(super) fn partial_of(img: &Image, rec: u32) -> Option<u32> {
    img.cspecs.get(rec).filter(|c| c.head.is_some()).map(|c| c.template)
}

/// The parameters of a carried partial specialization's head.
pub(super) fn partial_params(img: &Image, rec: u32) -> Option<&[u32]> {
    Some(&img.cspecs.get(rec)?.head.as_ref()?.params)
}

/// The parameter count of carried partial specialization `rec`'s
/// template-head (WP-1292).
pub(super) fn partial_head_len(img: &Image, rec: u32) -> Option<usize> {
    img.cspecs.get(rec).and_then(|c| c.head.as_ref()).map(|h| h.params.len())
}

/// The template record of `rec` when it is a carried explicit
/// specialization.
pub(super) fn explicit_of(img: &Image, rec: u32) -> Option<u32> {
    img.cspecs.get(rec).filter(|c| c.head.is_none()).map(|c| c.template)
}

const PARTIAL_ARG: &str = "a partial specialization argument the image does not carry";
const PARTIAL_ARG_EXPR: &str = "a partial specialization argument the image does not carry: an expression a section cannot hold";

impl Writer<'_, '_, '_> {
    /// The types the arguments of specialization `d` name, for
    /// `prescan`.
    pub(super) fn spec_arg_types(&self, d: DeclId, out: &mut Vec<QualType>) {
        let ast = &self.s.ast;
        let push_list = |list: kiln_ast::ArgListId, out: &mut Vec<QualType>| {
            for &a in ast.types.args(list) {
                match a.view() {
                    ArgView::Type(q) => out.push(q),
                    ArgView::Pack(l) => {
                        out.extend(ast.types.args(l).iter().filter_map(|x| {
                            if let ArgView::Type(q) = x.view() { Some(q) } else { None }
                        }));
                    }
                    _ => {}
                }
            }
        };
        if let Some((_, p)) = ast.partial_spec_info(d) {
            push_list(p.args, out);
        } else if ast.spec_info(d).is_some() {
            if let Some(l) = ast.templates.args_as_written(d) {
                push_list(l, out);
            }
            if let Some(extra) = ast.templates.spec_written_args_extra(ast.first(d)) {
                for &(_, l) in extra {
                    push_list(l, out);
                }
            }
        }
    }

    /// Lists class `d`, record `i`, an explicit or partial
    /// specialization, before its class checks.
    fn check_carried_explicit_spec(ast: &kiln_ast::Ast, d: DeclId, kind: SpecKind) -> W<()> {
        let misc = ast.decls.get(d).misc();
        match kind {
            SpecKind::ExplicitSpecialization
                if misc.expl_inst_dump_kind().is_none() && !misc.expl_inst_directive() =>
            {
                Ok(())
            }
            SpecKind::ExplicitSpecialization
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => Err("an explicit instantiation"),
            _ => Err("an explicit specialization or instantiation"),
        }
    }

    pub(super) fn class_spec_entry(&mut self, d: DeclId, i: u32) -> W<()> {
        let ast = &self.s.ast;
        // A variable template's specializations are listed the same way
        // (WP-1307), with the variable's record.
        let var = ast.decls.get(d).kind() != DeclKind::CXXRecord;
        let tkind = if var { 3 } else { 1 };
        let entry = if let Some((_, p)) = ast.partial_spec_info(d) {
            let p = *p;
            let list = *ast.templates.param_list(p.params);
            // A member template's partial specialization is carried
            // (WP-1342), at its template's depth.
            let tdepth =
                ast.template_info(p.template).map(|i| ast.templates.param_list(i.params).depth);
            if tdepth != Some(list.depth) {
                return Err(MALFORMED);
            }
            // Each partial specialization redeclaration has its own `DeclId`
            // and `PartialSpecInfo` (WP-3740), carried directly as its own
            // `ClassSpec` entry with `prev` pointing to the earlier record.
            // A requires-clause is carried by `constraint_roots`
            // (WP-1342).
            let template = self.template_rec(p.template, tkind)?;
            let mut params = Vec::new();
            let mut decls = Vec::new();
            for q in ast.lists.iter::<DeclId>(list.params) {
                params.push(*self.recs.get(&q).ok_or(super::tttp::PARM_OUTSIDE)?);
                decls.push(q);
            }
            let args: Vec<TemplateArg> = ast.types.args(p.args).to_vec();
            let mut out = Vec::with_capacity(args.len());
            for a in args {
                out.push(match a.view() {
                    ArgView::Pack(l) => {
                        let elems: Vec<TemplateArg> = self.s.ast.types.args(l).to_vec();
                        let mut v = Vec::with_capacity(elems.len());
                        for x in elems {
                            v.push(self.partial_arg(x, &decls, &params)?);
                        }
                        CArg::Pack(v)
                    }
                    _ => self.partial_arg(a, &decls, &params)?,
                });
            }
            let head = PartialHead {
                tloc: self.loc(list.template_loc)?,
                langle: self.loc(list.l_angle)?,
                rangle: self.loc(list.r_angle)?,
                arg_end: self
                    .s
                    .partial_arg_scope(d, kiln_source::Loc::INVALID)
                    .and_then(|scope| self.loc(scope.limit).ok())
                    .unwrap_or(NONE),
                params,
            };
            let written = self.written_args(d, &out, false);
            ClassSpec { rec: i, template, head: Some(head), args: out, written }
        } else {
            let (_, si) = ast.spec_info(d).ok_or(MALFORMED)?;
            let si = *si;
            Self::check_carried_explicit_spec(ast, d, si.kind)?;
            if si.from != ast.first(d) {
                return Err("an explicit specialization or instantiation");
            }
            let template = self.template_rec(si.template, tkind)?;
            // A variable's arguments as written (WP-3016) are not
            // carried: the printed ones (the converted, less trailing
            // defaults) stand for them, which convert and print the same.
            let written = if var {
                si.print_args
            } else {
                ast.templates.args_as_written(d).ok_or(MALFORMED)?
            };
            let written: Vec<TemplateArg> = ast.types.args(written).to_vec();
            let converted: Vec<TemplateArg> = ast.types.args(si.args).to_vec();
            let packs = converted.iter().any(|a| matches!(a.view(), ArgView::Pack(_)));
            // The parameters the written arguments leave to their
            // defaults: a non-type parameter's default is built with its
            // record when it is a section (WP-1320), else after the
            // records, too late for `get_class_spec`.
            self.spec_defaults_ok(d, si.template, written.len())?;
            let mut out = Vec::with_capacity(written.len());
            for (k, a) in written.into_iter().enumerate() {
                let c = if packs { None } else { converted.get(k).copied() };
                // WP-3100: a non-type argument the image holds as a value
                // (`P<int, f(2)>`'s `2`) is carried as its converted
                // value, which the importer's `get_class_spec` converts
                // as itself: it never evaluates the expression again,
                // which it could not while it builds the records (no
                // function has its body yet).
                if let ArgView::Expr { .. } = a.view()
                    && let Some(v) = c.and_then(|c| self.value_rec(c))
                {
                    out.push(CArg::Arg(v));
                    continue;
                }
                let rec = match (self.written_arg(a, c), a.view()) {
                    // WP-1358: what is outside the image keeps its
                    // reason, a cascade (`enable_borrowed_range<
                    // text_encoding::aliases_view>`).
                    (Some(a), _) => self.arg_rec(a).map_err(|e| {
                        if e.contains("outside the image") { e } else { EXPLICIT_ARG }
                    })?,
                    // WP-3100: an expression whose value the image does
                    // not hold (a pointer, a class) and that calls a
                    // function: converting it again needs the function's
                    // body, which the records come before. Replay.
                    (None, ArgView::Expr { expr, .. }) if self.calls_a_function(expr) => {
                        return Err(EXPLICIT_ARG_CALL);
                    }
                    // WP-1344: any other expression as written, which the
                    // importer's `get_class_spec` converts again.
                    (None, ArgView::Expr { expr, profile }) => ArgRec::Expr(
                        self.texpr(expr).map_err(|_| EXPLICIT_ARG_EXPR)?,
                        profile.is_some(),
                    ),
                    (None, _) => return Err(EXPLICIT_ARG),
                };
                out.push(CArg::Arg(rec));
            }
            let written = self.written_args(d, &out, !var);
            ClassSpec { rec: i, template, head: None, args: out, written }
        };
        self.img.cspecs.specs.push(entry);
        Ok(())
    }

    /// Whether the importer converts the defaults explicit specialization
    /// `d` of `template` leaves to its non-type parameters (after
    /// `written` arguments) as replay did (WP-1320): each default is an
    /// expression section of the head template's own parameter (one
    /// inherited from another declaration is set after the records), and
    /// what converting it instantiated (the specializations whose point
    /// of instantiation is `d`'s) is classes without static data members
    /// or member functions: their initializers and bodies come with the
    /// image's bodies, after the record.
    fn spec_defaults_ok(&self, d: DeclId, template: DeclId, written: usize) -> W<()> {
        const WHY: &str = "an explicit specialization using a non-type default argument";
        let s = self.s;
        let ast = &s.ast;
        let head = s.head_template(ast.first(template));
        let info = ast.template_info(head).ok_or(MALFORMED)?;
        let plist = ast.templates.param_list(info.params).params;
        let mut ranges = Vec::new();
        for q in ast.lists.iter::<DeclId>(plist).skip(written) {
            if ast.decls.get(q).kind() == DeclKind::TemplateTypeParm {
                continue;
            }
            let own = ast.templates.defaults.get(q).copied();
            if own.is_none() && s.template_default(q).is_some() {
                return Err(WHY);
            }
            let sect = self.recs.get(&q).is_some_and(|&r| {
                matches!(self.img.decls[r as usize].payload, Payload::Nttp { sect: true, .. })
            });
            match own.map(|a| a.view()) {
                None => {}
                Some(ArgView::Expr { expr, .. }) if sect => {
                    ranges.push((ast.decls.get(q).loc(), ast.end_loc(expr)));
                }
                Some(_) => return Err(WHY),
            }
        }
        if ranges.is_empty() {
            return Ok(());
        }
        // Everything the defaults instantiated: at the specialization, or
        // inside a default's own text. A consumer rebuilds those from the
        // section, so each must be a class the record phase completes
        // without bodies (no static data members, no member functions).
        let at = ast.decls.get(d).loc();
        for x in
            self.instantiated_where(|l| l == at || ranges.iter().any(|&(b, e)| b <= l && l <= e))
        {
            let class_ok = ast.decls.get(x).kind() == DeclKind::CXXRecord
                && ast.members(x).all(|m| {
                    !matches!(ast.decls.get(m).kind(), DeclKind::Var)
                        && ast.decls.function(m).is_none()
                });
            if !class_ok {
                return Err(WHY);
            }
        }
        Ok(())
    }

    /// The implicit instantiations whose point of instantiation satisfies
    /// `at` (WP-1320; indexed on first use).
    fn instantiated_where(&self, at: impl Fn(kiln_source::Loc) -> bool) -> Vec<DeclId> {
        use kiln_ast::RawId as _;
        let ast = &self.s.ast;
        let map = self.poi.get_or_init(|| {
            let mut m: kiln_source::fx::FxHashMap<kiln_source::Loc, Vec<DeclId>> =
                kiln_source::fx::FxHashMap::default();
            for raw in 1..ast.decls.next_id().raw() {
                let Some(x) = DeclId::from_raw(raw) else { continue };
                if let Some((_, si)) = ast.spec_info(x)
                    && si.kind == SpecKind::ImplicitInstantiation
                    && si.point_of_instantiation.is_valid()
                {
                    m.entry(si.point_of_instantiation).or_default().push(x);
                }
            }
            m
        });
        map.iter().filter(|(l, _)| at(**l)).flat_map(|(_, v)| v.iter().copied()).collect()
    }

    /// Written argument `a` as the image carries it: a type or value as
    /// is; an expression that is a `bool` or `int` literal of its
    /// converted value's type, as that value (`converted`), which prints
    /// the same; `None` for any other expression.
    pub(super) fn written_arg(
        &self,
        a: TemplateArg,
        converted: Option<TemplateArg>,
    ) -> Option<TemplateArg> {
        let ArgView::Expr { expr, .. } = a.view() else { return Some(a) };
        let c = converted?;
        let ArgView::Value { ty, .. } = c.view() else { return None };
        let ast = &self.s.ast;
        let e = ast.exprs.get(expr);
        let literal = matches!(
            (e.kind(), ast.types.builtin(ty)),
            (ExprKind::CXXBoolLiteralExpr, Some(BuiltinType::Bool))
                | (ExprKind::IntegerLiteral, Some(BuiltinType::Int))
        );
        (literal && e.ty() == ty && ty.quals_bits() == 0).then_some(c)
    }

    /// Converted argument `c` as the image's value, when it is one the
    /// image holds (an integer, `bool` or enumeration value; WP-3100).
    fn value_rec(&mut self, c: TemplateArg) -> Option<ArgRec> {
        if !matches!(c.view(), ArgView::Value { .. }) {
            return None;
        }
        self.arg_rec(c).ok()
    }

    /// Whether evaluating expression `e` calls a function other than a
    /// builtin (WP-3100): a call, an overloaded operator, a constructor
    /// that is not trivial, a user-defined literal. Unevaluated operands
    /// (`sizeof`, `noexcept`, a requires-expression) call nothing.
    pub(super) fn calls_a_function(&self, e: kiln_ast::ExprId) -> bool {
        let ast = &self.s.ast;
        let ex = &ast.exprs;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            match ex.get(x).kind() {
                ExprKind::CallExpr => {
                    let builtin =
                        self.s.callee_decl(x).is_some_and(|f| ast.decls.builtin_id(f).is_some());
                    if !builtin {
                        return true;
                    }
                    ex.children_into(x, &ast.lists, &mut stack);
                }
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    let c = ex.constructor(x);
                    if !ast.decls.function(c).is_some_and(|f| f.spec.is_trivial()) {
                        return true;
                    }
                    ex.children_into(x, &ast.lists, &mut stack);
                }
                ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::UserDefinedLiteral
                | ExprKind::CXXInheritedCtorInitExpr
                | ExprKind::CXXDefaultArgExpr
                | ExprKind::CXXDefaultInitExpr
                | ExprKind::LambdaExpr => return true,
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::RequiresExpr => {}
                _ => ex.children_into(x, &ast.lists, &mut stack),
            }
        }
        false
    }

    /// The arguments as written of specialization `d` (its
    /// `args_as_written` row; WP-3102), whose entry carries `args`: each
    /// non-type argument as an expression section, never its value.
    /// [`WrittenArgs::None`] without a row or when an argument is one the
    /// image cannot hold (the importer then has no row: a client sees
    /// the converted arguments only, as before WP-3102). With `aligned`
    /// (an explicit class specialization), `args[k]` was made from the
    /// `k`th argument as written, and an expression section there is
    /// shared, not written twice.
    pub(super) fn written_args(&mut self, d: DeclId, args: &[CArg], aligned: bool) -> WrittenArgs {
        let ast = &self.s.ast;
        let Some(list) = ast.templates.args_as_written(d) else { return WrittenArgs::None };
        let written: Vec<TemplateArg> = ast.types.args(list).to_vec();
        let mut out = Vec::with_capacity(written.len());
        for (k, a) in written.into_iter().enumerate() {
            let shared = match args.get(k) {
                Some(&CArg::Arg(r @ ArgRec::Expr(..))) if aligned => Some(r),
                _ => None,
            };
            let rec = match (a.view(), shared) {
                (ArgView::Expr { .. }, Some(r)) => r,
                (ArgView::Expr { expr, profile }, None) => match self.texpr(expr) {
                    Ok(i) => ArgRec::Expr(i, profile.is_some()),
                    Err(_) => return WrittenArgs::None,
                },
                (ArgView::Pack(_), _) => return WrittenArgs::None,
                _ => match self.arg_rec(a) {
                    Ok(r) => r,
                    Err(_) => return WrittenArgs::None,
                },
            };
            out.push(CArg::Arg(rec));
        }
        if out == args { WrittenArgs::Same } else { WrittenArgs::List(out) }
    }

    /// The arguments of class template specialization type `X<args>`
    /// whose specialization is `spec` (`None` while dependent), each as
    /// [`Self::written_arg`] carries it.
    pub(super) fn tst_args(
        &mut self,
        args: kiln_ast::ArgListId,
        spec: Option<DeclId>,
    ) -> W<Vec<ArgRec>> {
        let ast = &self.s.ast;
        let written: Vec<TemplateArg> = ast.types.args(args).to_vec();
        let converted: Vec<TemplateArg> = match spec.and_then(|d| ast.spec_info(ast.first(d))) {
            Some((_, si)) => ast.types.args(si.args).to_vec(),
            None => Vec::new(),
        };
        let packs = converted.iter().any(|a| matches!(a.view(), ArgView::Pack(_)));
        let mut out = Vec::with_capacity(written.len());
        for (k, a) in written.into_iter().enumerate() {
            let c = if packs { None } else { converted.get(k).copied() };
            out.push(match (self.written_arg(a, c), a.view()) {
                (Some(a), _) => self.arg_rec(a)?,
                // WP-1300: any other expression as written.
                (None, ArgView::Expr { expr, profile }) => {
                    let i = self.texpr(expr)?;
                    if let Some(p) = profile {
                        self.profile_texprs.entry(p).or_insert(i);
                    }
                    ArgRec::Expr(i, profile.is_some())
                }
                (None, _) => return Err(super::spec::ARG_EXPR),
            });
        }
        Ok(out)
    }

    /// Partial specialization argument `a`, with head parameters `decls`
    /// (records `params`).
    fn partial_arg(&mut self, a: TemplateArg, decls: &[DeclId], params: &[u32]) -> W<CArg> {
        let ast = &self.s.ast;
        let ArgView::Expr { expr, profile } = a.view() else {
            return Ok(CArg::Arg(self.arg_rec(a)?));
        };
        let ex = &ast.exprs;
        let mut e = expr;
        let expanded = ex.get(e).kind() == ExprKind::PackExpansionExpr;
        if expanded {
            e = ex.operand(e);
        }
        if profile.is_none() {
            return Err(PARTIAL_ARG);
        }
        // WP-1358: any other dependent expression (`sizeof(_Tp) * 0`,
        // libc++'s `<__iterator/segmented_iterator.h>`), as written: a
        // non-deduced context ([temp.deduct.type]/5) the importer
        // substitutes when it matches.
        if ex.get(e).kind() != ExprKind::DeclRefExpr {
            let i = self.texpr(expr).map_err(|_| PARTIAL_ARG_EXPR)?;
            return Ok(CArg::Arg(ArgRec::Expr(i, true)));
        }
        let p = ex.decl(e);
        let k = decls.iter().position(|&x| x == p).ok_or(PARTIAL_ARG)?;
        let pack = ast.template_parm(p).is_some_and(|t| t.pack);
        // As `template_param_arg` names it, with the parameter's type (a
        // pack is not carried yet).
        let pty = ast.decls.get(p).ty();
        if ast.decls.get(p).kind() != DeclKind::NonTypeTemplateParm {
            return Err(PARTIAL_ARG);
        }
        if pack || expanded || pty != Some(ex.get(e).ty()) {
            // WP-1344: a parameter pack's expansion (`_In...`) or a
            // converted parameter, as written: an expression section.
            let i = self.texpr(expr).map_err(|_| PARTIAL_ARG_EXPR)?;
            return Ok(CArg::Arg(ArgRec::Expr(i, true)));
        }
        Ok(CArg::Parm(params[k]))
    }
}

const MALFORMED: &str = "a malformed specialization";
const EXPLICIT_ARG_CALL: &str = "an explicit specialization argument the image does not carry: a call whose value is not an integer";
const EXPLICIT_ARG: &str = "an explicit specialization argument the image does not carry";
const EXPLICIT_ARG_EXPR: &str = "an explicit specialization argument the image does not carry: an expression a section cannot hold";

fn encode_arg(w: &mut Wr, a: &CArg) {
    match a {
        CArg::Arg(ArgRec::Type(q)) => {
            w.u8(0);
            w.q(*q);
        }
        CArg::Arg(ArgRec::Value(q, v)) => {
            w.u8(1);
            w.q(*q);
            w.0.extend_from_slice(&v.to_le_bytes());
        }
        CArg::Parm(p) => {
            w.u8(2);
            w.u32(*p);
        }
        // An explicit specialization's argument as written (WP-1344):
        // its expression section and whether it has a profile.
        CArg::Arg(ArgRec::Expr(e, p)) => {
            w.u8(6);
            w.u32(*e);
            w.u8(u8::from(*p));
        }
        // The class template argument format has its own pack encoding.
        CArg::Arg(ArgRec::Pack(_) | ArgRec::Hole) => w.u8(u8::MAX),
        // A template (WP-1342).
        CArg::Arg(ArgRec::Template(d, k)) => {
            w.u8(4);
            w.u32(*d);
            w.u32(*k);
        }
        // A dependent template name (WP-1342).
        CArg::Arg(ArgRec::DepTemplate(t, k)) => {
            w.u8(5);
            w.u32(*t);
            w.u32(*k);
        }
        CArg::Pack(v) => {
            w.u8(3);
            w.len(v.len());
            for x in v {
                encode_arg(w, x);
            }
        }
    }
}

fn decode_arg(r: &mut Rd, top: bool) -> Res<CArg> {
    Ok(match r.u8()? {
        0 => CArg::Arg(ArgRec::Type(r.q()?)),
        1 => CArg::Arg(ArgRec::Value(r.q()?, r.i128()?)),
        2 => CArg::Parm(r.u32()?),
        4 => CArg::Arg(ArgRec::Template(r.u32()?, r.u32()?)),
        5 => CArg::Arg(ArgRec::DepTemplate(r.u32()?, r.u32()?)),
        6 => {
            let e = r.u32()?;
            match r.u8()? {
                p @ 0..=1 => CArg::Arg(ArgRec::Expr(e, p != 0)),
                _ => return bad("bad specialization argument"),
            }
        }
        3 if top => {
            let n = r.count(5)?;
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                v.push(decode_arg(r, false)?);
            }
            CArg::Pack(v)
        }
        _ => return bad("bad specialization argument"),
    })
}

pub(super) fn encode_class_specs(w: &mut Wr, s: &ClassSpecs) {
    w.len(s.specs.len());
    for c in &s.specs {
        w.u32(c.rec);
        w.u32(c.template);
        match &c.head {
            None => w.u8(0),
            Some(h) => {
                w.u8(1);
                w.u32(h.tloc);
                w.u32(h.langle);
                w.u32(h.rangle);
                w.u32(h.arg_end);
                w.len(h.params.len());
                for &p in &h.params {
                    w.u32(p);
                }
            }
        }
        w.len(c.args.len());
        for a in &c.args {
            encode_arg(w, a);
        }
        match &c.written {
            WrittenArgs::None => w.u8(0),
            WrittenArgs::Same => w.u8(1),
            WrittenArgs::List(v) => {
                w.u8(2);
                w.len(v.len());
                for a in v {
                    encode_arg(w, a);
                }
            }
        }
    }
}

pub(super) fn decode_class_specs(r: &mut Rd) -> Res<ClassSpecs> {
    let n = r.count(13)?;
    let mut specs = Vec::with_capacity(n);
    for _ in 0..n {
        let (rec, template) = (r.u32()?, r.u32()?);
        let head = match r.u8()? {
            0 => None,
            1 => {
                let (tloc, langle, rangle, arg_end) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
                let k = r.count(4)?;
                let mut params = Vec::with_capacity(k);
                for _ in 0..k {
                    params.push(r.u32()?);
                }
                Some(PartialHead { tloc, langle, rangle, arg_end, params })
            }
            _ => return bad("bad class template specialization"),
        };
        let k = r.count(5)?;
        let mut args = Vec::with_capacity(k);
        for _ in 0..k {
            args.push(decode_arg(r, true)?);
        }
        let written = match r.u8()? {
            0 => WrittenArgs::None,
            1 => WrittenArgs::Same,
            2 => {
                let k = r.count(5)?;
                let mut v = Vec::with_capacity(k);
                for _ in 0..k {
                    v.push(decode_arg(r, false)?);
                }
                WrittenArgs::List(v)
            }
            _ => return bad("bad class template specialization"),
        };
        specs.push(ClassSpec { rec, template, head, args, written });
    }
    Ok(ClassSpecs { specs })
}

/// The section's locations, for the decoder's offset check.
pub(super) fn class_spec_locs(img: &Image, offs: &mut Vec<u32>) {
    for h in img.cspecs.specs.iter().filter_map(|c| c.head.as_ref()) {
        offs.extend([h.tloc, h.langle, h.rangle, h.arg_end]);
    }
}

/// Whether arguments as written `w` (WP-3102) are each an argument
/// `expr_ok` accepts, none a head parameter's record or a pack.
fn written_ok(w: &WrittenArgs, expr_ok: &dyn Fn(&CArg) -> bool) -> bool {
    match w {
        WrittenArgs::None | WrittenArgs::Same => true,
        WrittenArgs::List(v) => v.iter().all(|a| !matches!(a, CArg::Parm(_)) && expr_ok(a)),
    }
}

/// Whether record `r` of `ClassSpec` `c` has a valid `prev` link: none,
/// or an earlier specialization of the same kind and template (WP-3740,
/// WP-3874).
fn class_spec_prev_ok(img: &Image, r: &super::DeclRec, c: &ClassSpec) -> bool {
    r.prev == NONE
        || (r.prev < c.rec
            && if c.head.is_some() {
                partial_of(img, r.prev) == Some(c.template)
            } else {
                explicit_of(img, r.prev) == Some(c.template)
            })
}

/// Checks the section and claims each partial specialization and its
/// parameters (dependent records a template would otherwise claim);
/// `qref_at(q, i)`: type `q` may be named by record `i`.
pub(super) fn validate_class_specs(
    img: &Image,
    qref_at: &dyn Fn(QRef, usize) -> bool,
    claimed: &mut [bool],
) -> Res<()> {
    let s = &img.cspecs.specs;
    if !s.windows(2).all(|w| w[0].rec < w[1].rec) {
        return bad("bad class template specialization");
    }
    for c in s {
        let (Some(r), Some(t)) =
            (img.decls.get(c.rec as usize), img.decls.get(c.template as usize))
        else {
            return bad("bad class template specialization");
        };
        let Payload::Template { kind: tkind @ (0 | 1 | 3), params: tparams, depth, .. } =
            &t.payload
        else {
            return bad("bad class template specialization");
        };
        // A function template's explicit specialization (WP-1352): its
        // converted arguments, one per parameter, no pack.
        let ok = match tkind {
            0 => {
                matches!(r.payload, Payload::Function { .. })
                    && c.head.is_none()
                    && c.args.len() == tparams.len()
            }
            1 => matches!(r.payload, Payload::Record { .. }),
            _ => matches!(r.payload, Payload::Var { .. }),
        } && c.template < c.rec
            && r.name == t.name
            && r.ctx == t.ctx
            && class_spec_prev_ok(img, r, c)
            && (r.flags & DEP != 0) == c.head.is_some()
            && !claimed[c.rec as usize];
        if !ok {
            return bad("bad class template specialization");
        }
        let at = c.rec as usize;
        let arg_ok = |a: &CArg, params: &[u32]| match a {
            CArg::Arg(ArgRec::Type(q)) => qref_at(*q, at),
            CArg::Arg(ArgRec::Value(q, _)) => super::spec::value_ty_ok(img, *q),
            CArg::Parm(p) => params.contains(p),
            CArg::Arg(ArgRec::Template(d, _)) => {
                (*d as usize) < at && super::tttp::tname_rec(img, *d)
            }
            CArg::Arg(ArgRec::DepTemplate(t, _)) => {
                qref_at(QRef { ty: *t, quals: 0 }, at) && super::tttp::dep_tname_ty(img, *t)
            }
            CArg::Pack(_) | CArg::Arg(ArgRec::Expr(..) | ArgRec::Pack(_) | ArgRec::Hole) => false,
        };
        // An explicit specialization's expression argument (WP-1344): a
        // section whose records and types are all before the record.
        let expr_ok = |a: &CArg| match a {
            CArg::Arg(ArgRec::Expr(e, _)) => img.texprs.get(*e as usize).is_some_and(|b| {
                super::body::section_decl_bound(b) <= at
                    && super::body::validate_section(img, b, 0, &|q| qref_at(q, at), true).is_ok()
            }),
            _ => arg_ok(a, &[]),
        };
        if !written_ok(&c.written, &expr_ok) {
            return bad("bad class template specialization");
        }
        let Some(h) = &c.head else {
            if !c.args.iter().all(expr_ok) {
                return bad("bad class template specialization");
            }
            continue;
        };
        // At namespace scope, its parameters in the scope it is declared
        // in (as a primary template's): a reopening of its template's
        // namespace or an enclosing one.
        let scope = match r.lexical {
            NONE => r.ctx,
            LEX_TU => NONE,
            l if l < c.rec && matches!(img.decls[l as usize].payload, Payload::Namespace) => l,
            _ => return bad("bad class template specialization"),
        };
        for (k, &p) in h.params.iter().enumerate() {
            let ok = p < c.rec
                && !claimed[p as usize]
                && img.decls.get(p as usize).is_some_and(|x| {
                    x.ctx == scope
                        && match x.payload {
                            Payload::Ttp { depth: d, index, .. }
                            | Payload::Nttp { depth: d, index, .. } => {
                                d == *depth && usize::from(index) == k
                            }
                            Payload::Tttp(ref t) => t.depth == *depth && usize::from(t.index) == k,
                            _ => false,
                        }
                });
            if !ok {
                return bad("bad template parameter list");
            }
            claimed[p as usize] = true;
        }
        let nttp = |p: &u32| matches!(img.decls[*p as usize].payload, Payload::Nttp { .. });
        let params: Vec<u32> = h.params.iter().copied().filter(nttp).collect();
        let ok = c.args.len() == tparams.len()
            && c.args.iter().all(|a| match a {
                CArg::Pack(v) => v.iter().all(|x| arg_ok(x, &params) || expr_ok(x)),
                _ => arg_ok(a, &params) || expr_ok(a),
            });
        if !ok {
            return bad("bad class template specialization");
        }
        claimed[c.rec as usize] = true;
    }
    Ok(())
}

/// The importer's side.
impl Sema<'_, '_> {
    /// Builds class specialization record `i` (header `h`, class-key
    /// `tag`), as the parser's declaration of it does.
    #[allow(clippy::too_many_arguments, reason = "the reader's tables and the record's head")]
    pub(super) fn image_class_spec(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &Locs,
        i: u32,
        h: DeclHead,
        tag: TagKind,
        prev: Option<DeclId>,
    ) -> DeclId {
        let Some(c) = img.cspecs.get(i) else { return self.builder().record(h, tag, prev) };
        let tmpl = self.ast.first(ids[c.template as usize]);
        let args = self.image_spec_args(img, tys, ids, c);
        if let Some(head) = &c.head {
            let list = self.image_partial_head(img, ids, main, c.template, head);
            let al = self.ast.types.arg_list(&args);
            let p = match prev.and_then(|pd| self.ast.partial_spec_info(pd).map(|(pi, _)| (pd, pi)))
            {
                Some((pd, pi)) => {
                    self.builder().class_partial_spec_redecl(h, tmpl, list, al, tag, pd, pi)
                }
                None => self.builder().class_partial_spec(h, tmpl, list, al, tag),
            };
            let lexical = self.ast.decls.lexical_ctx(p).unwrap_or(self.ast.tu);
            self.note_spec_written_ns(p, None, lexical);
            self.note_partial_arg_end(p, main.get(head.arg_end));
            self.image_set_written(img, tys, ids, c, al, p);
            return p;
        }
        let locs = vec![h.loc; args.len()];
        let spec = self.check_template_args(tmpl, &args, &locs, h.loc).and_then(|conv| {
            if conv.by_address {
                Ok(self.class_specialization_decl(tmpl, conv, args.len(), h.loc))
            } else {
                self.class_spec_for_converted(tmpl, conv, &args, h.loc)
            }
        });
        let Ok(spec) = spec else {
            // Diagnosed: an unnamed class stands for it.
            let mut h = h;
            h.name = DeclName::EMPTY;
            return self.builder().record(h, tag, None);
        };
        self.discard_resolved_nttp_exprs(&args);
        let lexical = h.lexical.unwrap_or(h.ctx);
        let w = self.ast.types.arg_list(&args);
        let already = prev.is_some()
            || self
                .ast
                .spec_info(spec)
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization);
        if already {
            let d = self.builder().class_spec_redecl(spec, lexical, h.loc, tag);
            self.note_spec_written_ns(d, None, lexical);
            self.image_set_written(img, tys, ids, c, w, d);
            if h.misc.access() != kiln_ast::decl::Access::None {
                self.ast.decls.set_access(d, h.misc.access());
            }
            return d;
        }
        if let Some((k, _)) = self.ast.spec_info(spec) {
            self.ast.templates.update_spec(k, |s| {
                s.kind = SpecKind::ExplicitSpecialization;
                s.from = spec;
            });
        }
        self.image_set_written(img, tys, ids, c, w, spec);
        if let Some(r) = self.ast.decls.record(spec)
            && r.tag != tag
            && (r.tag == TagKind::Union) == (tag == TagKind::Union)
            && self.ast.definition(spec).is_none()
        {
            self.ast.decls.set_definition_tag(spec, tag);
        }
        self.builder().declare_spec_in(spec, lexical, h.loc);
        self.note_spec_written_ns(spec, None, lexical);
        if h.misc.access() != kiln_ast::decl::Access::None {
            self.ast.decls.set_access(spec, h.misc.access());
        }
        spec
    }

    /// Builds variable specialization record `i` (header `h`, type `ty`,
    /// specifiers `vspec`; WP-1307), as `act_on_var_spec_declarator`
    /// does; `None` when the record is no listed specialization.
    #[allow(clippy::too_many_arguments, reason = "the reader's tables and the record's head")]
    pub(super) fn image_var_spec(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &Locs,
        i: u32,
        h: DeclHead,
        ty: QualType,
        vspec: kiln_ast::decl::VarSpec,
        prev: Option<DeclId>,
    ) -> Option<DeclId> {
        let c = img.cspecs.get(i)?;
        let tmpl = self.ast.first(ids[c.template as usize]);
        let args = self.image_spec_args(img, tys, ids, c);
        let al = self.ast.types.arg_list(&args);
        if let Some(head) = &c.head {
            let list = self.image_partial_head(img, ids, main, c.template, head);
            let p = match prev.and_then(|pd| self.ast.partial_spec_info(pd).map(|(pi, _)| (pd, pi)))
            {
                Some((pd, pi)) => {
                    self.builder().var_partial_spec_redecl(h, tmpl, list, al, ty, vspec, pd, pi)
                }
                None => self.builder().var_partial_spec(h, tmpl, list, al, ty, vspec),
            };
            let lexical = self.ast.decls.lexical_ctx(p).unwrap_or(self.ast.tu);
            self.note_spec_written_ns(p, None, lexical);
            self.note_partial_arg_end(p, main.get(head.arg_end));
            self.image_set_written(img, tys, ids, c, al, p);
            return Some(p);
        }
        let locs = vec![h.loc; args.len()];
        let conv = self.check_template_args(tmpl, &args, &locs, h.loc).ok()?;
        let spec = if conv.by_address {
            self.var_specialization_decl(tmpl, conv, args.len(), h.loc, ty, vspec)
        } else {
            self.find_or_create_var_spec(tmpl, conv, &args, h.loc, ty, vspec, false).ok()?
        };
        self.discard_resolved_nttp_exprs(&args);
        let lexical = h.lexical.unwrap_or(h.ctx);
        let already = prev.is_some()
            || self
                .ast
                .spec_info(spec)
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization);
        if already {
            let d = self.builder().var_spec_redecl(spec, lexical, h.loc, ty, vspec);
            self.note_spec_written_ns(d, None, lexical);
            self.image_set_written(img, tys, ids, c, al, d);
            if h.misc.access() != kiln_ast::decl::Access::None {
                self.ast.decls.set_access(d, h.misc.access());
            }
            return Some(d);
        }
        self.image_set_written(img, tys, ids, c, al, spec);
        if let Some((k, _)) = self.ast.spec_info(spec) {
            self.ast.templates.update_spec(k, |s| {
                s.kind = SpecKind::ExplicitSpecialization;
                s.from = spec;
            });
        }
        self.builder().declare_spec_in(spec, lexical, h.loc);
        self.note_spec_written_ns(spec, None, lexical);
        Some(spec)
    }

    /// Gives `d`, the declaration listed specialization `c` built (whose
    /// arguments are `args`), its arguments as written (WP-3102): the
    /// expression sections built now, never converted.
    pub(super) fn image_set_written(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        c: &ClassSpec,
        args: kiln_ast::ArgListId,
        d: DeclId,
    ) {
        let w = match &c.written {
            WrittenArgs::None => return,
            WrittenArgs::Same => args,
            WrittenArgs::List(v) => {
                let mut out = Vec::with_capacity(v.len());
                for a in v {
                    out.push(self.image_carg(img, tys, ids, a));
                }
                self.ast.types.arg_list(&out)
            }
        };
        self.ast.templates.set_args_as_written(d, w, true);
    }

    /// The arguments of listed specialization `c`.
    pub(super) fn image_spec_args(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        c: &ClassSpec,
    ) -> Vec<TemplateArg> {
        let mut args = Vec::with_capacity(c.args.len());
        for a in &c.args {
            let x = match a {
                CArg::Pack(v) => {
                    let mut elems = Vec::with_capacity(v.len());
                    for x in v {
                        elems.push(self.image_carg(img, tys, ids, x));
                    }
                    TemplateArg::pack(self.ast.types.arg_list(&elems))
                }
                _ => self.image_carg(img, tys, ids, a),
            };
            args.push(x);
        }
        args
    }

    /// A partial specialization's template-head.
    fn image_partial_head(
        &mut self,
        img: &Image,
        ids: &[DeclId],
        main: &Locs,
        template: u32,
        head: &PartialHead,
    ) -> kiln_ast::TemplateParamListId {
        let ps: Vec<DeclId> = head.params.iter().map(|&p| ids[p as usize]).collect();
        let (t, l, r) = (main.get(head.tloc), main.get(head.langle), main.get(head.rangle));
        let depth = match img.decls[template as usize].payload {
            Payload::Template { depth, .. } => depth,
            _ => 0,
        };
        self.builder().template_param_list(t, l, r, depth, &ps, None)
    }

    fn image_carg(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        a: &CArg,
    ) -> TemplateArg {
        match a {
            // An explicit specialization's expression argument (WP-1344):
            // its section, built now.
            CArg::Arg(ArgRec::Expr(i, p)) => {
                let _ = self.image_record_section(img, tys, ids, *i);
                self.image_expr_arg(*i, *p)
            }
            CArg::Arg(x) => {
                let ty = self.image_ty(img, tys, ids, x.q());
                self.image_targ(ids, ty, x)
            }
            CArg::Parm(p) => self.template_param_arg(ids[*p as usize]),
            CArg::Pack(_) => TemplateArg::NULL,
        }
    }
}
