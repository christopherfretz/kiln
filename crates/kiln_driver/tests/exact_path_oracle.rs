//! Stage 0 independent signature oracle, deterministic move generator,
//! round-4 expected-failure probes, and attack-list tests for WP-3994
//! exact-path `DeclMap`.
//!
//! The oracle in this file shares ZERO code with `kiln_ast::exact_map_equiv`:
//! it renders every mapped declaration's signature in `P` and `P'` via
//! `kiln_ast::types::write_type` with an independent [`TypeNames`] adapter
//! that prints every referenced entity as its `DeclMap` image's qualified name,
//! physical extent, and canonical `P'` identity, then compares the rendered
//! strings alongside owner and entity coherence.
#![forbid(unsafe_code)]
#![allow(clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget, TemplLinkKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{
    ArgListId, ConstValueId, DeclId, ExprId, NnsId, QualType, RawId, TemplateParamListId,
};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::templates::{Requirement, SpecKind};
use kiln_ast::types::{PrintOptions, TypeNames, write_arg_list_scoped_of, write_nns, write_type};
use kiln_driver::exact_path::{
    DeclMap, ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, MovedDecl, TextReplacement,
    run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::SourceManager;
use kiln_source::symbol::Symbol;

// ===========================================================================
// Shared test helpers
// ===========================================================================

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let sanitized: String =
            name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let dir = std::env::temp_dir()
            .join(format!("kiln-exact-oracle-{sanitized}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opts_with_extents() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o
}

fn u32_of(x: usize) -> u32 {
    u32::try_from(x).unwrap()
}

fn decl_ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn decl_at(ast: &Ast, sm: &SourceManager, s: u32, e: u32, k: DeclKind) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == k
                && ast
                    .decl_extents
                    .decl_file_range(d, sm)
                    .is_ok_and(|fr| fr.start == s && fr.end == e)
        })
        .unwrap_or_else(|| panic!("no {k:?} at {s}..{e}"))
}

fn outermost_at(ast: &Ast, sm: &SourceManager, s: u32, e: u32) -> Option<DeclId> {
    let mut c: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decl_extents.decl_file_range(d, sm).is_ok_and(|fr| fr.start == s && fr.end == e)
        })
        .collect();
    c.sort_by_key(|&d| {
        let pri = match ast.decls.get(d).kind() {
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => 0u8,
            _ => 1u8,
        };
        (pri, d)
    });
    c.first().copied()
}

fn named(ast: &Ast, k: DeclKind, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind() == k && decl_ident(ast, d) == name)
        .collect()
}

fn find_ns_openings(ast: &Ast, ns_name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Namespace && decl_ident(ast, d) == ns_name
        })
        .collect()
}

/// Computes the exact byte insertion offset for either extreme placement:
/// - `at_first_opening_start == true`: right after `{` of `dst_openings[0]`
/// - `at_first_opening_start == false`: right before `}` of `dst_openings.last()`
fn paste_offset_for_dst(
    ast: &Ast,
    sm: &SourceManager,
    dst_openings: &[DeclId],
    at_first_opening_start: bool,
) -> u32 {
    if at_first_opening_start {
        let first = dst_openings[0];
        let ext = ast.decl_extents.get(first).expect("first dst opening has extent");
        let body_fr = kiln_ast::decl_extents::DeclExtents::span_file_range(ext.body, sm).unwrap();
        body_fr.start + 1
    } else {
        let last = *dst_openings.last().expect("at least one dst opening");
        let ext = ast.decl_extents.get(last).expect("last dst opening has extent");
        let body_fr = kiln_ast::decl_extents::DeclExtents::span_file_range(ext.body, sm).unwrap();
        body_fr.end - 1
    }
}

/// Builds a single-file move edit removing `decl` from its original §19 extent
/// and pasting it at `paste_at` (with `\n` padding).
fn build_move_edit(
    ast: &Ast,
    sm: &SourceManager,
    file_path: &Path,
    decl: DeclId,
    paste_at: u32,
) -> ExactPathEdit {
    let fr = ast.decl_extents.decl_file_range(decl, sm).expect("moved decl has file range");
    let text = fr.text(sm).expect("moved decl text").to_owned();
    let pad_before = "\n";
    let pad_after = "\n";
    let insert_text = format!("{pad_before}{text}{pad_after}");

    let del_len = fr.end - fr.start;
    let paste_base_in_p_prime = if fr.end <= paste_at { paste_at - del_len } else { paste_at };
    let target_start = paste_base_in_p_prime + u32_of(pad_before.len());
    let target_end = target_start + u32_of(text.len());

    ExactPathEdit {
        file_edits: vec![FileEdit {
            path: file_path.to_path_buf(),
            replacements: vec![
                TextReplacement::delete(fr.start, fr.end),
                TextReplacement::insert(paste_at, insert_text),
            ],
        }],
        moves: vec![MovedDecl {
            decl,
            target_file: file_path.to_path_buf(),
            target_start,
            target_end,
        }],
    }
}

// ===========================================================================
// Part 1: Independent Signature Oracle (shares ZERO code with exact_map_equiv)
// ===========================================================================

/// One discrepancy found by the independent signature oracle.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OracleFinding {
    p_decl: DeclId,
    pp_decl: DeclId,
    kind: DeclKind,
    aspect: &'static str,
    p_rendered: String,
    pp_rendered: String,
}

impl std::fmt::Display for OracleFinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "({:?} -> {:?}, {:?}, {}):\n  P : {}\n  P': {}",
            self.p_decl, self.pp_decl, self.kind, self.aspect, self.p_rendered, self.pp_rendered
        )
    }
}

/// Which side the oracle renderer is currently formatting.
#[derive(Clone, Copy)]
enum OracleSide<'a> {
    /// Rendering `P`: every referenced entity is projected through `DeclMap`
    /// onto its canonical `P'` entity identity (or `<unmapped:...>`).
    ProjectedFromP { p_ast: &'a Ast, pp_ast: &'a Ast, pp_sm: &'a SourceManager, map: &'a DeclMap },
    /// Rendering `P'` natively: every referenced entity is printed directly by
    /// its own canonical `P'` qualified name, physical extent, and id.
    NativePPrime { pp_ast: &'a Ast, pp_sm: &'a SourceManager, map: &'a DeclMap },
}

impl<'a> OracleSide<'a> {
    fn ast(self) -> &'a Ast {
        match self {
            Self::ProjectedFromP { p_ast, .. } => p_ast,
            Self::NativePPrime { pp_ast, .. } => pp_ast,
        }
    }
}

/// Builds a map of structural owners for declarations whose raw `DeclNode::ctx`
/// points to an enclosing namespace/class rather than their immediate owning
/// declaration (template parameters -> owning template/concept/partial spec;
/// function parameters -> owning function).
fn build_structural_owners(ast: &Ast) -> BTreeMap<DeclId, DeclId> {
    let mut owners = BTreeMap::new();
    for d in ast.decls.ids() {
        if let Some(tinfo) = ast.template_info(d) {
            record_tpl_param_owners(ast, tinfo.params, d, &mut owners);
            if let Some(pat) = tinfo.pattern {
                owners.insert(pat, d);
            }
        }
        if let Some((_, pinfo)) = ast.partial_spec_info(d) {
            record_tpl_param_owners(ast, pinfo.params, d, &mut owners);
        }
        if let Some(fd) = ast.decls.function(d) {
            for p in ast.lists.iter::<DeclId>(fd.params) {
                owners.entry(p).or_insert(d);
            }
        }
        if let Some(u) = ast.shadow_using(d) {
            owners.insert(d, u);
        }
    }
    owners
}

fn record_tpl_param_owners(
    ast: &Ast,
    tpl_id: TemplateParamListId,
    owner: DeclId,
    owners: &mut BTreeMap<DeclId, DeclId>,
) {
    let tpl = ast.templates.param_list(tpl_id);
    for p in ast.lists.iter::<DeclId>(tpl.params) {
        owners.entry(p).or_insert(owner);
        if let Some(tp) = ast.template_parm(p)
            && let Some(sub) = tp.params
        {
            record_tpl_param_owners(ast, sub, p, owners);
        }
    }
}

/// True if `d` is a compiler-predeclared implicit ABI entity (no source
/// location, `DeclFlags::IMPLICIT`, reserved `__`-prefixed name, such as
/// `std::__va_list` underlying `__builtin_va_list`).
fn is_predeclared_abi_builtin(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    if !n.has(DeclFlags::IMPLICIT) || n.loc().is_valid() {
        return false;
    }
    decl_ident(ast, d).starts_with("__")
}

/// Independent [`TypeNames`] implementation for the oracle.
///
/// Formats canonical types via `kiln_ast::types::write_type`, rendering every
/// referenced declaration through `OracleSide` so that `P` (projected through
/// `DeclMap`) and `P'` (rendered natively) produce identical strings iff all
/// referenced entities correspond under `DeclMap`.
struct OraclePrinter<'a> {
    side: OracleSide<'a>,
    owners: &'a BTreeMap<DeclId, DeclId>,
}

impl<'a> OraclePrinter<'a> {
    fn new(side: OracleSide<'a>, owners: &'a BTreeMap<DeclId, DeclId>) -> Self {
        Self { side, owners }
    }

