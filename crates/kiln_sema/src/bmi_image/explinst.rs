//! Explicit instantiations of class templates in the declaration image
//! (spec/modules.md §11.11, "Explicit instantiations"; WP-1307).
//!
//! `extern template class X<int>;` and `template class X<int>;`
//! ([temp.explicit]) make no declaration of their own: sema finds or
//! makes the specialization, instantiates its definition (and, for a
//! definition, its members' definitions, [temp.explicit]/10) and marks
//! its kind. The writer skips the specialization and its instantiated
//! members, as it skips an implicit instantiation, and lists each
//! explicit instantiation in a section of its own. Each entry carries the
//! template or member reference, the arguments as written, the directive's
//! location and lexical scope, and whether it is a definition. The reader
//! runs each one in order through `act_on_explicit_class_inst`, the parser's action,
//! once every record and body is built (an instantiation needs the
//! pattern's bodies) and before the specializations the unit used are
//! marked used, so an importer's uses see the same specialization kinds
//! as after a replay.
//!
//! Differences from a replay, by construction: the instantiations run
//! after the unit's last declaration instead of at the directive. In a
//! valid unit that changes nothing a program can observe: a partial or
//! explicit specialization declared after an instantiation that would
//! have used it is ill-formed ([temp.spec.partial.general]/1,
//! [temp.expl.spec]/7), and the end of the unit is a point of
//! instantiation too ([temp.point]/7).

use kiln_ast::decl::DeclKind;
use kiln_ast::modules::Owner;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, TemplateArg};
use kiln_ast::{DeclId, QualType};

use super::{ArgRec, Image, Locs, NONE, Payload, QRef, Rd, Res, W, Wr, Writer, bad};
use crate::Sema;

/// One explicit instantiation.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct ExplInst {
    /// The class template's record, or a member reference naming the
    /// template in an instantiated class.
    template: u32,
    /// The arguments as written.
    args: Vec<ArgRec>,
    /// The template-name's location (the specialization's after it).
    loc: u32,
    /// The namespace record the directive is in, or [`NONE`] (the
    /// translation unit).
    lexical: u32,
    /// The owner bits of the declarations it makes.
    owner: u8,
    /// `template class` (not `extern template class`).
    definition: bool,
    /// Every explicit instantiation targeting this class specialization, in
    /// source order: `(directive_loc, written_qualifier_steps)` where empty
    /// steps mean unqualified (`None`; WP-3721).
    qualifiers: Vec<(u32, Vec<super::NnsRec>)>,
    /// Overflow per-declaration written template arguments `(name_loc, args)`
    /// in source order when this class explicit instantiation has more than
    /// one written declaration; empty when declared once (WP-3766).
    written_args: Vec<(u32, Vec<ArgRec>)>,
}

/// The section, in declaration order of the specializations.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct ExplInsts {
    insts: Vec<ExplInst>,
}