    fn ast(&self) -> &'a Ast {
        self.side.ast()
    }

    /// Formats a canonical `P'` declaration with its qualified name, physical
    /// extent (`file:start..end`), and canonical `DeclId`.
    fn format_pp_entity(pp_ast: &Ast, pp_sm: &SourceManager, raw_pp: DeclId) -> String {
        let canon = pp_ast.first(raw_pp);
        let qname = qualified_name(pp_ast, canon);
        let extent = format_extent(pp_ast, pp_sm, canon);
        format!("E({qname} @ {extent} #{})", canon.index())
    }

    /// Resolves a `P` declaration's redeclaration group through `DeclMap` to a
    /// unique canonical `P'` entity, or reports split / unmapped.
    fn project_p_entity(old_ast: &Ast, new_ast: &Ast, map: &DeclMap, d: DeclId) -> ProjectedEntity {
        let mut images: BTreeSet<DeclId> = BTreeSet::new();
        for r in old_ast.redecls_of(d) {
            if let Some(r_prime) = map.get(r) {
                images.insert(new_ast.first(r_prime));
            }
        }
        if images.is_empty()
            && let Some(d_prime) = map.get(d)
        {
            images.insert(new_ast.first(d_prime));
        }
        match images.len() {
            0 => ProjectedEntity::Unmapped,
            1 => ProjectedEntity::Unique(*images.iter().next().unwrap()),
            _ => ProjectedEntity::Split(images),
        }
    }

    /// True if `d` (on `P'`) has at least one redeclaration with a pre-image in `DeclMap`.
    fn has_pre_image_in_group(pp_ast: &Ast, map: &DeclMap, d: DeclId) -> bool {
        if map.pre_image(d).is_some() {
            return true;
        }
        pp_ast.redecls_of(d).any(|r| map.pre_image(r).is_some())
    }

    /// Renders any referenced entity `d` in the current AST into `out`.
    fn write_entity(&self, d: DeclId, out: &mut String) {
        self.write_entity_depth(d, 0, out);
    }

    fn write_entity_depth(&self, d: DeclId, depth: u8, out: &mut String) {
        if depth > 24 {
            out.push_str("<depth-limit>");
            return;
        }
        let ast = self.ast();
        let canon = ast.first(d);
        let kind = ast.decls.get(canon).kind();

        // 1. Template parameters are identified structurally by (kind, depth, index, pack).
        if matches!(
            kind,
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) && let Some(tp) = ast.template_parm(canon)
        {
            let tag = match kind {
                DeclKind::TemplateTypeParm => "T",
                DeclKind::NonTypeTemplateParm => "NT",
                DeclKind::TemplateTemplateParm => "TT",
                _ => unreachable!(),
            };
            let _ = write!(
                out,
                "TP({tag},{},{},{})",
                tp.depth,
                tp.index,
                if tp.pack { "pack" } else { "one" }
            );
            return;
        }

        // 2. TranslationUnit always corresponds across P and P'.
        if kind == DeclKind::TranslationUnit {
            out.push_str("E(::TU)");
            return;
        }

        // 3. Direct mapping (on P) or native identity (on P').
        match self.side {
            OracleSide::ProjectedFromP { p_ast, pp_ast, pp_sm, map } => {
                match Self::project_p_entity(p_ast, pp_ast, map, canon) {
                    ProjectedEntity::Unique(pp_canon) => {
                        out.push_str(&Self::format_pp_entity(pp_ast, pp_sm, pp_canon));
                        return;
                    }
                    ProjectedEntity::Split(set) => {
                        let ids: Vec<String> =
                            set.iter().map(|id| format!("#{}", id.index())).collect();
                        let _ =
                            write!(out, "<split-entity:P#{}->{}>", canon.index(), ids.join("|"));
                        return;
                    }
                    ProjectedEntity::Unmapped => {}
                }
            }
            OracleSide::NativePPrime { pp_ast, pp_sm, map } => {
                // Fall through to structural formatting for unmapped implicit
                // instantiations and predeclared ABI builtins (mirroring P).
                let is_unmapped_structural = !Self::has_pre_image_in_group(pp_ast, map, canon)
                    && (is_implicit_spec(pp_ast, canon)
                        || pp_ast.templates.instantiated_from_map(canon).is_some()
                        || is_predeclared_abi_builtin(pp_ast, canon));
                if !is_unmapped_structural {
                    out.push_str(&Self::format_pp_entity(pp_ast, pp_sm, canon));
                    return;
                }
            }
        }

        // 3b. Compiler-predeclared implicit ABI builtin (e.g. `std::__va_list`),
        //     identical across runs under the same target.
        if is_predeclared_abi_builtin(ast, canon) {
            let _ = write!(out, "BUILTIN({})", qualified_name(ast, canon));
            return;
        }

        // 4. Implicit template specialization (unmapped on both sides): render
        //    structurally from primary template + canonical template args.
        if let Some((_, info)) = ast.spec_info(canon)
            && info.kind == SpecKind::ImplicitInstantiation
        {
            out.push_str("INST(");
            self.write_entity_depth(info.template, depth + 1, out);
            out.push('<');
            let cargs = ast.types.canonical_args(info.args);
            write_arg_list_scoped_of(&ast.types, self, canon, cargs, out);
            out.push_str(">)");
            return;
        }

        // 5. Member of an implicit template instantiation: render from enclosing
        //    instantiation + pattern declaration.
        if let Some(pattern) = ast.templates.instantiated_from_map(canon) {
            out.push_str("INST_MEM(");
            if let Some(ctx) = ast.decls.get(canon).ctx() {
                self.write_entity_depth(ctx, depth + 1, out);
            } else {
                out.push_str("<no-ctx>");
            }
            out.push_str("::");
            self.write_entity_depth(pattern, depth + 1, out);
            out.push(')');
            return;
        }

        // 6. Unmapped entity on P (never equals any E(...) on P').
        let qname = qualified_name(ast, canon);
        let _ = write!(out, "<unmapped:P#{}:{qname}>", canon.index());
    }

    fn write_canonical_type(&self, q: QualType, out: &mut String) {
        let canon = self.ast().types.canonical(q);
        write_type(&self.ast().types, self, canon, PrintOptions::CANONICAL, out);
    }

    fn write_opt_nns(&self, nns: Option<NnsId>, out: &mut String) {
        if let Some(n) = nns {
            write_nns(&self.ast().types, self, n, out);
        } else {
            out.push_str("<no-nns>");
        }
    }

    fn write_template_param_list(&self, tpl_id: TemplateParamListId, out: &mut String) {
        let ast = self.ast();
        let tpl = ast.templates.param_list(tpl_id);
        out.push_str("template<");
        let params: Vec<DeclId> = ast.lists.iter::<DeclId>(tpl.params).collect();
        for (i, &p) in params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            self.write_template_param_decl(p, out);
        }
        out.push('>');
        if let Some(req) = tpl.requires {
            out.push_str(" requires(");
            self.write_expr_depth(req, 0, out);
            out.push(')');
        }
    }

    fn write_template_param_decl(&self, p: DeclId, out: &mut String) {
        let ast = self.ast();
        let k = ast.decls.get(p).kind();
        let Some(info) = ast.template_parm(p) else {
            let _ = write!(out, "<no-tp-info:{k:?}>");
            return;
        };
        let pack = if info.pack { "..." } else { "" };
        match k {
            DeclKind::TemplateTypeParm => {
                let _ = write!(out, "type[{},{}]{pack}", info.depth, info.index);
                if let Some(c) = info.constraint {
                    out.push_str(" constraint=");
                    self.write_expr_depth(c, 0, out);
                }
            }
            DeclKind::NonTypeTemplateParm => {
                let _ = write!(out, "nttp[{},{}]{pack}:", info.depth, info.index);
                if let Some(ty) = ast.decls.get(p).ty() {
                    self.write_canonical_type(ty, out);
                } else {
                    out.push_str("<no-ty>");
                }
                if let Some(c) = info.constraint {
                    out.push_str(" constraint=");
                    self.write_expr_depth(c, 0, out);
                }
            }
            DeclKind::TemplateTemplateParm => {
                let _ = write!(out, "ttp[{},{}]{pack}(", info.depth, info.index);
                if let Some(sub) = info.params {
                    self.write_template_param_list(sub, out);
                }
                let _ = write!(out, ",{:?})", info.ttp_kind);
                if let Some(c) = info.constraint {
                    out.push_str(" constraint=");
                    self.write_expr_depth(c, 0, out);
                }
            }
            _ => {
                let _ = write!(out, "<other-tp:{k:?}>");
            }
        }
    }

    fn write_expr_depth(&self, e: ExprId, depth: u8, out: &mut String) {
        if depth > 24 {
            out.push_str("<expr-depth-limit>");
            return;
        }
        let ast = self.ast();
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::DeclRefExpr => {
                let target = ast.exprs.decl(e);
                out.push_str("ref(");
                self.write_entity(target, out);
                if let Some(extra) = ast.exprs.decl_ref_extra(e)
                    && let Some(targs) = extra.template_args
                {
                    out.push('<');
                    let cargs = ast.types.canonical_args(targs);
                    write_arg_list_scoped_of(&ast.types, self, target, cargs, out);
                    out.push('>');
                }
                out.push(')');
            }
            ExprKind::ConceptSpecializationExpr => {
                out.push_str("concept(");
                if let Some(concept) = DeclId::from_raw(n.a()) {
                    self.write_entity(concept, out);
                    if let Some(args) = ast.exprs.concept_spec_args(e) {
                        out.push('<');
                        let cargs = ast.types.canonical_args(args);
                        write_arg_list_scoped_of(&ast.types, self, concept, cargs, out);
                        out.push('>');
                    }
                } else {
                    out.push_str("<none>");
                }
                out.push(')');
            }
            ExprKind::UnresolvedLookupExpr => {
                out.push_str("unresolved(");
                if let Some(&nns) = ast.templates.expr_nns.get(e) {
                    write_nns(&ast.types, self, nns, out);
                }
                write_decl_name_simple(ast, ast.unresolved_name(e), out);
                let mut cands: Vec<String> = ast
                    .unresolved_decls(e)
                    .into_iter()
                    .map(|c| {
                        let mut s = String::new();
                        self.write_entity(c, &mut s);
                        s
                    })
                    .collect();
                cands.sort();
                cands.dedup();
                let _ = write!(out, "[{}])", cands.join(","));
            }
            ExprKind::MemberExpr => {
                out.push_str("mem(");
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push('.');
                self.write_entity(ast.exprs.decl(e), out);
                out.push(')');
            }
            ExprKind::CallExpr => {
                out.push_str("call(");
                self.write_expr_depth(ast.exprs.callee(e), depth + 1, out);
                out.push('(');
                let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.call_args(e)).collect();
                for (i, &a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_expr_depth(a, depth + 1, out);
                }
                out.push_str("))");
            }
            ExprKind::BinaryOperator => {
                let [lhs, rhs] = ast.exprs.operands(e);
                let op = ast.exprs.binary_op(e);
                out.push_str("bin(");
                self.write_expr_depth(lhs, depth + 1, out);
                let _ = write!(out, " {op:?} ");
                self.write_expr_depth(rhs, depth + 1, out);
                out.push(')');
            }
            ExprKind::UnaryOperator => {
                let op = ast.exprs.unary_op(e);
                let _ = write!(out, "un({op:?} ");
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push(')');
            }
            ExprKind::ParenExpr | ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr => {
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXDynamicCastExpr => {
                out.push_str("cast<");
                self.write_canonical_type(n.ty(), out);
                out.push_str(">(");
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push(')');
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                let tk = ast.exprs.trait_kind(e);
                let _ = write!(out, "{tk:?}(");
                if let Some(ty) = ast.exprs.trait_type_arg(e) {
                    self.write_canonical_type(ty, out);
                } else {
                    self.write_expr_depth(ExprId::new(n.a()), depth + 1, out);
                }
                out.push(')');
            }
            ExprKind::TypeTraitExpr => {
                let tt = ast.exprs.type_trait(e);
                let _ = write!(out, "trait({tt:?}<");
                let raw_tys = ast.lists.get(ast.exprs.type_trait_args(e));
                for (i, &r) in raw_tys.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    if let Some(q) = QualType::from_raw(r) {
                        self.write_canonical_type(q, out);
                    }
                }
                out.push_str(">)");
            }
            ExprKind::ConditionalOperator => {
                let [then_e, else_e] = ast.exprs.cond_arms(e);
                out.push_str("cond(");
                self.write_expr_depth(ExprId::new(n.a()), depth + 1, out);
                out.push_str(" ? ");
                self.write_expr_depth(then_e, depth + 1, out);
                out.push_str(" : ");
                self.write_expr_depth(else_e, depth + 1, out);
                out.push(')');
            }
            ExprKind::PackExpansionExpr => {
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push_str("...");
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                self.write_expr_depth(ast.exprs.subst_replacement(e), depth + 1, out);
            }
            ExprKind::RequiresExpr => {
                out.push_str("requires{");
                if let Some(req_data) = ast.requires_of(e) {
                    let params: Vec<DeclId> = ast.lists.iter::<DeclId>(req_data.params).collect();
                    out.push('(');
                    for (i, &p) in params.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        if let Some(ty) = ast.decls.get(p).ty() {
                            self.write_canonical_type(ty, out);
                        }
                    }
                    out.push_str("){");
                    for r in ast.templates.requirements(req_data) {
                        match *r {
                            Requirement::Simple(expr) => {
                                out.push_str("simple(");
                                self.write_expr_depth(expr, depth + 1, out);
                                out.push_str(");");
                            }
                            Requirement::Type(ty, _) => {
                                out.push_str("type(");
                                self.write_canonical_type(ty, out);
                                out.push_str(");");
                            }
                            Requirement::Compound { expr, noexcept, constraint } => {
                                out.push_str("compound(");
                                self.write_expr_depth(expr, depth + 1, out);
                                if noexcept.is_some() {
                                    out.push_str(" noexcept");
                                }
                                if let Some(c) = constraint {
                                    out.push_str(" -> ");
                                    self.write_expr_depth(c, depth + 1, out);
                                }
                                out.push_str(");");
                            }
                            Requirement::Nested(expr) => {
                                out.push_str("nested(");
                                self.write_expr_depth(expr, depth + 1, out);
                                out.push_str(");");
                            }
                        }
                    }
                    out.push('}');
                }
                out.push('}');
            }
            ExprKind::IntegerLiteral => {
                if let Some(v) = ast.exprs.int_value(e) {
                    let _ = write!(out, "int({v}:");
                    self.write_canonical_type(n.ty(), out);
                    out.push(')');
                } else {
                    TypeNames::write_expr(ast, e, out);
                }
            }
            ExprKind::CXXBoolLiteralExpr => {
                let _ = write!(out, "bool({})", ast.exprs.bool_value(e));
            }
            other => {
                let _ = write!(out, "{other:?}(");
                TypeNames::write_expr(ast, e, out);
                out.push(':');
                self.write_canonical_type(n.ty(), out);
                out.push(')');
            }
        }
    }

    /// Renders a declaration's full signature (kind, name, owner unless
    /// explicitly moved, and kind-specific signature) into a deterministic
    /// string for direct `P` vs `P'` comparison.
    fn render_decl_signature(&self, d: DeclId, is_explicit_move: bool) -> String {
        let ast = self.ast();
        let node = ast.decls.get(d);
        let kind = node.kind();
        let mut out = String::new();

        // 1. Kind + portable declaration name.
        let _ = write!(out, "kind={kind:?} name=");
        self.write_decl_own_name(d, &mut out);

        // 2. Owner coherence (skipped only for explicit moves, whose owner
        //    intentionally changed from source namespace to destination).
        if is_explicit_move {
            out.push_str(" owner=<explicit-move>");
        } else {
            out.push_str(" owner=");
            match semantic_owner(ast, self.owners, d) {
                Some(owner) => self.write_entity(owner, &mut out),
                None => out.push_str("ROOT"),
            }
        }

        // 3. Kind-specific signature.
        match kind {
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => {
                out.push_str(" ty=");
                if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
                if let Some(fd) = ast.decls.function(d) {
                    let sp = fd.spec;
                    let _ = write!(
                        out,
                        " spec(storage={:?},virtual={},pure={},constexpr={:?},explicit={})",
                        sp.storage(),
                        sp.is_virtual(),
                        sp.is_pure(),
                        sp.constexpr_kind(),
                        sp.is_explicit(),
                    );
                }
                if let Some(&req) = ast.templates.trailing_requires.get(d) {
                    out.push_str(" trailing_requires=");
                    self.write_expr_depth(req, 0, &mut out);
                }
                if let Some((_, sinfo)) = ast.spec_info(d) {
                    out.push_str(" spec_of=");
                    self.write_entity(sinfo.template, &mut out);
                    out.push('<');
                    let cargs = ast.types.canonical_args(sinfo.args);
                    write_arg_list_scoped_of(&ast.types, self, d, cargs, &mut out);
                    out.push('>');
                }
            }
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => {
                if let Some(tinfo) = ast.template_info(d) {
                    out.push(' ');
                    self.write_template_param_list(tinfo.params, &mut out);
                    if let Some(pat) = tinfo.pattern {
                        out.push_str(" pattern=[");
                        // Pattern's owner changes with an explicit template move.
                        out.push_str(&self.render_decl_signature(pat, is_explicit_move));
                        out.push(']');
                    }
                }
            }
            DeclKind::Concept => {
                if let Some(tinfo) = ast.template_info(d) {
                    out.push(' ');
                    self.write_template_param_list(tinfo.params, &mut out);
                    if let Some(c) = tinfo.constraint {
                        out.push_str(" constraint=");
                        self.write_expr_depth(c, 0, &mut out);
                    }
                }
            }
            DeclKind::CXXRecord => {
                if let Some(rd) = ast.decls.record(d) {
                    let _ = write!(out, " tag={:?}", rd.tag);
                }
                if let Some((_, pinfo)) = ast.partial_spec_info(d) {
                    out.push_str(" partial_of=");
                    self.write_entity(pinfo.template, &mut out);
                    out.push(' ');
                    self.write_template_param_list(pinfo.params, &mut out);
                    out.push_str(" args=<");
                    write_arg_list_scoped_of(&ast.types, self, d, pinfo.canonical, &mut out);
                    out.push('>');
                } else if let Some((_, sinfo)) = ast.spec_info(d) {
                    out.push_str(" spec_of=");
                    self.write_entity(sinfo.template, &mut out);
                    out.push_str(" args=<");
                    let cargs = ast.types.canonical_args(sinfo.args);
                    write_arg_list_scoped_of(&ast.types, self, d, cargs, &mut out);
                    out.push('>');
                }
            }
            DeclKind::Var | DeclKind::Field | DeclKind::Binding => {
                out.push_str(" ty=");
                if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
                if let Some((_, pinfo)) = ast.partial_spec_info(d) {
                    out.push_str(" partial_of=");
                    self.write_entity(pinfo.template, &mut out);
                    out.push(' ');
                    self.write_template_param_list(pinfo.params, &mut out);
                    out.push_str(" args=<");
                    write_arg_list_scoped_of(&ast.types, self, d, pinfo.canonical, &mut out);
                    out.push('>');
                } else if let Some((_, sinfo)) = ast.spec_info(d) {
                    out.push_str(" spec_of=");
                    self.write_entity(sinfo.template, &mut out);
                    out.push_str(" args=<");
                    let cargs = ast.types.canonical_args(sinfo.args);
                    write_arg_list_scoped_of(&ast.types, self, d, cargs, &mut out);
                    out.push('>');
                }
            }
            DeclKind::ParmVar => {
                out.push_str(" ty=");
                if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
                if let Some(pd) = ast.decls.param(d) {
                    let _ = write!(
                        out,
                        " idx={} pack={} exp_obj={}",
                        pd.index,
                        pd.flags & kiln_ast::decl::ParamData::PACK != 0,
                        pd.flags & kiln_ast::decl::ParamData::EXPLICIT_OBJECT != 0
                    );
                }
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                out.push_str(" underlying=");
                if let Some(td) = ast.decls.typedef(d) {
                    self.write_canonical_type(td.underlying, &mut out);
                } else if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
            }
            DeclKind::Enum => {
                if let Some(ed) = ast.decls.enumeration(d) {
                    let _ = write!(out, " scoped={} fixed={}", ed.is_scoped(), ed.is_fixed());
                    if ed.is_fixed()
                        && let Some(it) = ed.int_type
                    {
                        out.push_str(" underlying=");
                        self.write_canonical_type(it, &mut out);
                    }
                }
            }
            DeclKind::EnumConstant => {
                out.push_str(" ty=");
                if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
            }
            DeclKind::NamespaceAlias
            | DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UsingEnum => {
                out.push_str(" target=");
                if let Some(t) = ast.using_target(d) {
                    self.write_entity(t, &mut out);
                } else {
                    out.push_str("<none>");
                }
            }
            DeclKind::Using => {
                out.push_str(" qual=");
                self.write_opt_nns(ast.using_qualifier(d), &mut out);
                let mut targets: Vec<String> = ast
                    .using_shadows(d)
                    .map(|sh| {
                        let mut s = String::new();
                        if let Some(t) = ast.using_target(sh) {
                            self.write_entity(t, &mut s);
                        } else {
                            s.push_str("<none>");
                        }
                        s
                    })
                    .collect();
                targets.sort();
                let _ = write!(out, " targets=[{}]", targets.join(", "));
            }
            DeclKind::UsingDirective => {
                out.push_str(" nominated=");
                if let Some(t) = ast.using_target(d) {
                    self.write_entity(t, &mut out);
                } else {
                    out.push_str("<none>");
                }
            }
            DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists => {
                out.push_str(" qual=");
                self.write_opt_nns(ast.using_qualifier(d), &mut out);
            }
            DeclKind::Friend => {
                out.push_str(" friend=");
                match ast.decls.friend_target(d) {
                    FriendTarget::Decl(t) => self.write_entity(t, &mut out),
                    FriendTarget::Type { ty, .. } => self.write_canonical_type(ty, &mut out),
                }
            }
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => {
                out.push(' ');
                self.write_template_param_decl(d, &mut out);
            }
            DeclKind::Namespace => {
                if let Some(nd) = ast.decls.namespace(d) {
                    let _ = write!(
                        out,
                        " inline={} anon={}",
                        nd.is_inline(),
                        nd.flags & kiln_ast::decl::NamespaceData::ANONYMOUS != 0
                    );
                }
            }
            _ => {}
        }

        out
    }

    fn write_decl_own_name(&self, d: DeclId, out: &mut String) {
        let ast = self.ast();
        let name = ast.decls.get(d).name();
        match ast.names.view(name) {
            DeclNameView::Empty => out.push_str("<unnamed>"),
            DeclNameView::Identifier(s) => out.push_str(ast.symbols().as_str(s)),
            DeclNameView::Constructor(_) => out.push_str("<ctor>"),
            DeclNameView::Destructor(_) => out.push_str("<dtor>"),
            DeclNameView::Conversion(ty) => {
                out.push_str("operator ");
                self.write_canonical_type(ty, out);
            }
            DeclNameView::Operator(op) => {
                let _ = write!(out, "operator{op:?}");
            }
            DeclNameView::LiteralOperator(s) => {
                let _ = write!(out, "operator\"\"{}", ast.symbols().as_str(s));
            }
            DeclNameView::DeductionGuide(tmpl) => {
                out.push_str("<guide:");
                self.write_entity(tmpl, out);
                out.push('>');
            }
        }
    }
}

impl TypeNames for OraclePrinter<'_> {
    fn write_decl_name(&self, decl: DeclId, _scoped: bool, out: &mut String) {
        self.write_entity(decl, out);
    }

    fn specialization_args(&self, decl: DeclId) -> Option<ArgListId> {
        let ast = self.ast();
        // If this specialization is rendered structurally as INST(...) by
        // `write_entity`, suppress trailing `<args>` here so they are not
        // printed twice.
        let canon = ast.first(decl);
        let handled_by_inst = match self.side {
            OracleSide::ProjectedFromP { p_ast, pp_ast, map, .. } => {
                matches!(
                    Self::project_p_entity(p_ast, pp_ast, map, canon),
                    ProjectedEntity::Unmapped
                ) && is_implicit_spec(ast, canon)
            }
            OracleSide::NativePPrime { pp_ast, map, .. } => {
                !Self::has_pre_image_in_group(pp_ast, map, canon) && is_implicit_spec(ast, canon)
            }
        };
        if handled_by_inst {
            return None;
        }
        ast.spec_print_args(decl).map(|l| ast.types.canonical_args(l))
    }

    fn invented_parm(&self, decl: DeclId) -> Option<Option<(DeclId, ArgListId)>> {
        let ast = self.ast();
        let tp = ast.template_parm(decl)?;
        if !ast.decls.get(decl).has(DeclFlags::IMPLICIT) {
            return None;
        }
        Some(tp.constraint.and_then(|c| {
            let n = ast.exprs.get(c);
            if n.kind() != ExprKind::ConceptSpecializationExpr {
                return None;
            }
            Some((DeclId::from_raw(n.a())?, ArgListId::from_raw(n.b())?))
        }))
    }

    fn write_expr(&self, expr: ExprId, out: &mut String) {
        self.write_expr_depth(expr, 0, out);
    }

    fn write_value(&self, ty: QualType, value: ConstValueId, out: &mut String) {
        kiln_ast::dump::AstNames {
            exact_floats: true,
            ..kiln_ast::dump::AstNames::new(self.ast())
        }
        .write_value(ty, value, out);
    }

    fn write_symbol(&self, sym: Symbol, out: &mut String) {
        out.push_str(self.ast().symbols().as_str(sym));
    }

    fn write_template_param(&self, _associated: DeclId, index: u32, out: &mut String) {
        let _ = write!(out, "TP_IDX({index})");
    }

    fn is_anonymous_namespace(&self, ns: DeclId) -> bool {
        self.ast()
            .decls
            .namespace(self.ast().first(ns))
            .is_some_and(|n| n.flags & kiln_ast::decl::NamespaceData::ANONYMOUS != 0)
    }

    fn clang_compat(&self) -> u32 {
        22
    }
}