impl Writer<'_, '_, '_> {
    /// Whether `d` is a class template specialization the unit
    /// explicitly instantiated.
    pub(super) fn is_explicit_class_inst(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        ast.decls.get(d).kind() == DeclKind::CXXRecord
            && ast.spec_info(d).is_some_and(|(_, si)| {
                matches!(
                    si.kind,
                    SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                )
            })
    }

    /// The attributes of specialization `d` that are not one of its
    /// pattern `from`'s declarations' (same kind and location: the
    /// instantiation copied those): the ones written on the explicit
    /// instantiation.
    fn written_attrs(&self, d: DeclId, from: DeclId) -> Vec<kiln_ast::attr::AttrNode> {
        let ast = &self.s.ast;
        let of = |x: DeclId| {
            ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(x)).map(|a| *ast.attrs.get(a))
        };
        let pat: Vec<_> =
            ast.redecls_of(from).take(4096).flat_map(of).map(|n| (n.kind, n.loc)).collect();
        of(d).filter(|n| !pat.contains(&(n.kind, n.loc))).collect()
    }

    /// Lists explicit instantiation `d` (a class template specialization;
    /// the caller skips it and its members).
    pub(super) fn explicit_class_inst(&mut self, d: DeclId) -> W<()> {
        let s = self.s;
        let ast = &s.ast;
        let n = ast.decls.get(d);
        let (_, si) = ast.spec_info(d).ok_or("a malformed specialization")?;
        let si = *si;
        // WP-1345: attributes the instantiation took from its template's
        // declarations (`preferred_name`) are made again when the
        // importer instantiates; ones written on the instantiation itself
        // (`visibility`) are listed with it (`Attrs::insts`).
        let own_attrs = if n.has(kiln_ast::decl::DeclFlags::HAS_ATTRS) {
            self.written_attrs(d, si.from)
        } else {
            Vec::new()
        };
        // Instantiate the template's own pattern. An instantiated member
        // template has a member reference that recovers its outer arguments.
        let described = ast.described_template(si.from).map(|t| ast.first(t));
        let from_template = ast.template_info(si.from).is_some()
            || described == Some(ast.first(si.template))
            || ast
                .templates
                .instantiated_from_map(si.template)
                .is_some_and(|origin| described == Some(ast.first(origin)));
        if si.from_args.is_some() || !from_template {
            return Err("an explicit instantiation of a partial specialization");
        }
        if self.constrained_template(si.template) {
            return Err("a specialization of a constrained template");
        }
        let template = match self.template_rec(si.template, 1) {
            Ok(record) => record,
            Err(why) => self.member_rec(si.template)?.ok_or(why)?,
        };
        let written = ast.templates.args_as_written(d).ok_or("a malformed specialization")?;
        let written: Vec<TemplateArg> = ast.types.args(written).to_vec();
        let converted: Vec<TemplateArg> = ast.types.args(si.args).to_vec();
        let packs = converted.iter().any(|a| matches!(a.view(), ArgView::Pack(_)));
        let mut args = Vec::with_capacity(written.len());
        for (k, a) in written.into_iter().enumerate() {
            let c = if packs { None } else { converted.get(k).copied() };
            let a = self.written_arg(a, c).ok_or(EXPLICIT_INST_ARG)?;
            args.push(self.arg_rec(a).map_err(|_| EXPLICIT_INST_ARG)?);
        }
        let lex = ast.decls.lexical_ctx(d).or(n.ctx()).unwrap_or(ast.tu);
        let lexical = if lex == ast.tu {
            NONE
        } else {
            match self.recs.get(&lex) {
                Some(&r) if matches!(self.img.decls[r as usize].payload, Payload::Namespace) => r,
                // A cascade of the namespace's own reason.
                None if ast.decls.get(lex).kind() == DeclKind::Namespace => {
                    return Err("an explicit instantiation in a namespace outside the image");
                }
                _ => return Err("an explicit instantiation in an unsupported scope"),
            }
        };
        let o = ast.modules.owner(d);
        let owner = u8::from(o.purview) | (u8::from(o.exported) << 1);
        let loc = self.loc(n.loc())?;
        let definition = si.kind == SpecKind::ExplicitInstantiationDefinition;
        let mut qualifiers = Vec::new();
        for (qloc, nns) in ast.explicit_inst_qualifiers(d) {
            let qloc = self.loc(qloc)?;
            let steps = match nns {
                Some(n) => self.nns_steps(n)?,
                None => Vec::new(),
            };
            qualifiers.push((qloc, steps));
        }
        let mut written_args = Vec::new();
        if let Some(extra) = ast
            .templates
            .spec_written_args_extra(d)
            .map(<[(kiln_source::Loc, kiln_ast::ArgListId)]>::to_vec)
        {
            written_args.reserve(extra.len());
            for (wloc, wlist) in extra {
                let wloc = self.loc(wloc)?;
                let recs = self.written_arg_recs(wlist)?;
                written_args.push((wloc, recs));
            }
        }
        let k = self.img.explinsts.insts.len() as u32;
        let before = self.img.attrs.insts.len();
        for a in own_attrs {
            if let Err(e) = self.inst_attr(a, k) {
                self.img.attrs.insts.truncate(before);
                return Err(e);
            }
        }
        self.img.explinsts.insts.push(ExplInst {
            template,
            args,
            loc,
            lexical,
            owner,
            definition,
            qualifiers,
            written_args,
        });
        Ok(())
    }
}

const EXPLICIT_INST_ARG: &str = "an explicit instantiation argument the image does not carry";

pub(super) fn encode_explicit_insts(w: &mut Wr, s: &ExplInsts) {
    w.len(s.insts.len());
    for x in &s.insts {
        w.u32(x.template);
        w.args(&x.args);
        w.u32(x.loc);
        w.u32(x.lexical);
        w.u8(x.owner | (u8::from(x.definition) << 2));
        w.len(x.qualifiers.len());
        for (qloc, steps) in &x.qualifiers {
            w.u32(*qloc);
            w.u8(u8::from(!steps.is_empty()));
            if !steps.is_empty() {
                w.steps(steps);
            }
        }
        w.len(x.written_args.len());
        for (wloc, wargs) in &x.written_args {
            w.u32(*wloc);
            w.args(wargs);
        }
    }
}

pub(super) fn decode_explicit_insts(r: &mut Rd) -> Res<ExplInsts> {
    let n = r.count(17)?;
    let mut insts = Vec::with_capacity(n);
    for _ in 0..n {
        let template = r.u32()?;
        let args = r.args()?;
        let (loc, lexical, bits) = (r.u32()?, r.u32()?, r.u8()?);
        if bits > 7 {
            return bad("bad explicit instantiation");
        }
        let qn = r.count(5)?;
        let mut qualifiers = Vec::with_capacity(qn);
        for _ in 0..qn {
            let qloc = r.u32()?;
            let has = r.u8()?;
            if has > 1 {
                return bad("bad explicit instantiation");
            }
            let steps = if has != 0 { r.steps()? } else { Vec::new() };
            qualifiers.push((qloc, steps));
        }
        let wn = r.count(4)?;
        let mut written_args = Vec::with_capacity(wn);
        for _ in 0..wn {
            let wloc = r.u32()?;
            let wargs = r.args()?;
            written_args.push((wloc, wargs));
        }
        insts.push(ExplInst {
            template,
            args,
            loc,
            lexical,
            owner: bits & 3,
            definition: bits & 4 != 0,
            qualifiers,
            written_args,
        });
    }
    Ok(ExplInsts { insts })
}