enum ProjectedEntity {
    Unique(DeclId),
    Split(BTreeSet<DeclId>),
    Unmapped,
}

fn is_implicit_spec(ast: &Ast, d: DeclId) -> bool {
    ast.spec_info(d).is_some_and(|(_, info)| info.kind == SpecKind::ImplicitInstantiation)
}

/// Independent semantic owner helper (mirrors AST containment without touching
/// `exact_map_equiv` or `exact_map` internals).
fn semantic_owner(ast: &Ast, owners: &BTreeMap<DeclId, DeclId>, d: DeclId) -> Option<DeclId> {
    let k = ast.decls.get(d).kind();
    if k == DeclKind::TranslationUnit {
        return None;
    }
    if let Some(&owner) = owners.get(&d) {
        return Some(owner);
    }
    if let Some((TemplLinkKind::Pattern, idx)) = ast.templ_link(d).get()
        && let Some(info) = ast.templates.info(idx)
    {
        return Some(info.decl);
    }
    let mut ctx = ast.decls.get(d).ctx();
    while let Some(c) = ctx {
        let cn = ast.decls.get(c);
        if cn.kind() == DeclKind::LinkageSpec && cn.has(DeclFlags::IMPLICIT) {
            ctx = cn.ctx();
            continue;
        }
        break;
    }
    ctx
}

fn qualified_name(ast: &Ast, d: DeclId) -> String {
    let mut parts = Vec::new();
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(c) = cur else { break };
        let k = ast.decls.get(c).kind();
        if k == DeclKind::TranslationUnit {
            break;
        }
        let mut seg = String::new();
        write_decl_name_simple(ast, ast.decls.get(c).name(), &mut seg);
        if seg.is_empty() {
            let _ = write!(seg, "<{k:?}>");
        }
        parts.push(seg);
        cur = ast.decls.get(c).ctx();
    }
    parts.reverse();
    if parts.is_empty() { "::".to_owned() } else { format!("::{}", parts.join("::")) }
}

fn write_decl_name_simple(ast: &Ast, name: DeclName, out: &mut String) {
    match ast.names.view(name) {
        DeclNameView::Empty => {}
        DeclNameView::Identifier(s) => out.push_str(ast.symbols().as_str(s)),
        DeclNameView::Constructor(_) => out.push_str("<ctor>"),
        DeclNameView::Destructor(_) => out.push_str("<dtor>"),
        DeclNameView::Conversion(_) => out.push_str("<conv>"),
        DeclNameView::Operator(op) => {
            let _ = write!(out, "operator{op:?}");
        }
        DeclNameView::LiteralOperator(s) => {
            let _ = write!(out, "operator\"\"{}", ast.symbols().as_str(s));
        }
        DeclNameView::DeductionGuide(_) => out.push_str("<guide>"),
    }
}

fn format_extent(ast: &Ast, sm: &SourceManager, d: DeclId) -> String {
    if let Ok(fr) = ast.decl_extents.decl_file_range(d, sm) {
        let fname = sm.file_name(fr.file);
        let base = Path::new(fname).file_name().and_then(|s| s.to_str()).unwrap_or(fname);
        format!("{base}:{}..{}", fr.start, fr.end)
    } else {
        "<no-extent>".to_owned()
    }
}

/// Runs the completely independent oracle over every mapped pair `(d, d')` in
/// `map`, checking:
/// 1. Rendered signature equality (`P` projected through `map` vs `P'` native),
///    including owner coherence (except explicit moves).
/// 2. Entity coherence (`I-entity`): two `P` decls are the same entity iff
///    their `P'` images are the same entity.
fn check_decl_map_oracle(
    old_ast: &Ast,
    new_ast: &Ast,
    new_sm: &SourceManager,
    map: &DeclMap,
    explicit_moves: &BTreeSet<DeclId>,
) -> Vec<OracleFinding> {
    let old_owners = build_structural_owners(old_ast);
    let new_owners = build_structural_owners(new_ast);
    let old_printer = OraclePrinter::new(
        OracleSide::ProjectedFromP { p_ast: old_ast, pp_ast: new_ast, pp_sm: new_sm, map },
        &old_owners,
    );
    let new_printer = OraclePrinter::new(
        OracleSide::NativePPrime { pp_ast: new_ast, pp_sm: new_sm, map },
        &new_owners,
    );

    let mut findings = Vec::new();

    // 1. Per-pair signature + owner check.
    for (&old_d, &new_d) in map.forward() {
        let is_moved = explicit_moves.contains(&old_d);
        let old_sig = old_printer.render_decl_signature(old_d, is_moved);
        let new_sig = new_printer.render_decl_signature(new_d, is_moved);
        if old_sig != new_sig {
            findings.push(OracleFinding {
                p_decl: old_d,
                pp_decl: new_d,
                kind: old_ast.decls.get(old_d).kind(),
                aspect: "signature",
                p_rendered: old_sig,
                pp_rendered: new_sig,
            });
        }
    }

    // 2. Entity-level bijection check (redeclaration-group coherence).
    let mut old_entity_to_new: BTreeMap<DeclId, BTreeSet<DeclId>> = BTreeMap::new();
    let mut new_entity_to_old: BTreeMap<DeclId, BTreeSet<DeclId>> = BTreeMap::new();
    for (&old_d, &new_d) in map.forward() {
        let old_canon = old_ast.first(old_d);
        let new_canon = new_ast.first(new_d);
        old_entity_to_new.entry(old_canon).or_default().insert(new_canon);
        new_entity_to_old.entry(new_canon).or_default().insert(old_canon);
    }
    for (old_canon, new_set) in &old_entity_to_new {
        if new_set.len() > 1 {
            let new_first = *new_set.iter().next().unwrap();
            let list: Vec<String> = new_set
                .iter()
                .map(|&id| OraclePrinter::format_pp_entity(new_ast, new_sm, id))
                .collect();
            findings.push(OracleFinding {
                p_decl: *old_canon,
                pp_decl: new_first,
                kind: old_ast.decls.get(*old_canon).kind(),
                aspect: "entity-split",
                p_rendered: format!("1 P entity ({})", qualified_name(old_ast, *old_canon)),
                pp_rendered: format!("{} P' entities: [{}]", new_set.len(), list.join(", ")),
            });
        }
    }
    for (new_canon, old_set) in &new_entity_to_old {
        if old_set.len() > 1 {
            let old_first = *old_set.iter().next().unwrap();
            let list: Vec<String> = old_set
                .iter()
                .map(|&id| format!("P#{}({})", id.index(), qualified_name(old_ast, id)))
                .collect();
            findings.push(OracleFinding {
                p_decl: old_first,
                pp_decl: *new_canon,
                kind: new_ast.decls.get(*new_canon).kind(),
                aspect: "entity-collapse",
                p_rendered: format!("{} distinct P entities: [{}]", old_set.len(), list.join(", ")),
                pp_rendered: format!(
                    "1 P' entity ({})",
                    OraclePrinter::format_pp_entity(new_ast, new_sm, *new_canon)
                ),
            });
        }
    }

    findings
}

// ===========================================================================
// Part 2: Round-4 Probes as Stage-0 Expected Failures (Attack List (a))
// ===========================================================================

fn move_one_r4(
    label: &str,
    code: &str,
    moved: &str,
    nth: usize,
    kind: DeclKind,
    dst_hdr: &str,
    check: impl Fn(&Ast, &Ast, &SourceManager, &DeclMap, DeclId) + Send + Sync,
) {
    let dir = Scratch::new(label);
    let main = dir.write("t.cpp", code);
    let s = code.match_indices(moved).nth(nth).unwrap().0;
    let e = s + moved.len();
    let paste_at = code.find(dst_hdr).unwrap() + dst_hdr.len();
    assert!(paste_at > e, "probe helper assumes the destination follows the source");
    let ins = format!("{moved}\n");
    let tgt_s = paste_at - moved.len();
    let tgt_e = tgt_s + moved.len();
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|x| (*x).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let d = decl_at(p_ast, p_sm, u32_of(s), u32_of(e), kind);
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::delete(u32_of(s), u32_of(e)),
                    TextReplacement::insert(u32_of(paste_at), ins.clone()),
                ],
            }],
            moves: vec![MovedDecl {
                decl: d,
                target_file: main.clone(),
                target_start: u32_of(tgt_s),
                target_end: u32_of(tgt_e),
            }],
        };
        let out =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |un| {
                let n_ast = un.front_end.ast;
                let n_sm = un.front_end.sm;
                un.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
                assert!(un.decl_map.get(d).is_some(), "[{label}] moved decl itself should map");
                check(p_ast, n_ast, n_sm, un.decl_map, d);
            })
            .unwrap_or_else(|err| panic!("[{label}] run_exact_path: {err}"));
        assert_eq!(out.report.errors, 0, "[{label}] P' errors: {:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
}

/// Round-4 H1 probe (single-overload variant) + Attack List (a):
/// Moving `N::T` to `M` silently rebinds kept `N::g(T)` from `N::g(N::T)` to
/// `N::g(::T)`. On Stage-0 head, `DeclMap` wrongly maps `g` (expected failure),
/// and the independent oracle MUST detect and flag that wrong mapping.
#[test]
fn r4_probe_h1_kept_decl_rebinds_single() {
    let code = "struct T {};\nnamespace N {\nstruct T {};\nvoid g(T);\n}\nnamespace M {\n}\n";
    move_one_r4(
        "h1-single",
        code,
        "struct T {};",
        1,
        DeclKind::CXXRecord,
        "namespace M {\n",
        |p_ast, n_ast, n_sm, map, moved_t| {
            let g = named(p_ast, DeclKind::Function, "g")[0];
            // STAGE-1: flip to `assert!(map.get(g).is_none());` and `assert!(findings.is_empty());`
            assert!(
                map.get(g).is_some(),
                "Stage-0 expected failure: today's DeclMap still wrongly maps rebound kept N::g(T)"
            );
            let moves = BTreeSet::from([moved_t]);
            let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, map, &moves);
            assert!(
                findings.iter().any(|f| f.p_decl == g && f.aspect == "signature"),
                "Attack List (a): independent oracle MUST flag H1 signature mismatch on N::g(T), got: {findings:?}"
            );
        },
    );
}

/// Round-4 H1 probe (two-overload collapse variant) + Attack List (a):
/// Moving `N::T` to `M` collapses two distinct overloads `N::g(N::T)` and
/// `N::g(::T)` into one entity `N::g(::T)` in `P'`. On Stage-0 head, `DeclMap`
/// maps both onto the same entity (expected failure), and the independent
/// oracle MUST catch both the signature mismatch and the entity collapse.
#[test]
fn r4_probe_h1_kept_decl_rebinds_overloads_collapse() {
    let code = "struct T {};\nnamespace N {\nstruct T {};\nvoid g(T);\nvoid g(::T);\n}\nnamespace M {\n}\n";
    move_one_r4(
        "h1-collapse",
        code,
        "struct T {};",
        1,
        DeclKind::CXXRecord,
        "namespace M {\n",
        |p_ast, n_ast, n_sm, map, moved_t| {
            let gs = named(p_ast, DeclKind::Function, "g");
            assert_eq!(gs.len(), 2);
            let (g0, g1) = (gs[0], gs[1]);
            assert_ne!(p_ast.first(g0), p_ast.first(g1), "two distinct P overloads");

            // STAGE-1: flip to `assert!(map.get(g0).is_none());` and `assert!(findings.is_empty());`
            let (Some(g0_p), Some(g1_p)) = (map.get(g0), map.get(g1)) else {
                panic!("Stage-0 expected failure: expected both overloads mapped pre-Stage-1");
            };
            assert_eq!(
                n_ast.first(g0_p),
                n_ast.first(g1_p),
                "Stage-0 expected failure: pre-Stage-1 map collapses both overloads into one P' entity"
            );

            let moves = BTreeSet::from([moved_t]);
            let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, map, &moves);
            assert!(
                findings.iter().any(|f| f.p_decl == g0 && f.aspect == "signature"),
                "Attack List (a): independent oracle MUST flag signature mismatch on g(T), got: {findings:?}"
            );
            assert!(
                findings.iter().any(|f| f.aspect == "entity-collapse"),
                "Attack List (a): independent oracle MUST flag entity collapse on g, got: {findings:?}"
            );
        },
    );
}

fn run_drift_probe(
    label: &str,
    main: &Path,
    code: &str,
    extra: &[String],
    drift: impl Fn() -> Option<Arc<kiln_source::Overlay>> + Send + Sync,
) -> Result<(), ExactPathError> {
    let mut cl: Vec<String> = vec!["-fsyntax-only".into(), "-std=c++20".into()];
    cl.extend(extra.iter().cloned());
    cl.push(main.to_str().unwrap().to_owned());

    let mut outcome: Option<Result<(), ExactPathError>> = None;
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let mut o = opts_with_extents();
        o.overlay = drift();
        let at = u32_of(code.find("namespace B {}").unwrap());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.to_path_buf(),
                replacements: vec![TextReplacement::insert(at, "// c\n")],
            }],
            moves: vec![],
        };
        outcome =
            Some(run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, o, &edit, |_| ()).map(|_| ()));
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
    outcome.expect("closure executed")
}