/// The number of explicit instantiations (WP-1345: attribute records
/// name one).
pub(super) fn inst_count(img: &Image) -> usize {
    img.explinsts.insts.len()
}

impl Image {
    /// [`inst_count`].
    pub(super) fn explinsts_len(&self) -> usize {
        inst_count(self)
    }
}

/// The section's locations, for the decoder's offset check.
pub(super) fn explicit_inst_locs(img: &Image, offs: &mut Vec<u32>) {
    for x in &img.explinsts.insts {
        offs.push(x.loc);
        offs.extend(x.qualifiers.iter().map(|(l, _)| *l));
        offs.extend(x.written_args.iter().map(|(l, _)| *l));
    }
}

/// Checks the section: each entry names a class template, directly or
/// through a member reference, a namespace or the translation unit,
/// and valid arguments (`qref_ok`: a type reference of the image).
pub(super) fn validate_explicit_insts(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    let payload = |record: u32| img.decls.get(record as usize).map(|r| &r.payload);
    for x in &img.explinsts.insts {
        let tmpl = match payload(x.template) {
            Some(Payload::Member { pattern, .. }) => payload(*pattern),
            other => other,
        };
        let lex_ok = x.lexical == NONE
            || img
                .decls
                .get(x.lexical as usize)
                .is_some_and(|r| matches!(r.payload, Payload::Namespace));
        let args_ok = x.args.iter().all(|a| match *a {
            ArgRec::Type(q) => qref_ok(q),
            ArgRec::Value(q, _) => super::spec::value_ty_ok(img, q),
            // A template (WP-1342).
            ArgRec::Template(d, 0) => super::tttp::tname_rec(img, d),
            // The writer lists converted arguments, never expressions
            // or dependent names.
            ArgRec::Expr(..)
            | ArgRec::Template(..)
            | ArgRec::DepTemplate(..)
            | ArgRec::Pack(_)
            | ArgRec::Hole => false,
        });
        let quals_ok = x.qualifiers.iter().all(|(_, steps)| {
            steps.is_empty()
                || (super::steps_ok(img, steps, img.decls.len())
                    && steps
                        .iter()
                        .all(|st| !matches!(st, super::NnsRec::Ty(q, _) if !qref_ok(*q))))
        });
        let written_ok = x.written_args.iter().all(|(_, wargs)| {
            wargs.iter().all(|a| super::written::written_arg_rec_ok(img, a, qref_ok))
        });
        if !matches!(tmpl, Some(Payload::Template { kind: 1, .. }))
            || !lex_ok
            || !args_ok
            || !quals_ok
            || !written_ok
        {
            return bad("bad explicit instantiation");
        }
    }
    Ok(())
}

/// The importer's side.
impl Sema<'_, '_> {
    /// Runs the unit's explicit instantiations (after the bodies), as
    /// the parser's action does.
    pub(super) fn image_explicit_insts(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        main: &Locs,
    ) {
        let unit = self.module_current_unit();
        for (k, x) in img.explinsts.insts.iter().enumerate() {
            let tmpl = self.ast.first(ids[x.template as usize]);
            let mut args = Vec::with_capacity(x.args.len());
            for a in &x.args {
                let ty = self.image_ty(img, tys, ids, a.q());
                args.push(self.image_targ(ids, ty, a));
            }
            let loc = main.get(x.loc);
            let locs = vec![loc; args.len()];
            let lexical = if x.lexical == NONE { self.ast.tu } else { ids[x.lexical as usize] };
            let owner = Owner { unit, purview: x.owner & 1 != 0, exported: x.owner & 2 != 0 };
            let next = self.ast.decls.next_id();
            self.ast.modules.set_owner_from(next, owner);
            let saved = std::mem::replace(&mut self.ctx, lexical);
            let spec =
                self.act_on_explicit_class_inst(tmpl, &args, &locs, !x.definition, None, loc);
            self.ctx = saved;
            if let Ok(spec) = spec {
                for (qloc, steps) in &x.qualifiers {
                    let nns = if steps.is_empty() {
                        None
                    } else {
                        let mut qt = |me: &mut Self, q: QRef| me.image_ty(img, tys, ids, q);
                        self.image_nns(img, steps, ids, &mut qt)
                    };
                    self.builder().push_explicit_inst_qualifier(spec, main.get(*qloc), nns);
                }
                for (wloc, wargs) in &x.written_args {
                    let list = self.image_written_arg_list(img, tys, ids, wargs);
                    self.builder().push_spec_written_args(spec, main.get(*wloc), list);
                }
                self.image_inst_attrs(img, k as u32, spec, main);
            }
        }
    }
}