#[test]
fn r4_probe_h2_include_shadowing_on_disk() {
    let dir = Scratch::new("h2-shadow-disk");
    let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
    std::fs::create_dir_all(&d1).unwrap();
    std::fs::create_dir_all(&d2).unwrap();
    std::fs::write(d2.join("h.h"), "typedef int T;\n").unwrap();
    let code = "#include <h.h>\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let extra = vec![format!("-I{}", d1.display()), format!("-I{}", d2.display())];
    let shadow = d1.join("h.h");
    let res = run_drift_probe("shadow-disk", &main, code, &extra, || {
        std::fs::write(&shadow, "typedef long T;\n").unwrap();
        None
    });
    // STAGE-2: flip to assert!(matches!(res, Err(ExactPathError::InputDrift { .. })));
    assert!(
        res.is_ok(),
        "Stage-0 expected failure: shadowing header on disk is not yet refused as InputDrift (got {res:?})"
    );
}

#[test]
fn r4_probe_h2_include_shadowing_via_overlay() {
    let dir = Scratch::new("h2-shadow-overlay");
    let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
    std::fs::create_dir_all(&d1).unwrap();
    std::fs::create_dir_all(&d2).unwrap();
    std::fs::write(d2.join("h.h"), "typedef int T;\n").unwrap();
    let code = "#include <h.h>\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let extra = vec![format!("-I{}", d1.display()), format!("-I{}", d2.display())];
    let shadow = d1.join("h.h");
    let res = run_drift_probe("shadow-overlay", &main, code, &extra, || {
        let mut ov = kiln_source::Overlay::new();
        ov.create(&shadow, Arc::from(&b"typedef long T;\n"[..])).unwrap();
        Some(Arc::new(ov))
    });
    // STAGE-2: flip to assert!(matches!(res, Err(ExactPathError::InputDrift { .. })));
    assert!(
        res.is_ok(),
        "Stage-0 expected failure: shadowing header via overlay is not yet refused as InputDrift (got {res:?})"
    );
}

#[test]
fn r4_probe_h2_has_include_miss_to_hit() {
    let dir = Scratch::new("h2-has-include-miss-hit");
    let code = "#if __has_include(\"opt.h\")\ntypedef long T;\n#else\ntypedef int T;\n#endif\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let opt = dir.0.join("opt.h");
    let res = run_drift_probe("has-include-miss-hit", &main, code, &[], || {
        std::fs::write(&opt, "\n").unwrap();
        None
    });
    // STAGE-2: flip to assert!(matches!(res, Err(ExactPathError::InputDrift { .. })));
    assert!(
        res.is_ok(),
        "Stage-0 expected failure: __has_include miss->hit flip is not yet refused as InputDrift (got {res:?})"
    );
}

#[test]
fn r4_probe_h2_has_include_hit_to_miss() {
    let dir = Scratch::new("h2-has-include-hit-miss");
    let code = "#if __has_include(\"opt.h\")\ntypedef long T;\n#else\ntypedef int T;\n#endif\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let opt = dir.write("opt.h", "\n");
    let res = run_drift_probe("has-include-hit-miss", &main, code, &[], || {
        std::fs::remove_file(&opt).unwrap();
        None
    });
    // STAGE-2: flip to assert!(matches!(res, Err(ExactPathError::InputDrift { .. })));
    assert!(
        res.is_ok(),
        "Stage-0 expected failure: __has_include hit->miss flip is not yet refused as InputDrift (got {res:?})"
    );
}

#[test]
fn r4_probe_h2_has_embed_miss_to_hit() {
    let dir = Scratch::new("h2-has-embed-miss-hit");
    let code = "#if __has_embed(\"blob.bin\")\ntypedef long T;\n#else\ntypedef int T;\n#endif\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let blob = dir.0.join("blob.bin");
    let res = run_drift_probe("has-embed-miss-hit", &main, code, &[], || {
        std::fs::write(&blob, "x").unwrap();
        None
    });
    // STAGE-2: flip to assert!(matches!(res, Err(ExactPathError::InputDrift { .. })));
    assert!(
        res.is_ok(),
        "Stage-0 expected failure: __has_embed miss->hit flip is not yet refused as InputDrift (got {res:?})"
    );
}

/// Control from r4: a probed-and-present `#embed` resource whose content
/// changes IS already refused as `ExactPathError::InputDrift`.
#[test]
fn r4_control_embed_content_change_is_refused() {
    let dir = Scratch::new("r4-ctrl-embed");
    let blob = dir.write("blob.bin", "ab");
    let code = "constexpr unsigned char k[] = {\n#embed \"blob.bin\"\n};\nvoid f(char (&)[sizeof k]);\nnamespace A { int x; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let res = run_drift_probe("embed-change", &main, code, &["-std=c++26".into()], || {
        std::fs::write(&blob, "abc").unwrap();
        None
    });
    assert!(
        matches!(res, Err(ExactPathError::InputDrift { .. })),
        "control: modified #embed resource must be refused as InputDrift, got {res:?}"
    );
}

// ===========================================================================
// Part 3: Attack List (b) — Oracle stays completely quiet on existing valid moves
// ===========================================================================

const CONCEPTS: &str =
    "template<class T> concept C1 = true;\ntemplate<class T> concept C2 = sizeof(T) > 0;";

fn assert_oracle_quiet_on_valid_move(label: &str, prelude: &str, decl_src: &str, dst: &str) {
    let dir = Scratch::new(label);
    let code = format!("{prelude}\nnamespace A {{ {decl_src} }}\nnamespace {dst} {{\n}}\n");
    let main = dir.write("t.cpp", &code);
    let a_open = code.rfind("namespace A { ").unwrap() + "namespace A { ".len();
    let orig_s = u32_of(a_open);
    let orig_e = u32_of(a_open + decl_src.len());
    let dst_hdr = format!("namespace {dst} {{\n");
    let paste_at = u32_of(code.rfind(&dst_hdr).unwrap() + dst_hdr.len() - 1);
    let ins = format!("\n{decl_src}\n");
    let tgt_s = paste_at - u32_of(decl_src.len()) + 1;
    let tgt_e = tgt_s + u32_of(decl_src.len());

    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let d = outermost_at(p_ast, p_sm, orig_s, orig_e)
            .unwrap_or_else(|| panic!("[{label}] no decl at {orig_s}..{orig_e}"));
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::delete(orig_s, orig_e),
                    TextReplacement::insert(paste_at, ins.clone()),
                ],
            }],
            moves: vec![MovedDecl {
                decl: d,
                target_file: main.clone(),
                target_start: tgt_s,
                target_end: tgt_e,
            }],
        };
        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
            let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
            u.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
            assert!(
                u.decl_map.get(d).is_some(),
                "[{label}] valid moved decl must map, got {:?}",
                u.decl_map.unmapped_reason(d)
            );
            let moves = BTreeSet::from([d]);
            let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves);
            assert!(
                findings.is_empty(),
                "[{label}] Attack List (b): oracle must have 0 findings on valid move, got {}:\n{}",
                findings.len(),
                findings.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
            );
        })
        .unwrap_or_else(|e| panic!("[{label}] run_exact_path: {e}"));
        assert_eq!(out.report.errors, 0, "[{label}] P' errors: {:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
}

/// Attack List (b): runs the independent oracle across the PR's existing passing
/// valid-move tests (all 6 move kinds × 2 extreme paste positions from
/// `exact_path_lookup.rs`, plus all 11 positive valid-move scenarios from
/// `exact_path_attack.rs`) and asserts ZERO oracle findings.
#[test]
fn attack_b_oracle_quiet_on_existing_valid_moves() {
    // 1. All 11 positive valid-move scenarios from `exact_path_attack.rs`.
    let attack_valid_cases: &[(&str, &str, &str, &str)] = &[
        ("valid-requires-clause", CONCEPTS, "template<class T> requires C1<T> void f(T){}", "B"),
        ("valid-type-constraint", CONCEPTS, "template<C1 T> void g(T){}", "B"),
        ("valid-trailing-requires", CONCEPTS, "template<class T> void h(T) requires C1<T> {}", "B"),
        ("valid-constrained-auto-nttp", CONCEPTS, "template<C1 auto N> void na(){}", "B"),
        ("valid-ttp", "", "template<template<class> class TT> void tt(TT<int>){}", "B"),
        ("valid-unnamed-type-param", "struct { int a; } ua;", "void w(decltype(ua)){}", "B"),
        ("valid-using-decl", "namespace X { void u(int); }", "using X::u;", "B"),
        (
            "valid-partial-spec",
            "namespace A { template<class T> struct S {}; }",
            "template<class T> struct S<T*> {};",
            "A",
        ),
        (
            "valid-explicit-spec",
            "namespace A { template<class T> struct E {}; }",
            "template<> struct E<int> {};",
            "A",
        ),
        (
            "valid-class-ref-cv-members",
            "",
            "struct M { void m() & {} void m() && {} void c() const {} };",
            "B",
        ),
        (
            "valid-class-template-constrained-members",
            CONCEPTS,
            "template<class T> struct Q { void m() requires C1<T> {} void n() requires C2<T> {} };",
            "B",
        ),
    ];
    for &(label, prelude, decl_src, dst) in attack_valid_cases {
        assert_oracle_quiet_on_valid_move(label, prelude, decl_src, dst);
    }

    // 2. All 6 move kinds × 2 extreme paste positions from `exact_path_lookup.rs`.
    let dir = Scratch::new("lookup-valid-6x2");
    let src_code = r"
namespace Helper {
    int shared_val = 42;
    void helper_fn(int) {}
}

namespace Extra {
    int extra_sym = 99;
    int ambig_sym = 1;
}

namespace Other {
    int ambig_sym = 2;
}

namespace Src {
    int kept_src = 10;
    int moved_fn(int a, int b) {
        int local = a + b;
        return local;
    }
    struct MovedClass {
        int field = 0;
        int method() const { return field; }
        static void exercise() {
            MovedClass a;
            MovedClass b(a);
            MovedClass c(static_cast<MovedClass&&>(a));
            b = c;
            c = static_cast<MovedClass&&>(b);
        }
    };
    typedef int MovedTypedef;
    using MovedAlias = double;
    using Helper::shared_val;
    using namespace Extra;
}

namespace Dst {
    int dst_first = 1;
    using namespace Other;
}

namespace Dst {
    int dst_last = 2;
    void overloaded(double) {}
}
";
    let main = dir.write("main.cpp", src_code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let dst_openings = find_ns_openings(p_ast, "Dst");
        assert_eq!(dst_openings.len(), 2);

        let src_ns = find_ns_openings(p_ast, "Src")[0];
        let targets: Vec<(&str, DeclId)> = vec![
            ("moved_fn", named(p_ast, DeclKind::Function, "moved_fn")[0]),
            ("MovedClass", named(p_ast, DeclKind::CXXRecord, "MovedClass")[0]),
            ("MovedTypedef", named(p_ast, DeclKind::Typedef, "MovedTypedef")[0]),
            ("MovedAlias", named(p_ast, DeclKind::TypeAlias, "MovedAlias")[0]),
            ("UsingDecl", named(p_ast, DeclKind::Using, "shared_val")[0]),
            (
                "UsingDirective",
                p_ast
                    .decls
                    .ids()
                    .find(|&d| {
                        p_ast.decls.get(d).kind() == DeclKind::UsingDirective
                            && p_ast.enclosing_namespace(d) == src_ns
                    })
                    .unwrap(),
            ),
        ];

        for (name, decl) in targets {
            for at_start in [true, false] {
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, at_start);
                let edit = build_move_edit(p_ast, p_sm, &main, decl, paste_at);
                let out = run_exact_path(
                    p_ast,
                    p_sm,
                    &cfg,
                    "kiln++",
                    &cl,
                    opts_with_extents(),
                    &edit,
                    |u| {
                        let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                        u.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
                        let moves = BTreeSet::from([decl]);
                        let findings =
                            check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves);
                        assert!(
                            findings.is_empty(),
                            "[lookup-6x2:{name}:start={at_start}] oracle must have 0 findings, got {}:\n{}",
                            findings.len(),
                            findings
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join("\n")
                        );
                    },
                )
                .unwrap_or_else(|e| panic!("[lookup-6x2:{name}:start={at_start}] failed: {e}"));
                assert_eq!(out.report.errors, 0);
            }
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0, "P errors: {:?}", r.first_error);

    // 3. Cross-file move + overload set + inline namespace + namespace alias
    //    (from `overload_set_inline_ns_alias_and_cross_file_move`).
    {
        let scratch = Scratch::new("oracle-cross-file");
        let a_h = scratch.write(
            "a.h",
            "#pragma once\nnamespace Src {\n    inline namespace V1 {\n        int inline_kept = 7;\n    }\n    void overloaded(int) {}\n}\n",
        );
        let b_h = scratch.write(
            "b.h",
            "#pragma once\nnamespace Dst {\n    void overloaded(double) {}\n}\nnamespace DstAlias = Dst;\n",
        );
        let main_cpp =
            scratch.write("main.cpp", "#include \"a.h\"\n#include \"b.h\"\nint main_var = 0;\n");
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "-I",
            scratch.0.to_str().unwrap(),
            main_cpp.to_str().unwrap(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let src_ns = find_ns_openings(p_ast, "Src")[0];
            let src_ovl = named(p_ast, DeclKind::Function, "overloaded")
                .into_iter()
                .find(|&d| p_ast.enclosing_namespace(d) == src_ns)
                .unwrap();
            let dst_openings = find_ns_openings(p_ast, "Dst");
            let src_fr = p_ast.decl_extents.decl_file_range(src_ovl, p_sm).unwrap();
            let moved_text = src_fr.text(p_sm).unwrap().to_owned();
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_openings, false);
            let insert_text = format!("\n{moved_text}\n");
            let target_start = paste_at + 1;
            let target_end = target_start + u32_of(moved_text.len());
            let edit = ExactPathEdit {
                file_edits: vec![
                    FileEdit {
                        path: a_h.clone(),
                        replacements: vec![TextReplacement::delete(src_fr.start, src_fr.end)],
                    },
                    FileEdit {
                        path: b_h.clone(),
                        replacements: vec![TextReplacement::insert(paste_at, insert_text)],
                    },
                ],
                moves: vec![MovedDecl {
                    decl: src_ovl,
                    target_file: b_h.clone(),
                    target_start,
                    target_end,
                }],
            };
            let out =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                    u.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
                    let moves = BTreeSet::from([src_ovl]);
                    let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves);
                    assert!(
                        findings.is_empty(),
                        "[cross-file-overload] oracle must have 0 findings, got {}:\n{}",
                        findings.len(),
                        findings.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
                    );
                })
                .unwrap();
            assert_eq!(out.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 4. Twice-included unedited header (from `twice_included_unedited_header_maps_one_to_one`).
    {
        let scratch = Scratch::new("oracle-twice-hdr");
        let _hdr = scratch.write("twice.h", "extern int hdr_twice;\nextern void hdr_fn(int);\n");
        let main_cpp = scratch.write(
            "main.cpp",
            "#include \"twice.h\"\n#include \"twice.h\"\nnamespace App {\n    int editable = 1;\n}\n",
        );
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "-I",
            scratch.0.to_str().unwrap(),
            main_cpp.to_str().unwrap(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let editable = named(p_ast, DeclKind::Var, "editable")[0];
            let fr = p_ast.decl_extents.decl_file_range(editable, p_sm).unwrap();
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main_cpp.clone(),
                    replacements: vec![TextReplacement::new(
                        fr.start,
                        fr.end,
                        "int editable = 42;",
                    )],
                }],
                moves: vec![],
            };
            let out =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                    u.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
                    let findings =
                        check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &BTreeSet::new());
                    assert!(
                        findings.is_empty(),
                        "[twice-hdr] oracle must have 0 findings, got {}:\n{}",
                        findings.len(),
                        findings.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
                    );
                })
                .unwrap();
            assert_eq!(out.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 5. Deduction guides, lambdas, and builtins
    //    (from `owner_mapped_deduction_guides_lambdas_and_builtins`).
    {
        let scratch = Scratch::new("oracle-implicits-extra");
        let code = r"
namespace Impl {
    template <class T>
    struct Box {
        T value;
        Box(T v) : value(v) {}
    };

    int kept_fn(int x) {
        Box b(x);
        auto cap_lam = [x](int y) { return x + y; };
        int (*fp)(int) = [](int z) { return z + 1; };
        auto gen_lam = [](auto w) { return w; };
        long ex = __builtin_expect(b.value + cap_lam(1) + fp(2) + gen_lam(3), 1);
        return __builtin_abs(static_cast<int>(ex));
    }

    int edit_target = 0;
}
";
        let main_cpp = scratch.write("main.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main_cpp.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let edit_target = named(p_ast, DeclKind::Var, "edit_target")[0];
            let fr = p_ast.decl_extents.decl_file_range(edit_target, p_sm).unwrap();
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main_cpp.clone(),
                    replacements: vec![TextReplacement::new(
                        fr.start,
                        fr.end,
                        "int edit_target = 7;",
                    )],
                }],
                moves: vec![],
            };
            let out =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                    u.decl_map.verify_invariants(p_ast, n_ast).expect("invariants");
                    let findings =
                        check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &BTreeSet::new());
                    assert!(
                        findings.is_empty(),
                        "[implicits-extra] oracle must have 0 findings, got {}:\n{}",
                        findings.len(),
                        findings.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
                    );
                })
                .unwrap();
            assert_eq!(out.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

// ===========================================================================
// Part 4: Attack List (c) — Hand-swapping two pairs in a built DeclMap
// ===========================================================================

/// Attack List (c): hand-swapping two mapped pairs `(d1 -> d1', d2 -> d2')`
/// into `(d1 -> d2', d2 -> d1')` on BOTH:
/// 1. Distinct kind/name declarations (`struct S` <-> `void f(int)`), and
/// 2. Same-kind, same-name, same-owner overloads (`void f(int)` <-> `void f(double)`).
///
/// Confirms that the independent oracle catches BOTH swaps, and explicitly
/// records Stage-0 `verify_invariants` behavior (which currently checks only
/// totality + 1-to-1 bijection; Stage 1 will upgrade `verify_invariants` to
/// check Invariant I in full and reject both swaps).
#[test]
fn attack_c_hand_swap_detected_by_oracle_and_verify_invariants_audit() {
    let dir = Scratch::new("hand-swap");
    let code = "namespace N {\nstruct S {};\nvoid f(int);\nvoid f(double);\n}\nnamespace M {\n}\n";
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let at = u32_of(code.find("namespace M {").unwrap());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "// touch\n")],
            }],
            moves: vec![],
        };
        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
            let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
            let empty_moves = BTreeSet::new();

            // Baseline: valid map passes both verify_invariants and oracle.
            u.decl_map.verify_invariants(p_ast, n_ast).expect("baseline invariants");
            let base_findings =
                check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &empty_moves);
            assert!(base_findings.is_empty(), "baseline oracle findings: {base_findings:?}");

            let s_decl = named(p_ast, DeclKind::CXXRecord, "S")[0];
            let fs = named(p_ast, DeclKind::Function, "f");
            assert_eq!(fs.len(), 2);
            let (f_int, f_dbl) = (fs[0], fs[1]);

            // Swap 1: different kind & name (struct S <-> void f(int)).
            let mut swap_kind = u.decl_map.clone();
            assert!(swap_kind.swap_mapped_for_test(s_decl, f_int));
            let kind_findings =
                check_decl_map_oracle(p_ast, n_ast, n_sm, &swap_kind, &empty_moves);
            assert!(
                kind_findings.iter().any(|f| f.p_decl == s_decl)
                    && kind_findings.iter().any(|f| f.p_decl == f_int),
                "oracle MUST flag hand-swapped (S <-> f(int)), got: {kind_findings:?}"
            );
            // STAGE-1: flip to `assert!(swap_kind.verify_invariants(p_ast, n_ast).is_err());`
            assert!(
                swap_kind.verify_invariants(p_ast, n_ast).is_ok(),
                "Stage-0 baseline: verify_invariants checks totality+bijection only pre-Stage-1"
            );

            // Swap 2: same kind, same name, same owner overloads (f(int) <-> f(double)).
            let mut swap_ov = u.decl_map.clone();
            assert!(swap_ov.swap_mapped_for_test(f_int, f_dbl));
            let ov_findings = check_decl_map_oracle(p_ast, n_ast, n_sm, &swap_ov, &empty_moves);
            assert!(
                ov_findings.iter().any(|f| f.p_decl == f_int && f.aspect == "signature")
                    && ov_findings.iter().any(|f| f.p_decl == f_dbl && f.aspect == "signature"),
                "oracle MUST flag hand-swapped overloads (f(int) <-> f(double)), got: {ov_findings:?}"
            );
            // STAGE-1: flip to `assert!(swap_ov.verify_invariants(p_ast, n_ast).is_err());`
            assert!(
                swap_ov.verify_invariants(p_ast, n_ast).is_ok(),
                "Stage-0 baseline: verify_invariants checks totality+bijection only pre-Stage-1"
            );
        })
        .unwrap();
        assert_eq!(out.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ===========================================================================
// Part 5: Deterministic Move Generator (both extreme placements)
// ===========================================================================

struct GenUnit {
    name: &'static str,
    code: &'static str,
    src_namespaces: &'static [&'static str],
    dst_namespaces: &'static [&'static str],
}

fn generated_units() -> Vec<GenUnit> {
    vec![
        // 1. Overload sets + same-named types in nested and sibling namespaces.
        GenUnit {
            name: "overloads_and_nested_types",
            code: r"struct T {};
struct Z {};
namespace N {
struct T {};
void g(T);
void g(::T);
void g(int);
namespace Inner {
struct T {};
void h(T);
void h(Z);
}
}
namespace M {
int m_first = 1;
}
namespace M {
int m_last = 2;
}
",
            src_namespaces: &["N", "Inner"],
            dst_namespaces: &["M"],
        },
        // 2. Type aliases (`using U = T;` and `typedef`) with downstream functions.
        GenUnit {
            name: "type_aliases_and_typedefs",
            code: r"struct T {};
namespace A {
struct T {};
using U = T;
typedef T V;
void take_u(U);
void take_v(V);
void take_int(int);
}
namespace B {
int b_first = 1;
}
namespace B {
int b_last = 2;
}
",
            src_namespaces: &["A"],
            dst_namespaces: &["B"],
        },
        // 3. Using-declarations + overload sets across sibling namespaces.
        GenUnit {
            name: "using_decls_and_overloads",
            code: r"namespace Lib {
struct Tag {};
void helper(int);
void helper(double);
}
namespace Src {
struct Tag {};
using Lib::helper;
void use_tag(Tag);
void local_fn(int);
}
namespace Dst {
int d_first = 0;
}
namespace Dst {
int d_last = 1;
}
",
            src_namespaces: &["Src"],
            dst_namespaces: &["Dst"],
        },
        // 4. Using-directives in nested and sibling namespaces.
        GenUnit {
            name: "using_directives_nested_sibling",
            code: r"namespace Base {
struct Item {};
void op(int);
}
namespace Alt {
struct Other {};
}
namespace Src {
using namespace Base;
struct Item {};
void consume(Item);
void consume(int);
}
namespace Dst {
using namespace Alt;
int dst_a = 1;
}
namespace Dst {
int dst_b = 2;
}
",
            src_namespaces: &["Src"],
            dst_namespaces: &["Dst"],
        },
        // 5. Combined unit mixing overload sets, nested/sibling types, aliases,
        //    using-declarations, and using-directives.
        GenUnit {
            name: "combined_all_features",
            code: r"struct T {};
namespace Shared {
struct K {};
void shared_f(K);
}
namespace A {
using namespace Shared;
struct T {};
using AliasT = T;
typedef K AliasK;
using Shared::shared_f;
void f(T);
void f(::T);
void f(AliasT, int);
void f(AliasK);
}
namespace B {
int b_head = 1;
}
namespace B {
int b_tail = 2;
}
",
            src_namespaces: &["A"],
            dst_namespaces: &["B"],
        },
    ]
}

fn direct_movable_members(ast: &Ast, sm: &SourceManager, ns_name: &str) -> Vec<DeclId> {
    let openings = find_ns_openings(ast, ns_name);
    let mut out = Vec::new();
    for ns in openings {
        for m in ast.members(ns) {
            let k = ast.decls.get(m).kind();
            if matches!(
                k,
                DeclKind::Namespace | DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
            ) {
                continue;
            }
            if ast.decl_extents.decl_file_range(m, sm).is_ok() {
                out.push(m);
            }
        }
    }
    out
}

/// Deterministic generator sweep: exercises single-declaration moves at BOTH
/// extreme placements (start of destination's first opening and end of
/// destination's last opening) across all 5 unit families, running
/// `verify_invariants` and the independent oracle on every move.
#[test]
fn generator_single_decl_moves_both_extreme_placements() {
    let units = generated_units();
    let mut moves_attempted = 0usize;
    let mut valid_p_prime_moves = 0usize;
    let mut clean_moves = 0usize;
    let mut moves_with_h1_findings = 0usize;
    let mut total_h1_findings = 0usize;
    let mut unexpected_findings: Vec<String> = Vec::new();

    for unit in &units {
        let dir = Scratch::new(unit.name);
        let main = dir.write("gen.cpp", unit.code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);

            for &src_ns in unit.src_namespaces {
                let members = direct_movable_members(p_ast, p_sm, src_ns);
                assert!(!members.is_empty(), "[{}] no movable members in {src_ns}", unit.name);

                for &dst_ns in unit.dst_namespaces {
                    let dst_openings = find_ns_openings(p_ast, dst_ns);
                    assert!(
                        dst_openings.len() >= 2,
                        "[{}] dst {dst_ns} must have >= 2 openings for both extreme placements",
                        unit.name
                    );

                    for &decl in &members {
                        for at_start in [true, false] {
                            moves_attempted += 1;
                            let paste_at =
                                paste_offset_for_dst(p_ast, p_sm, &dst_openings, at_start);
                            let edit = build_move_edit(p_ast, p_sm, &main, decl, paste_at);
                            let move_label = format!(
                                "{}:{src_ns}::{}->{dst_ns}:start={at_start}",
                                unit.name,
                                qualified_name(p_ast, decl)
                            );
                            let out = run_exact_path(
                                p_ast,
                                p_sm,
                                &cfg,
                                "kiln++",
                                &cl,
                                opts_with_extents(),
                                &edit,
                                |u| {
                                    let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                                    u.decl_map.verify_invariants(p_ast, n_ast).unwrap_or_else(
                                        |e| panic!("[{move_label}] invariants: {e}"),
                                    );
                                    let moves = BTreeSet::from([decl]);
                                    check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves)
                                },
                            )
                            .unwrap_or_else(|e| panic!("[{move_label}] run_exact_path: {e}"));

                            // Only evaluate oracle findings when P' is a valid
                            // error-free C++ translation unit.
                            if out.report.errors > 0 {
                                continue;
                            }
                            valid_p_prime_moves += 1;
                            let findings = out.report.value.unwrap_or_default();
                            if findings.is_empty() {
                                clean_moves += 1;
                                continue;
                            }

                            // Stage-0 classification: every finding on the current
                            // head must be a genuine H1 kept-decl rebinding bug
                            // (unmoved decls whose signature or entity identity
                            // changed after the move).
                            let mut all_kept_rebind = true;
                            for f in &findings {
                                let is_moved = f.p_decl == decl;
                                let is_kept_sig_or_entity = !is_moved
                                    && matches!(
                                        f.aspect,
                                        "signature" | "entity-collapse" | "entity-split"
                                    );
                                if !is_kept_sig_or_entity {
                                    all_kept_rebind = false;
                                    unexpected_findings.push(format!("[{move_label}] {f}"));
                                }
                            }
                            if all_kept_rebind {
                                moves_with_h1_findings += 1;
                                total_h1_findings += findings.len();
                            }
                        }
                    }
                }
            }
        })
        .unwrap();
        assert_eq!(r.errors, 0, "[{}] P errors: {:?}", unit.name, r.first_error);
    }

    eprintln!(
        "Stage-0 generator summary: attempted={moves_attempted}, valid_p_prime={valid_p_prime_moves}, \
         clean_0_findings={clean_moves}, moves_with_h1_findings={moves_with_h1_findings}, \
         total_h1_findings={total_h1_findings}, unexpected={}",
        unexpected_findings.len()
    );

    assert!(
        valid_p_prime_moves >= 25,
        "generator should exercise >= 25 valid P' moves, ran {valid_p_prime_moves}"
    );
    assert!(
        clean_moves > 0,
        "generator must have clean non-rebinding moves with 0 oracle findings"
    );
    assert!(
        unexpected_findings.is_empty(),
        "unexpected non-H1 oracle findings ({}):\n{}",
        unexpected_findings.len(),
        unexpected_findings.join("\n")
    );
    // STAGE-1: flip to `assert_eq!(moves_with_h1_findings, 0);` once Stage 1
    // certifies kept declarations!
    assert!(
        moves_with_h1_findings > 0,
        "Stage-0 expected failure: generator+oracle must actively catch H1 rebinding bugs pre-Stage-1"
    );
}
