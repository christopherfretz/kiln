//! Independent signature oracle, deterministic move generator, round-4
//! probes, and full Stage 1 attack-list tests for WP-3994 exact-path `DeclMap`.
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
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclFlags, DeclKind, FriendTarget, TemplLinkKind};
use kiln_ast::expr::{CastKind, ExprKind, TypeidOperand};
use kiln_ast::ids::{
    ArgListId, AttrId, ConstValueId, DeclId, ExprId, ListId, NnsId, QualType, RawId,
    TemplateParamListId,
};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef, lookup_in_namespace};
use kiln_ast::templates::{Requirement, SpecKind};
use kiln_ast::types::{
    ExcSpec, NoexceptValue, PrintOptions, TypeNames, write_arg_list_scoped_of, write_nns,
    write_type,
};
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, RefRole,
    RouteState, WrittenRefId,
};
use kiln_driver::exact_path::{
    AmbientField, CounterConflictKind, DeclMap, ExactPathConfig, ExactPathEdit, ExactPathError,
    ExactPathUnit, FileEdit, FloorViolation, InvalidMoveReason, KeptLineShift,
    LexicalContextComponent, LineFileMacroKind, MacroBindingState, MovedDecl, MovedLineFileNote,
    PositionBuiltin, TextReplacement, UnmappedReason, run_exact_path,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{RequalSession, requal_admissible, respell_admissible};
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
    o.record_lookups = true;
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
        paste_floor: None,
    }
}

/// Builds a single-file edit moving multiple declarations in `decls` together
/// to `paste_at` (preserving their order).
fn build_multi_move_edit(
    ast: &Ast,
    sm: &SourceManager,
    file_path: &Path,
    decls: &[DeclId],
    paste_at: u32,
) -> ExactPathEdit {
    let mut items: Vec<(DeclId, u32, u32, String)> = decls
        .iter()
        .map(|&d| {
            let fr = ast.decl_extents.decl_file_range(d, sm).expect("moved decl has file range");
            let text = fr.text(sm).expect("moved decl text").to_owned();
            (d, fr.start, fr.end, text)
        })
        .collect();
    items.sort_by_key(|&(_, s, _, _)| s);

    let del_before_paste: u32 =
        items.iter().filter(|&&(_, _, e, _)| e <= paste_at).map(|&(_, s, e, _)| e - s).sum();
    let mut insert_text = String::from("\n");
    let mut cursor = paste_at - del_before_paste + 1;
    let mut moves = Vec::with_capacity(items.len());
    let mut reps: Vec<TextReplacement> =
        items.iter().map(|&(_, s, e, _)| TextReplacement::delete(s, e)).collect();

    for (d, _, _, text) in items {
        let len = u32_of(text.len());
        moves.push(MovedDecl {
            decl: d,
            target_file: file_path.to_path_buf(),
            target_start: cursor,
            target_end: cursor + len,
        });
        insert_text.push_str(&text);
        insert_text.push('\n');
        cursor += len + 1;
    }
    reps.push(TextReplacement::insert(paste_at, insert_text));

    ExactPathEdit {
        file_edits: vec![FileEdit { path: file_path.to_path_buf(), replacements: reps }],
        moves,
        paste_floor: None,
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

    fn gap_tag(self) -> &'static str {
        match self {
            Self::ProjectedFromP { .. } => "ORACLE_GAP_P",
            Self::NativePPrime { .. } => "ORACLE_GAP_PP",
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

/// Independent helper to extract sorted `abi_tag` names from `d`.
fn oracle_abi_tags(ast: &Ast, d: DeclId) -> Vec<&str> {
    if !ast.attrs.has_kind(AttrKind::ABI_TAG) {
        return Vec::new();
    }
    let mut tags: Vec<&str> = ast
        .lists
        .iter::<AttrId>(ast.attrs.of_decl(d))
        .filter_map(|aid| {
            let n = ast.attrs.get(aid);
            (n.kind == AttrKind::ABI_TAG && n.a != 0)
                .then(|| ast.symbols().as_str(Symbol::from_index(n.a)))
        })
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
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
            let _ = write!(out, "<{}:depth-limit>", self.side.gap_tag());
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

        // 3b. Compiler-predeclared implicit ABI builtin (e.g. `std::__va_list`).
        if is_predeclared_abi_builtin(ast, canon) {
            let _ = write!(out, "BUILTIN({})", qualified_name(ast, canon));
            return;
        }

        // 4. Implicit/undeclared template specialization (unmapped on both sides).
        if is_implicit_spec(ast, canon)
            && let Some((_, info)) = ast.spec_info(canon)
        {
            out.push_str("INST(");
            self.write_entity_depth(info.template, depth + 1, out);
            out.push('<');
            let cargs = ast.types.canonical_args(info.args);
            write_arg_list_scoped_of(&ast.types, self, canon, cargs, out);
            out.push_str(">)");
            return;
        }

        // 5. Member of an implicit template instantiation.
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

    fn write_exc_spec(&self, fn_decl: DeclId, ty: QualType, out: &mut String) {
        let ast = self.ast();
        let Some(fp) = ast.types.proto(ast.types.canonical(ty)) else {
            return;
        };
        let exc = ast.types.exc_spec(fp);
        out.push_str(" exc=");
        match exc {
            ExcSpec::None => out.push_str("none"),
            ExcSpec::Nothrow => out.push_str("nothrow"),
            ExcSpec::DynamicNone => out.push_str("throw()"),
            ExcSpec::NothrowAttr => out.push_str("nothrow_attr"),
            ExcSpec::BasicNoexcept => out.push_str("noexcept"),
            ExcSpec::NoexceptExpr { expr, value } => match value {
                NoexceptValue::True => out.push_str("noexcept(true)"),
                NoexceptValue::False => out.push_str("noexcept(false)"),
                NoexceptValue::Dependent(p) => {
                    out.push_str("noexcept_dep(");
                    if let Some(e) = ast.types.profile_expr(p) {
                        self.write_expr_depth(e, 0, out);
                    } else {
                        self.write_expr_depth(expr, 0, out);
                    }
                    out.push(')');
                }
            },
            ExcSpec::DependentNoexcept(p) => {
                out.push_str("noexcept_dep(");
                if let Some(e) = ast.types.profile_expr(p) {
                    self.write_expr_depth(e, 0, out);
                } else {
                    let _ = write!(out, "<{}:profile>", self.side.gap_tag());
                }
                out.push(')');
            }
            ExcSpec::Dynamic(tl) => {
                out.push_str("throw(");
                for (i, &t) in ast.types.type_list_types(tl).iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_canonical_type(t, out);
                }
                out.push(')');
            }
            ExcSpec::Deferred(d) => {
                if d == fn_decl {
                    out.push_str("deferred(self)");
                } else {
                    out.push_str("deferred(");
                    self.write_entity(d, out);
                    out.push(')');
                }
            }
        }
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

    fn write_expr_list(&self, list: ListId, depth: u8, out: &mut String) {
        let ast = self.ast();
        let items: Vec<ExprId> = ast.lists.iter::<ExprId>(list).collect();
        for (i, &a) in items.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            self.write_expr_depth(a, depth + 1, out);
        }
    }

    fn write_opt_expr_targs(&self, e: ExprId, owner_decl: DeclId, out: &mut String) {
        let ast = self.ast();
        if let Some(&targs) = ast.templates.expr_targs.get(e) {
            out.push('<');
            let cargs = ast.types.canonical_args(targs);
            write_arg_list_scoped_of(&ast.types, self, owner_decl, cargs, out);
            out.push('>');
        }
    }

    /// Strict expression printer (Stage-0 review M1): every supported
    /// expression kind explicitly projects referenced entities, NNS, types, and
    /// template arguments through `self`; any unhandled `ExprKind` emits a
    /// side-tagged `ORACLE_GAP_P`/`ORACLE_GAP_PP` token so it ALWAYS flags
    /// instead of silently falling back to unprojected AST text!
    fn write_expr_depth(&self, e: ExprId, depth: u8, out: &mut String) {
        if depth > 24 {
            let _ = write!(out, "<{}:expr-depth-limit>", self.side.gap_tag());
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
            ExprKind::DependentScopeDeclRefExpr => {
                out.push_str("dep_ref(");
                if let Some(nns) = NnsId::from_raw(n.a()) {
                    write_nns(&ast.types, self, nns, out);
                }
                write_decl_name_simple(ast, ast.dependent_scope_ref_name(e), out);
                self.write_opt_expr_targs(e, ast.tu, out);
                out.push(')');
            }
            ExprKind::UnresolvedLookupExpr => {
                out.push_str("unresolved(");
                if let Some(&nns) = ast.templates.expr_nns.get(e) {
                    write_nns(&ast.types, self, nns, out);
                }
                write_decl_name_simple(ast, ast.unresolved_name(e), out);
                self.write_opt_expr_targs(e, ast.tu, out);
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
            ExprKind::CXXDependentScopeMemberExpr => {
                out.push_str("dep_mem(");
                if let Some(base) = ExprId::from_raw(n.a()) {
                    self.write_expr_depth(base, depth + 1, out);
                    out.push_str(if (n.aux() & 1) != 0 { "->" } else { "." });
                }
                if let Some(&nns) = ast.templates.expr_nns.get(e) {
                    write_nns(&ast.types, self, nns, out);
                }
                if let Some(dn) = DeclName::from_raw(n.b()) {
                    write_decl_name_simple(ast, dn, out);
                }
                self.write_opt_expr_targs(e, ast.tu, out);
                out.push(')');
            }
            ExprKind::MemberExpr => {
                out.push_str("mem(");
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push_str(if n.has(kiln_ast::expr::ExprFlags::ARROW) { "->" } else { "." });
                let target = ast.exprs.decl(e);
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
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                let _ = write!(out, "{:?}(", n.kind());
                if n.kind() == ExprKind::CXXOperatorCallExpr {
                    let _ = write!(out, "op={:?},", ast.exprs.operator_call_op(e));
                }
                self.write_expr_depth(ast.exprs.callee(e), depth + 1, out);
                out.push('(');
                self.write_expr_list(ast.exprs.call_args(e), depth, out);
                out.push_str("))");
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (op, args) = ast.exprs.rewritten_written(e);
                let _ = write!(out, "rewritten({op:?}(");
                self.write_expr_list(args, depth, out);
                out.push_str("))");
            }
            ExprKind::BinaryOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::PackIndexingExpr => {
                let _ = write!(out, "{:?}(aux={},", n.kind(), n.aux());
                if let Some(lhs) = ExprId::from_raw(n.a()) {
                    self.write_expr_depth(lhs, depth + 1, out);
                }
                out.push(',');
                if let Some(rhs) = ExprId::from_raw(n.b()) {
                    self.write_expr_depth(rhs, depth + 1, out);
                }
                out.push(')');
            }
            ExprKind::CXXFoldExpr => {
                let _ = write!(out, "fold(aux={},", n.aux());
                if let Some(lhs) = ExprId::from_raw(n.a()) {
                    self.write_expr_depth(lhs, depth + 1, out);
                }
                out.push(',');
                if let Some(rhs) = ExprId::from_raw(n.b()) {
                    self.write_expr_depth(rhs, depth + 1, out);
                }
                out.push(')');
            }
            ExprKind::CompoundAssignOperator => {
                let _ = write!(out, "compound_assign(aux={},", n.aux());
                if let Some(lhs) = ExprId::from_raw(n.a()) {
                    self.write_expr_depth(lhs, depth + 1, out);
                }
                out.push(',');
                self.write_expr_depth(ast.exprs.compound_assign(e).rhs, depth + 1, out);
                out.push(')');
            }
            ExprKind::UnaryOperator => {
                let op = ast.exprs.unary_op(e);
                let _ = write!(out, "un({op:?} ");
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push(')');
            }
            ExprKind::ParenExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups => {
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr => {
                out.push_str("cast<");
                self.write_canonical_type(n.ty(), out);
                out.push_str(">(");
                self.write_expr_depth(ast.exprs.operand(e), depth + 1, out);
                out.push(')');
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                let _ = write!(out, "unres_ctor(list={},", n.aux() & 1);
                self.write_canonical_type(ast.exprs.unresolved_construct_type(e), out);
                out.push('(');
                self.write_expr_list(ListId::new(n.a()), depth, out);
                out.push_str("))");
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                let _ = write!(out, "{:?}(", n.kind());
                self.write_canonical_type(n.ty(), out);
                out.push(',');
                self.write_entity(ast.exprs.constructor(e), out);
                out.push('(');
                self.write_expr_list(ListId::new(n.b()), depth, out);
                out.push_str("))");
            }
            ExprKind::InitListExpr
            | ExprKind::ParenListExpr
            | ExprKind::BinaryConditionalOperator => {
                let _ = write!(out, "{:?}(", n.kind());
                self.write_expr_list(ListId::new(n.a()), depth, out);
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
            ExprKind::ArrayTypeTraitExpr => {
                let _ = write!(out, "array_trait(aux={},", n.aux());
                self.write_canonical_type(ast.exprs.array_trait_type(e), out);
                if let Some(dim) = ast.exprs.array_trait(e).dim {
                    out.push(',');
                    self.write_expr_depth(dim, depth + 1, out);
                }
                out.push(')');
            }
            ExprKind::ExpressionTraitExpr => {
                let _ = write!(out, "expr_trait(aux={},", n.aux());
                self.write_expr_depth(ast.exprs.expression_trait_operand(e), depth + 1, out);
                out.push(')');
            }
            ExprKind::CXXNoexceptExpr => {
                out.push_str("noexcept_expr(");
                self.write_expr_depth(ast.exprs.noexcept_operand(e), depth + 1, out);
                out.push(')');
            }
            ExprKind::SizeOfPackExpr => {
                out.push_str("sizeof...(");
                if let Some(d) = DeclId::from_raw(n.a()) {
                    self.write_entity(d, out);
                }
                out.push(')');
            }
            ExprKind::CXXTypeidExpr => {
                out.push_str("typeid(");
                match ast.exprs.typeid_operand(e) {
                    TypeidOperand::Type(t) => self.write_canonical_type(t, out),
                    TypeidOperand::Expr(ex) => self.write_expr_depth(ex, depth + 1, out),
                }
                out.push(')');
            }
            ExprKind::CXXThisExpr => {
                let _ = write!(out, "this(imp={})", ast.exprs.this_is_implicit(e));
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
                } else if let Some(cv) = ast.exprs.literal_const(e) {
                    out.push_str("int_const(");
                    self.write_value(n.ty(), cv, out);
                    out.push(':');
                    self.write_canonical_type(n.ty(), out);
                    out.push(')');
                } else {
                    let _ = write!(out, "<{}:IntegerLiteral>", self.side.gap_tag());
                }
            }
            ExprKind::FloatingLiteral => {
                if let Some(cv) = ast.exprs.literal_const(e) {
                    out.push_str("float(");
                    self.write_value(n.ty(), cv, out);
                    out.push(':');
                    self.write_canonical_type(n.ty(), out);
                    out.push(')');
                } else {
                    let _ = write!(out, "<{}:FloatingLiteral>", self.side.gap_tag());
                }
            }
            ExprKind::CharacterLiteral => {
                let _ = write!(out, "char({},{}:", n.aux(), n.a());
                self.write_canonical_type(n.ty(), out);
                out.push(')');
            }
            ExprKind::StringLiteral => {
                if let Some(sid) = kiln_ast::ids::StringLitId::try_new(n.a()) {
                    let _ = write!(out, "str({:?}:", ast.strings.get(sid));
                    self.write_canonical_type(n.ty(), out);
                    out.push(')');
                } else {
                    let _ = write!(out, "<{}:StringLiteral>", self.side.gap_tag());
                }
            }
            ExprKind::CXXBoolLiteralExpr => {
                let _ = write!(out, "bool({})", ast.exprs.bool_value(e));
            }
            ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::GNUNullExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::CXXScalarValueInitExpr => {
                let _ = write!(out, "{:?}(", n.kind());
                self.write_canonical_type(n.ty(), out);
                out.push(')');
            }
            ExprKind::CXXPseudoDestructorExpr => {
                let (obj, is_arrow, dty) = ast.exprs.pseudo_destructor(e);
                let qual = ast.exprs.pseudo_destructor_qualified(e);
                let _ = write!(out, "PSEUDO_DTOR(arrow={is_arrow},qual={qual},obj=");
                self.write_expr_depth(obj, depth + 1, out);
                out.push_str(",ty=");
                self.write_canonical_type(dty, out);
                out.push(')');
            }
            // No silent fallback: any unhandled ExprKind emits a side-distinct
            // gap marker so it ALWAYS surfaces as an oracle finding!
            other => {
                let _ = write!(out, "<{}:{other:?}>", self.side.gap_tag());
            }
        }
    }

    /// Renders a declaration's full Tier-1 signature (kind, name, owner unless
    /// explicitly moved, and kind-specific signature) into a deterministic
    /// string for direct `P` vs `P'` comparison.
    fn render_decl_signature(&self, d: DeclId, is_explicit_move: bool) -> String {
        let ast = self.ast();
        let node = ast.decls.get(d);
        let kind = node.kind();
        let mut out = String::new();

        // 1. Kind + portable declaration name + effective extern "C" linkage.
        let _ = write!(out, "kind={kind:?} name=");
        self.write_decl_own_name(d, &mut out);
        if kind != DeclKind::LinkageSpec && ast.in_extern_c_context(d) {
            out.push_str(" extern_c=true");
        }

        // 2. Owner coherence (skipped only for explicit moves).
        if is_explicit_move {
            out.push_str(" owner=<explicit-move>");
        } else {
            out.push_str(" owner=");
            match semantic_owner(ast, self.owners, d) {
                Some(owner) => self.write_entity(owner, &mut out),
                None => out.push_str("ROOT"),
            }
        }

        // 3. Kind-specific Tier-1 signature (Stage-0 review M2: full Tier-1 bits).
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
                    self.write_exc_spec(d, ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
                if let Some(fd) = ast.decls.function(d) {
                    let sp = fd.spec;
                    let _ = write!(
                        out,
                        " spec(static={},inline={},virtual={},pure={},deleted={},defaulted={:?},constexpr={:?},explicit={})",
                        sp.storage() == kiln_ast::decl::FnStorage::Static,
                        sp.is_inline(),
                        sp.is_virtual(),
                        sp.is_pure(),
                        sp.is_deleted(),
                        sp.defaulted(),
                        sp.constexpr_kind(),
                        sp.is_explicit(),
                    );
                }
                let tags = oracle_abi_tags(ast, d);
                if !tags.is_empty() {
                    let _ = write!(out, " abi_tag=[{}]", tags.join(","));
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
                let tags = oracle_abi_tags(ast, d);
                if !tags.is_empty() {
                    let _ = write!(out, " abi_tag=[{}]", tags.join(","));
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
            DeclKind::Var => {
                out.push_str(" ty=");
                if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
                }
                if let Some(vd) = ast.decls.var(d) {
                    let _ = write!(
                        out,
                        " var_spec(static={},tls={:?},constexpr={},constinit={},inline={})",
                        vd.spec.storage() == kiln_ast::decl::VarStorage::Static,
                        vd.spec.tls(),
                        vd.spec.is_constexpr(),
                        vd.spec.is_constinit(),
                        vd.spec.is_inline(),
                    );
                }
                let tags = oracle_abi_tags(ast, d);
                if !tags.is_empty() {
                    let _ = write!(out, " abi_tag=[{}]", tags.join(","));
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
            DeclKind::Field | DeclKind::Binding | DeclKind::EnumConstant => {
                out.push_str(" ty=");
                if let Some(ty) = node.ty() {
                    self.write_canonical_type(ty, &mut out);
                } else {
                    out.push_str("<no-ty>");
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
                let tags = oracle_abi_tags(ast, d);
                if !tags.is_empty() {
                    let _ = write!(out, " abi_tag=[{}]", tags.join(","));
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

    // Stage-0 review L4: print depth as well as index for substituted packs.
    fn write_template_param(&self, associated: DeclId, index: u32, out: &mut String) {
        let depth = self
            .ast()
            .template_info(associated)
            .map_or(0, |ti| self.ast().templates.param_list(ti.params).depth);
        let _ = write!(out, "TP_POS({depth},{index})");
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
    ast.spec_info(d).is_some_and(|(_, info)| {
        matches!(info.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
    }) && !ast
        .redecls_of(d)
        .any(|r| ast.spec_info(r).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization))
}

fn semantic_owner(ast: &Ast, owners: &BTreeMap<DeclId, DeclId>, d: DeclId) -> Option<DeclId> {
    let k = ast.decls.get(d).kind();
    if k == DeclKind::TranslationUnit {
        return None;
    }
    let mut ctx = if let Some(&owner) = owners.get(&d) {
        Some(owner)
    } else if let Some((TemplLinkKind::Pattern, idx)) = ast.templ_link(d).get()
        && let Some(info) = ast.templates.info(idx)
    {
        Some(info.decl)
    } else {
        ast.decls.get(d).ctx()
    };
    while let Some(c) = ctx {
        let cn = ast.decls.get(c);
        if cn.kind() == DeclKind::LinkageSpec {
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
/// `map`, checking rendered signature equality (with owner coherence) and
/// redeclaration-group entity coherence.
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
// Part 2: Round-4 H1 Probes (NOW PASSING under Stage 1!) + L2 Positive Control
//         + Round-4 H2 Probes (Stage-2 expected failures)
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
    let ins = format!("{moved}\n");
    let (tgt_s, tgt_e) = if paste_at >= e {
        let ts = paste_at - moved.len();
        (ts, ts + moved.len())
    } else {
        (paste_at, paste_at + moved.len())
    };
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
            paste_floor: None,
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

/// Stage 1 FIXED: Round-4 H1 probe (single-overload variant) + Stage-0 review L2
/// permanent positive control!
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
            assert_eq!(map.get(g), None, "Stage 1: rebound kept N::g(T) MUST NOT map");
            assert_eq!(
                map.unmapped_reason(g),
                Some(UnmappedReason::SignatureChanged),
                "Stage 1: rebound kept N::g(T) must report SignatureChanged"
            );
            let moves = BTreeSet::from([moved_t]);
            let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, map, &moves);
            assert!(findings.is_empty(), "Stage 1: oracle must have 0 findings, got: {findings:?}");

            // Permanent positive control (Stage-0 review L2): hand-inject the
            // bad (g, g') pair and confirm BOTH oracle and verify_invariants reject it!
            let g_prime = named(n_ast, DeclKind::Function, "g")[0];
            let mut poisoned = map.clone();
            assert!(poisoned.inject_mapped_for_test(g, g_prime));
            let bad_findings = check_decl_map_oracle(p_ast, n_ast, n_sm, &poisoned, &moves);
            assert!(
                bad_findings.iter().any(|f| f.p_decl == g && f.aspect == "signature"),
                "positive control: oracle MUST flag injected H1 pair, got: {bad_findings:?}"
            );
            assert!(
                poisoned.verify_invariants(p_ast, n_ast).is_err(),
                "positive control: verify_invariants MUST reject injected H1 pair"
            );
        },
    );
}

/// Stage 1 FIXED: Round-4 H1 probe (two-overload collapse variant) + L2 control!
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

            assert_eq!(map.get(g0), None, "Stage 1: rebound N::g(T) MUST NOT map");
            assert_eq!(
                map.unmapped_reason(g0),
                Some(UnmappedReason::SignatureChanged),
                "Stage 1: rebound N::g(T) must report SignatureChanged"
            );
            assert!(map.get(g1).is_some(), "Stage 1: unaffected N::g(::T) must still map");

            let moves = BTreeSet::from([moved_t]);
            let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, map, &moves);
            assert!(findings.is_empty(), "Stage 1: oracle must have 0 findings, got: {findings:?}");

            // Permanent positive control (L2): inject bad (g0, g0') into the map.
            let n_gs = named(n_ast, DeclKind::Function, "g");
            let g0_prime = n_gs[0];
            let mut poisoned = map.clone();
            assert!(poisoned.inject_mapped_for_test(g0, g0_prime));
            let bad_findings = check_decl_map_oracle(p_ast, n_ast, n_sm, &poisoned, &moves);
            assert!(
                bad_findings.iter().any(|f| f.p_decl == g0 && f.aspect == "signature")
                    && bad_findings.iter().any(|f| f.aspect == "entity-collapse"),
                "positive control: oracle MUST flag both signature & entity-collapse, got: {bad_findings:?}"
            );
            assert!(
                poisoned.verify_invariants(p_ast, n_ast).is_err(),
                "positive control: verify_invariants MUST reject injected collapse"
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
            paste_floor: None,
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
    assert!(
        matches!(res, Err(ExactPathError::InputDrift { .. })),
        "Stage 2 (D1/D2): shadowing header on disk must be refused with InputDrift, got {res:?}"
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
    assert!(
        matches!(res, Err(ExactPathError::InputDrift { .. })),
        "Stage 2 (D1/D2): shadowing header via overlay must be refused with InputDrift, got {res:?}"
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
    assert!(
        matches!(res, Err(ExactPathError::InputDrift { .. })),
        "Stage 2 (D1): __has_include miss->hit must be refused with InputDrift, got {res:?}"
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
    assert!(
        matches!(res, Err(ExactPathError::InputDrift { .. })),
        "Stage 2 (D1/D3): __has_include hit->miss must be refused with InputDrift, got {res:?}"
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
    assert!(
        matches!(res, Err(ExactPathError::InputDrift { .. })),
        "Stage 2 (D1/D3): __has_embed miss->hit must be refused with InputDrift, got {res:?}"
    );
}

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
            paste_floor: None,
        };
        let out =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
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
                    "[{label}] oracle must have 0 findings on valid move, got {}:\n{}",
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

#[test]
fn attack_b_oracle_quiet_on_existing_valid_moves() {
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
                            "[lookup-6x2:{name}:start={at_start}] oracle findings:\n{}",
                            findings.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
                        );
                    },
                )
                .unwrap();
                assert_eq!(out.report.errors, 0);
            }
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ===========================================================================
// Part 4: Attack List (c) + Review L1 — Hand-swapping pairs in a built DeclMap
// ===========================================================================

/// Stage 1 FLIPPED + Stage-0 review L1:
/// 1. Distinct kind/name swap (`S` <-> `N::f(int)`): BOTH oracle and `verify_invariants` reject!
/// 2. Same kind/name/owner overload swap (`N::f(int)` <-> `N::f(double)`): BOTH reject!
/// 3. Owner-only swap (`N::f(int)` <-> `M::f(int)`): BOTH oracle and `verify_invariants` reject!
/// 4. Identical redeclaration swap (`void r(); void r();`): `verify_invariants_with_sources`
///    rejects the `I-anchor` extent/order violation!
#[test]
fn attack_c_hand_swap_detected_by_oracle_and_verify_invariants() {
    let dir = Scratch::new("hand-swap");
    let code = concat!(
        "namespace N {\n",
        "struct S {};\n",
        "void f(int);\n",
        "void f(double);\n",
        "void r();\n",
        "void r();\n",
        "}\n",
        "namespace M {\n",
        "void f(int);\n",
        "}\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let at = u32_of(code.find("namespace M {").unwrap());
        let rep = TextReplacement::insert(at, "// touch\n");
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit { path: main.clone(), replacements: vec![rep.clone()] }],
            moves: vec![],
            paste_floor: None,
        };
        let resolved_edits = vec![kiln_ast::exact_map::ResolvedFileEdit {
            file: kiln_ast::exact_map::file_identity_of_path(&main),
            replacements: vec![rep],
        }];
        let out =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                let empty_moves = BTreeSet::new();

                // Baseline: valid map passes verify_invariants, verify_invariants_with_sources, & oracle.
                u.decl_map.verify_invariants(p_ast, n_ast).expect("baseline invariants");
                u.decl_map
                    .verify_invariants_with_sources(p_ast, p_sm, n_ast, n_sm, &resolved_edits, &[])
                    .expect("baseline source invariants");
                assert!(
                    check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &empty_moves).is_empty()
                );

                let n_ns = find_ns_openings(p_ast, "N")[0];
                let m_ns = find_ns_openings(p_ast, "M")[0];
                let s_decl = named(p_ast, DeclKind::CXXRecord, "S")[0];
                let fs = named(p_ast, DeclKind::Function, "f");
                let ns_funcs: Vec<DeclId> =
                    fs.iter().copied().filter(|&d| p_ast.enclosing_namespace(d) == n_ns).collect();
                let m_f =
                    fs.iter().copied().find(|&d| p_ast.enclosing_namespace(d) == m_ns).unwrap();
                assert_eq!(ns_funcs.len(), 2);
                let (f_int, f_dbl) = (ns_funcs[0], ns_funcs[1]);
                let rs = named(p_ast, DeclKind::Function, "r");
                assert_eq!(rs.len(), 2);

                // Swap 1: different kind & name (struct S <-> N::f(int)).
                let mut swap_kind = u.decl_map.clone();
                assert!(swap_kind.swap_mapped_for_test(s_decl, f_int));
                let kind_findings =
                    check_decl_map_oracle(p_ast, n_ast, n_sm, &swap_kind, &empty_moves);
                assert!(
                    kind_findings.iter().any(|f| f.p_decl == s_decl)
                        && kind_findings.iter().any(|f| f.p_decl == f_int)
                );
                assert!(
                    swap_kind.verify_invariants(p_ast, n_ast).is_err(),
                    "Stage 1: verify_invariants MUST reject kind/name swap"
                );

                // Swap 2: same kind, same name, same owner overloads (N::f(int) <-> N::f(double)).
                let mut swap_ov = u.decl_map.clone();
                assert!(swap_ov.swap_mapped_for_test(f_int, f_dbl));
                let ov_findings = check_decl_map_oracle(p_ast, n_ast, n_sm, &swap_ov, &empty_moves);
                assert!(
                    ov_findings.iter().any(|f| f.p_decl == f_int && f.aspect == "signature")
                        && ov_findings.iter().any(|f| f.p_decl == f_dbl && f.aspect == "signature")
                );
                assert!(
                    swap_ov.verify_invariants(p_ast, n_ast).is_err(),
                    "Stage 1: verify_invariants MUST reject same-name overload swap"
                );

                // Swap 3 (Review L1): owner-only swap (N::f(int) <-> M::f(int)).
                let mut swap_owner = u.decl_map.clone();
                assert!(swap_owner.swap_mapped_for_test(f_int, m_f));
                let owner_findings =
                    check_decl_map_oracle(p_ast, n_ast, n_sm, &swap_owner, &empty_moves);
                assert!(
                    owner_findings.iter().any(|f| f.p_decl == f_int)
                        && owner_findings.iter().any(|f| f.p_decl == m_f),
                    "oracle MUST flag owner-only swap, got: {owner_findings:?}"
                );
                assert!(
                    swap_owner.verify_invariants(p_ast, n_ast).is_err(),
                    "Stage 1: verify_invariants MUST reject owner-only swap"
                );

                // Swap 4 (Review L1): identical redeclaration swap (void r(); void r();).
                // Signatures & owners are identical, so verify_invariants_with_sources
                // MUST catch the I-anchor shifted-extent / source-order violation!
                let mut swap_redecl = u.decl_map.clone();
                assert!(swap_redecl.swap_mapped_for_test(rs[0], rs[1]));
                assert!(
                    swap_redecl
                        .verify_invariants_with_sources(
                            p_ast,
                            p_sm,
                            n_ast,
                            n_sm,
                            &resolved_edits,
                            &[]
                        )
                        .is_err(),
                    "Stage 1: verify_invariants_with_sources MUST reject swapped identical redecls"
                );
            })
            .unwrap();
        assert_eq!(out.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ===========================================================================
// Part 5: Expanded Deterministic Move Generator (Stage 1: ZERO oracle findings
//         + M3 completeness + M4 expanded families + L3 pinned counts)
// ===========================================================================

struct GenUnit {
    name: &'static str,
    code: &'static str,
    src_namespaces: &'static [&'static str],
    dst_namespaces: &'static [&'static str],
    /// Declarations that are known unrelated controls and MUST stay mapped
    /// whenever `P'` compiles cleanly (Stage-0 review M3: no over-refusal).
    must_stay_mapped: &'static [&'static str],
}

fn generated_units() -> Vec<GenUnit> {
    vec![
        // 1. Overload sets + same-named types in nested & sibling namespaces.
        GenUnit {
            name: "overloads_and_nested_types",
            code: r"struct T {};
struct Z {};
int anchor_var = 1;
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
            must_stay_mapped: &["anchor_var", "m_first", "m_last"],
        },
        // 2. Transitive type alias chain + return & var types + sizeof + enum underlying.
        GenUnit {
            name: "aliases_vars_sizeof_enum",
            code: r"struct T { char b[1]; };
int keep_ctrl = 0;
namespace A {
struct T { char b[8]; };
using U = T;
typedef U V;
using IntA = int;
U ret_u();
void take_v(V);
U var_u;
char arr[sizeof(T)];
enum E : IntA { E0 = 1 };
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
            must_stay_mapped: &["keep_ctrl", "b_first", "b_last"],
        },
        // 3. Reverse move (`::T` into `N`) + nested destination namespace.
        GenUnit {
            name: "reverse_move_and_nested_dst",
            code: r"namespace GlobalSrc {
struct T {};
void pure_fn(int);
}
namespace Outer {
namespace Dst {
int d1 = 1;
}
namespace Dst {
int d2 = 2;
}
}
namespace Target {
struct U {};
void use_u(U);
}
namespace Target {
int t_end = 0;
}
",
            src_namespaces: &["GlobalSrc"],
            dst_namespaces: &["Dst", "Target"],
            must_stay_mapped: &["d1", "d2", "t_end"],
        },
        // 4. Using-declarations, namespace alias, inline namespace, using-directives,
        //    identical redeclarations, and decltype overload.
        GenUnit {
            name: "usings_alias_inline_decltype_redecls",
            code: r"namespace Lib {
inline namespace V1 {
struct Item {};
void helper(int);
void helper(double);
}
}
namespace LibA = Lib;
namespace Src {
using namespace Lib;
struct Item {};
using LibA::helper;
void consume(Item);
void dup();
void dup();
int pick(int);
decltype(pick(0)) res_val = 0;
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
            must_stay_mapped: &["d_first", "d_last"],
        },
        // 5. Templates, NTTP, concept rebind, trailing requires, specializations,
        //    deduction guides, and friends.
        GenUnit {
            name: "templates_concepts_specs_guides_friends",
            code: r"template<class X> concept C = sizeof(X) > 0;
namespace A {
template<class X> concept C = sizeof(X) >= 1;
struct P {};
template<C T> void cf(T);
template<class T> void tr(T) requires C<T>;
template<int N> struct Box { int v = N; };
template<> struct Box<0> { int v = 0; };
template<class T> struct Wrap { T x; Wrap(T); };
Wrap(int) -> Wrap<int>;
struct Host { friend void fr(P); };
}
namespace B {
int b1 = 1;
}
namespace B {
int b2 = 2;
}
",
            src_namespaces: &["A"],
            dst_namespaces: &["B"],
            must_stay_mapped: &["b1", "b2"],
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

/// Stage 1 FLIPPED generator sweep across all 5 expanded unit families × both
/// extreme placements (plus multi-decl moves!), asserting:
/// - **0 oracle findings** on EVERY valid `P'` move!
/// - **Full Invariant I** (`verify_invariants`) passes on EVERY move!
/// - **M3 completeness:** unrelated control declarations ALWAYS stay mapped,
///   and non-rebinding moves keep EVERY unedited user declaration mapped!
/// - **L3 pinned counts:** exact number of valid `P'` moves exercised.
#[test]
fn generator_single_decl_moves_both_extreme_placements() {
    let units = generated_units();
    let mut moves_attempted = 0usize;
    let mut valid_p_prime_moves = 0usize;
    let mut total_signature_changed = 0usize;
    let mut total_oracle_findings = 0usize;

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

            let ctrl_ids: Vec<(&str, DeclId)> = unit
                .must_stay_mapped
                .iter()
                .map(|&name| (name, named(p_ast, DeclKind::Var, name)[0]))
                .collect();

            for &src_ns in unit.src_namespaces {
                let members = direct_movable_members(p_ast, p_sm, src_ns);
                assert!(!members.is_empty(), "[{}] no movable members in {src_ns}", unit.name);

                for &dst_ns in unit.dst_namespaces {
                    let dst_openings = find_ns_openings(p_ast, dst_ns);
                    assert!(dst_openings.len() >= 2);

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
                            let out = match run_exact_path(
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
                                    let findings = check_decl_map_oracle(
                                        p_ast,
                                        n_ast,
                                        n_sm,
                                        u.decl_map,
                                        &moves,
                                    );
                                    let sig_ch = u
                                        .decl_map
                                        .unmapped()
                                        .values()
                                        .filter(|&&r| r == UnmappedReason::SignatureChanged)
                                        .count();
                                    // M3 completeness: unrelated controls must stay mapped.
                                    let missing_ctrls: Vec<&str> = ctrl_ids
                                        .iter()
                                        .filter(|&&(_, cid)| {
                                            cid != decl && u.decl_map.get(cid).is_none()
                                        })
                                        .map(|&(n, _)| n)
                                        .collect();
                                    (findings, sig_ch, missing_ctrls)
                                },
                            ) {
                                Ok(o) => o,
                                // Ill-formed P' moves are refused with InvalidMove (MED-2b).
                                Err(ExactPathError::InvalidMove { .. }) => continue,
                                Err(e) => panic!("[{move_label}] run_exact_path: {e}"),
                            };

                            if out.report.errors > 0 {
                                continue;
                            }
                            valid_p_prime_moves += 1;
                            let (findings, sig_ch, missing_ctrls) = out.report.value.unwrap();
                            total_signature_changed += sig_ch;
                            total_oracle_findings += findings.len();
                            assert!(
                                findings.is_empty(),
                                "[{move_label}] Stage 1: MUST have 0 oracle findings, got {}:\n{}",
                                findings.len(),
                                findings
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            );
                            assert!(
                                missing_ctrls.is_empty(),
                                "[{move_label}] M3 completeness: control decls unexpectedly unmapped: {missing_ctrls:?}"
                            );
                        }
                    }

                    // Multi-decl move (M4): move first 2 non-conflicting members together.
                    if members.len() >= 2 {
                        for at_start in [true, false] {
                            moves_attempted += 1;
                            let pair = &members[..2];
                            let paste_at =
                                paste_offset_for_dst(p_ast, p_sm, &dst_openings, at_start);
                            let edit = build_multi_move_edit(p_ast, p_sm, &main, pair, paste_at);
                            let out = match run_exact_path(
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
                                    let moves: BTreeSet<DeclId> = pair.iter().copied().collect();
                                    check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves)
                                },
                            ) {
                                Ok(o) => o,
                                Err(ExactPathError::InvalidMove { .. }) => continue,
                                Err(e) => panic!("[multi:{}:{src_ns}->{dst_ns}] {e}", unit.name),
                            };
                            if out.report.errors == 0 {
                                valid_p_prime_moves += 1;
                                let findings = out.report.value.unwrap();
                                assert!(
                                    findings.is_empty(),
                                    "[multi:{}:{src_ns}->{dst_ns}] oracle findings: {findings:?}",
                                    unit.name
                                );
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
        "Stage-1 generator summary: attempted={moves_attempted}, valid_p_prime={valid_p_prime_moves}, \
         total_signature_changed={total_signature_changed}, total_oracle_findings={total_oracle_findings}"
    );
    assert_eq!(
        total_oracle_findings, 0,
        "Stage 1: ZERO oracle findings across all generated moves"
    );
    // Review L3: pin exact attempted, valid P', and SignatureChanged counts
    // so silent skips or regressions in any generator family fail immediately.
    assert_eq!(
        moves_attempted, 90,
        "expected exact attempted move count across all generator families"
    );
    assert_eq!(
        valid_p_prime_moves, 52,
        "expected exact valid P' move count across all generator families"
    );
    assert_eq!(
        total_signature_changed, 32,
        "expected exact SignatureChanged rebinding count across all generator families"
    );
}

struct RequalifiedName {
    /// Byte offset of the old name in the rewritten, pasted declaration.
    at: u32,
    original: WrittenRefId,
}

fn qualify_generated_paste(
    fe: &FrontEnd<'_, '_>,
    cf: &NsCounterfactual<'_>,
    edit: &mut ExactPathEdit,
    replace: bool,
) -> Vec<RequalifiedName> {
    let ast = fe.ast;
    let pasted = &mut edit.moves[0];
    let decl = pasted.decl;
    let old = ast.decl_extents.decl_file_range(decl, fe.sm).unwrap();
    let paste = &mut edit.file_edits[0].replacements[1];
    let locations = [(decl, fe.sm.loc(old.file, paste.start))];
    let Some(pp) = fe.pp.record() else { unreachable!("record requested") };
    let Ok(session) = RequalSession::with_placements(ast, fe.sm, pp, cf, &locations) else {
        return Vec::new();
    };
    let mut prefixes = BTreeMap::new();
    for (id, r) in ast.written_refs.iter() {
        let Some((file, at)) = fe.sm.offset_of(r.range.lo) else { continue };
        if file != old.file || !(old.start..old.end).contains(&at) {
            continue;
        }
        let Some(entity) = r.entity else { continue };
        let Some(scope) = ast.decls.get(entity).ctx() else { continue };
        let scope = ast.redecl_context(scope);
        if !matches!(ast.decls.get(scope).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            continue;
        }
        let target = cf
            .add
            .iter()
            .find_map(|&(ns, added)| (ast.first(added) == ast.first(entity)).then_some(ns))
            .unwrap_or(NsRef::Real(scope));
        let (start, proposal) = if replace {
            // Only rewrite terminal expressions here. The replacement already
            // covers the namespace component's own written row.
            if r.role != RefRole::Expr {
                continue;
            }
            let QualLink::Entry(prefix) = r.qualifier.link() else { continue };
            let prefix = ast.written_refs.get(prefix);
            assert_eq!(prefix.qualifier.link(), QualLink::None);
            let Some((_, start)) = fe.sm.offset_of(prefix.range.lo) else { continue };
            (start, respell_admissible(&session, id, 1, target, true))
        } else {
            (at, requal_admissible(&session, id, target, true))
        };
        let Ok(path) = proposal else { continue };
        let mut qualifier = "::".to_owned();
        for component in path {
            write!(qualifier, "{}::", ast.symbols().as_str(component)).unwrap();
        }
        let (end, chosen, _) = prefixes
            .entry(start - old.start)
            .or_insert_with(|| (at - old.start, qualifier.clone(), id));
        assert_eq!(
            (*end, &*chosen),
            (at - old.start, &qualifier),
            "one spelling at a written token"
        );
    }
    let mut written = Vec::new();
    let source = old.text(fe.sm).unwrap();
    let mut rewritten = "\n".to_owned();
    let mut copied = 0;
    for (start, (end, qualifier, original)) in prefixes {
        rewritten.push_str(&source[copied..start as usize]);
        rewritten.push_str(&qualifier);
        copied = end as usize;
        written.push(RequalifiedName {
            at: pasted.target_start + u32_of(rewritten.len() - 1),
            original,
        });
    }
    rewritten.push_str(&source[copied..]);
    pasted.target_end = pasted.target_start + u32_of(rewritten.len() - 1);
    rewritten.push('\n');
    paste.text = rewritten;
    written
}

/// Use the parser's recorded routes as the independent candidate-set oracle.
/// Entity identity matters here even for candidates that overload resolution
/// never selects.
fn recorded_candidates(ast: &Ast, id: WrittenRefId) -> Option<BTreeSet<DeclId>> {
    let refs = &ast.written_refs;
    (refs.route_state(id) == RouteState::Complete)
        .then(|| refs.routes(id).iter().map(|r| ast.first(ast.strip_shadow(r.found))).collect())
}

/// Independent direct-call callee check for the WP-5199 / WP-5202
/// `[over.match.best]` subset rule (`spec/ast.md` §4.3.1): returns the
/// canonical selected candidate set ONLY when `id` is a non-dependent,
/// resolved `RefRole::Expr` whose `DeclRefExpr` is directly the callee of a
/// non-UDL `CallExpr` (peeling only `ParenExpr` and
/// `ImplicitCastExpr(FunctionToPointerDecay)`) and has at least one recorded
/// selected route.
fn direct_call_selected_candidates(ast: &Ast, id: WrittenRefId) -> Option<BTreeSet<DeclId>> {
    let refs = &ast.written_refs;
    let row = refs.get(id);
    if row.role != RefRole::Expr
        || row.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) != 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        || refs.route_state(id) != RouteState::Complete
    {
        return None;
    }
    let loc = row.range.lo;
    if !loc.is_valid() {
        return None;
    }
    let exprs = &ast.exprs;
    let mut is_callee = vec![false; exprs.len() + 1];
    for idx in 1..=exprs.len() {
        let Ok(raw) = u32::try_from(idx) else { break };
        let call = ExprId::new(raw);
        if exprs.get(call).kind() != ExprKind::CallExpr || ast.is_udl_call(call) {
            continue;
        }
        let mut cur = exprs.callee(call);
        for _ in 0..64 {
            match exprs.get(cur).kind() {
                ExprKind::ParenExpr => cur = exprs.operand(cur),
                ExprKind::ImplicitCastExpr
                    if exprs.cast_kind(cur) == CastKind::FunctionToPointerDecay =>
                {
                    cur = exprs.operand(cur);
                }
                ExprKind::DeclRefExpr => {
                    if let Some(slot) = is_callee.get_mut(cur.index() as usize) {
                        *slot = true;
                    }
                    break;
                }
                _ => break,
            }
        }
    }
    let mut saw_decl_ref = false;
    for (idx, &callee) in is_callee.iter().enumerate().skip(1) {
        let Ok(raw) = u32::try_from(idx) else { break };
        let e = ExprId::new(raw);
        let node = exprs.get(e);
        if node.kind() != ExprKind::DeclRefExpr || node.loc() != loc {
            continue;
        }
        if !callee {
            return None;
        }
        saw_decl_ref = true;
    }
    if !saw_decl_ref {
        return None;
    }
    let selected: BTreeSet<_> = refs
        .routes(id)
        .iter()
        .filter(|r| refs.route_selected(id, r))
        .map(|r| ast.first(ast.strip_shadow(r.found)))
        .collect();
    (!selected.is_empty()).then_some(selected)
}

fn compare_requalified_view(
    p_ast: &Ast,
    edited: &ExactPathUnit<'_, '_>,
    qualifiers: &[RequalifiedName],
    cf: &NsCounterfactual<'_>,
    paste: &MovedDecl,
) -> usize {
    let after = edited.front_end;
    let map = edited.decl_map;
    let file = after.main_file.unwrap();
    map.verify_invariants(p_ast, after.ast).unwrap();
    let pre_image = |d| {
        map.pre_image(d).or_else(|| {
            // A constraint spelling can change the declaration-map verdict
            // even when the qualifier's written binding stays the same.
            // The harness itself knows which declaration was pasted, by the
            // exact byte extent, its kind, and its name.
            let old = p_ast.decls.get(paste.decl);
            let new = after.ast.decls.get(d);
            (old.kind() == new.kind()
                && decl_ident(p_ast, paste.decl) == decl_ident(after.ast, d)
                && after.ast.decl_extents.decl_file_range(d, after.sm).is_ok_and(|r| {
                    r.file == file && r.start == paste.target_start && r.end == paste.target_end
                }))
            .then_some(paste.decl)
        })
    };
    for q in qualifiers {
        let original = p_ast.written_refs.get(q.original);
        let (new_ref, actual) = after
            .ast
            .written_refs
            .iter()
            .find(|(_, r)| {
                r.role == original.role && after.sm.offset_of(r.range.lo) == Some((file, q.at))
            })
            .unwrap_or_else(|| panic!("no rewritten row at {}", q.at));
        assert_eq!(
            actual.entity.and_then(|e| pre_image(after.ast.first(e))).map(|d| p_ast.first(d)),
            original.entity.map(|d| p_ast.first(d)),
            "qualifying a name at {} changed what it denotes",
            q.at
        );
        if let Some(expected) = recorded_candidates(p_ast, q.original) {
            let actual: BTreeSet<_> = recorded_candidates(after.ast, new_ref)
                .expect("the rewritten namespace-qualified name has complete routes")
                .into_iter()
                .map(|d| p_ast.first(pre_image(d).expect("candidate has a pre-image")))
                .collect();
            if let Some(selected) = direct_call_selected_candidates(p_ast, q.original) {
                // WP-5199 / WP-5202 (`[over.match.best]`, `spec/ast.md` §4.3.1):
                // a non-dependent direct call callee with unchanged arguments
                // certifies when `selected ⊆ actual ⊆ expected`.
                assert!(
                    selected.is_subset(&actual) && actual.is_subset(&expected),
                    "qualifying a direct call at {} broke selected ⊆ actual ⊆ expected \
                     (selected={selected:?}, actual={actual:?}, expected={expected:?})",
                    q.at
                );
            } else {
                assert_eq!(
                    actual, expected,
                    "qualifying a name at {} changed the recorded candidate set",
                    q.at
                );
            }
        }
    }
    let namespaces: BTreeSet<_> = p_ast
        .decls
        .ids()
        .filter(|&d| {
            matches!(p_ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
        })
        .map(|d| p_ast.first(d))
        .collect();
    let names: BTreeSet<_> = p_ast
        .decls
        .ids()
        .filter(|&d| {
            p_ast.decls.get(d).ctx().is_some_and(|c| {
                matches!(
                    p_ast.decls.get(p_ast.redecl_context(c)).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                )
            })
        })
        .filter_map(|d| p_ast.decls.get(d).name().as_ident())
        .collect();
    let mut answered = 0;
    let mut found = false;
    for old in namespaces {
        let new = map.get(old).expect("retained namespace maps");
        for &symbol in &names {
            let key = DeclName::ident(symbol);
            let Ok(before) = lookup_in_namespace(p_ast, NsRef::Real(old), key, cf) else {
                continue;
            };
            let expected: BTreeSet<_> = before.decls().map(|d| p_ast.first(d)).collect();
            let key = DeclName::ident(after.ast.symbols().intern(p_ast.symbols().as_str(symbol)));
            let actual =
                lookup_in_namespace(after.ast, NsRef::Real(new), key, &NsCounterfactual::NONE)
                    .unwrap();
            let actual: BTreeSet<_> = actual
                .decls()
                .map(|d| {
                    p_ast.first(pre_image(d).unwrap_or_else(|| {
                        panic!(
                            "lookup of {} in {} found unmapped {} ({:?}), expected {expected:?}",
                            p_ast.symbols().as_str(symbol),
                            qualified_name(p_ast, old),
                            qualified_name(after.ast, d),
                            after.ast.decls.get(d).kind()
                        )
                    }))
                })
                .collect();
            assert_eq!(actual, expected, "namespace lookup after requalified paste");
            found |= !expected.is_empty();
            answered += 1;
        }
    }
    assert!(found, "each requalified paste must exercise a nonempty lookup");
    answered
}

fn requalification_units() -> [(GenUnit, bool); 2] {
    [
        // Replacing Provider with Provider::Winner keeps the selected
        // overload while dropping Provider's own pick(int) candidate:
        // WP-5202 certifies the non-dependent direct call `Provider::pick(1L)`
        // (`selected ⊆ actual ⊆ expected`), whereas the non-callee
        // `&Provider::pick` must stay refused (`actual == expected`).
        (
            GenUnit {
                name: "overload_loser",
                code: r"namespace Provider {
inline namespace Winner { int pick(long); int marker(); }
int pick(int);
}
namespace Src {
int moved() {
  int (*fp)(long) = &Provider::pick;
  return fp(1L) + Provider::pick(1L) + Provider::marker();
}
}
namespace Dst { int first; }
namespace Dst { int last; }
",
                src_namespaces: &["Src"],
                dst_namespaces: &["Dst"],
                must_stay_mapped: &[],
            },
            true,
        ),
        // The call's enclosing declaration is the function pattern, while
        // the physical cut moves the template. The later overload is visible
        // at both paste sites but not at the written call.
        (
            GenUnit {
                name: "template_cut",
                code: r"namespace Lib { int pick(long); int marker(); }
using namespace Lib;
namespace Src { template<class T> int moved() { return pick(0) + marker(); } }
namespace Lib { int pick(int); }
namespace Dst { int first; }
namespace Dst { int last; }
",
                src_namespaces: &["Src"],
                dst_namespaces: &["Dst"],
                must_stay_mapped: &[],
            },
            false,
        ),
    ]
}

/// Reuse the same move families and exact paste builder. For a compiling
/// plain paste, apply the admitted rooted qualifiers in its moved extent.
/// Check the written bindings and every answered namespace-view query in P″.
#[test]
fn generator_requalified_pastes_preserve_the_namespace_view() {
    for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        check_requalified_generator(triple);
    }
}

fn check_requalified_generator(triple: &str) {
    let target = format!("--target={triple}");
    let mut opts = opts_with_extents();
    opts.written_refs = true;
    opts.pp_record = true;
    let mut checked = [0; 2];
    let mut bindings = 0;
    let mut lookups = 0;
    let cases = requalification_units()
        .into_iter()
        .chain(generated_units().into_iter().map(|unit| (unit, false)));
    for (unit, replace) in cases {
        let dir = Scratch::new(unit.name);
        let main = dir.write("gen.cpp", unit.code);
        let args =
            ["-fsyntax-only", "-std=c++20", &target, main.to_str().unwrap()].map(str::to_owned);
        let report = run_front_end("kiln++", &args, opts.clone(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let mut non_callee_pick = None;
            let mut callee_pick = None;
            if replace {
                let file = fe.main_file.unwrap();
                let call_offset = u32_of(unit.code.find("pick(1L)").unwrap());
                let (pick_call, _) = fe
                    .ast
                    .written_refs
                    .iter()
                    .find(|(_, r)| fe.sm.offset_of(r.range.lo) == Some((file, call_offset)))
                    .expect("the overloaded call has a written row");
                assert_eq!(
                    recorded_candidates(fe.ast, pick_call).as_ref().map(BTreeSet::len),
                    Some(2)
                );
                assert!(direct_call_selected_candidates(fe.ast, pick_call).is_some());
                callee_pick = Some(pick_call);

                let addr_offset =
                    u32_of(unit.code.find("&Provider::pick;").unwrap() + "&Provider::".len());
                let (pick_addr, _) = fe
                    .ast
                    .written_refs
                    .iter()
                    .find(|(_, r)| fe.sm.offset_of(r.range.lo) == Some((file, addr_offset)))
                    .expect("the non-callee overloaded ref has a written row");
                assert_eq!(
                    recorded_candidates(fe.ast, pick_addr).as_ref().map(BTreeSet::len),
                    Some(2)
                );
                assert!(direct_call_selected_candidates(fe.ast, pick_addr).is_none());
                non_callee_pick = Some(pick_addr);
            }
            for &source in unit.src_namespaces {
                for &destination in unit.dst_namespaces {
                    let openings = find_ns_openings(fe.ast, destination);
                    for decl in direct_movable_members(fe.ast, fe.sm, source) {
                        let target = NsRef::Real(openings[0]);
                        let origin = NsRef::Real(fe.ast.enclosing_namespace(decl));
                        let cf = NsCounterfactual {
                            add: &[(target, decl)],
                            remove: &[(origin, decl)],
                            ..NsCounterfactual::NONE
                        };
                        for (edge, at_start) in [true, false].into_iter().enumerate() {
                            let at = paste_offset_for_dst(fe.ast, fe.sm, &openings, at_start);
                            let plain = build_move_edit(fe.ast, fe.sm, &main, decl, at);
                            let mut qualified = plain.clone();
                            let qualifiers =
                                qualify_generated_paste(fe, &cf, &mut qualified, replace);
                            if let Some(pick_addr) = non_callee_pick {
                                assert!(
                                    !qualifiers.iter().any(|q| q.original == pick_addr),
                                    "non-callee &Provider::pick must not certify loser-dropping spelling"
                                );
                            }
                            if let Some(pick_call) = callee_pick {
                                assert!(
                                    qualifiers.iter().any(|q| q.original == pick_call),
                                    "direct call Provider::pick(1L) should certify under WP-5202"
                                );
                            }
                            if qualifiers.is_empty() {
                                continue;
                            }
                            let run = |edit| {
                                run_exact_path(
                                    fe.ast,
                                    fe.sm,
                                    &cfg,
                                    "kiln++",
                                    &args,
                                    opts.clone(),
                                    edit,
                                    |_| (),
                                )
                            };
                            match run(&plain) {
                                Ok(r) if r.report.errors == 0 => {}
                                Ok(_) | Err(ExactPathError::InvalidMove { .. }) => continue,
                                Err(e) => panic!("plain paste in {}: {e}", unit.name),
                            }
                            let after = run_exact_path(
                                fe.ast,
                                fe.sm,
                                &cfg,
                                "kiln++",
                                &args,
                                opts.clone(),
                                &qualified,
                                |after| {
                                    compare_requalified_view(
                                        fe.ast,
                                        after,
                                        &qualifiers,
                                        &cf,
                                        &qualified.moves[0],
                                    )
                                },
                            )
                            .unwrap_or_else(|e| panic!("qualified paste in {}: {e}", unit.name));
                            assert_eq!(after.report.errors, 0, "{:?}", after.report.first_error);
                            lookups += after.report.value.unwrap();
                            bindings += qualifiers.len();
                            checked[edge] += 1;
                        }
                    }
                }
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "[{}] {:?}", unit.name, report.first_error);
    }
    eprintln!(
        "Requalified generator for {triple} checked {checked:?} placements, {bindings} bindings and {lookups} lookups"
    );
    assert!(checked.into_iter().all(|count| count >= 8), "coverage at both paste edges");
    assert!(bindings >= 16 && bindings >= checked.iter().sum::<usize>());
    let minimum_lookups = match triple {
        "x86_64-unknown-linux-gnu" => 1_348,
        "aarch64-unknown-linux-gnu" => 6_330,
        _ => unreachable!("unmeasured target {triple}"),
    };
    assert!(lookups >= minimum_lookups, "lookup coverage for {triple}");
}

// ===========================================================================
// Part 6: Exhaustive Stage 1 Attack List (§6 Stage 1 + WP-4032 condition d
//         + Contract Item #8 order independence + M1 linear scaling)
// ===========================================================================

/// Runs a single-file text edit + optional moves, verifies `verify_invariants`,
/// `verify_invariants_with_sources`, and 0 independent oracle findings, and
/// hands `(p_ast, n_ast, map)` to `check`.
fn run_stage1_case(
    label: &str,
    code: &str,
    build_edit: impl Fn(&Ast, &SourceManager, &Path) -> ExactPathEdit + Send + Sync,
    check: impl Fn(&Ast, &Ast, &DeclMap) + Send + Sync,
) {
    let dir = Scratch::new(label);
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let edit = build_edit(p_ast, p_sm, &main);
        let moves_set: BTreeSet<DeclId> = edit.moves.iter().map(|m| m.decl).collect();
        let out =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
                u.decl_map
                    .verify_invariants(p_ast, n_ast)
                    .unwrap_or_else(|e| panic!("[{label}] verify_invariants: {e}"));
                let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves_set);
                assert!(
                    findings.is_empty(),
                    "[{label}] oracle must have 0 findings, got {}:\n{}",
                    findings.len(),
                    findings.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
                );
                check(p_ast, n_ast, u.decl_map);
            })
            .unwrap_or_else(|e| panic!("[{label}] run_exact_path: {e}"));
        assert_eq!(out.report.errors, 0, "[{label}] P' errors: {:?}", out.report.first_error);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
}

#[test]
fn stage1_attack_reverse_move_and_ns_mechanisms() {
    // 1. Reverse move: move `::T` into `N`, so kept `g(T)` in `N` rebinds from `::T` to `N::T`!
    //    Wait: `::T` moves INTO `N` (before `g(T)`), while `struct T` exists in an outer ns!
    {
        let code = "namespace Outer {\nstruct T {};\nnamespace N {\nvoid g(T);\n}\n}\nnamespace Src {\nstruct T {};\n}\n";
        run_stage1_case(
            "reverse-move-into-N",
            code,
            |p_ast, p_sm, main| {
                let src_ns = find_ns_openings(p_ast, "Src")[0];
                let src_t = named(p_ast, DeclKind::CXXRecord, "T")
                    .into_iter()
                    .find(|&d| p_ast.enclosing_namespace(d) == src_ns)
                    .unwrap();
                let n_openings = find_ns_openings(p_ast, "N");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &n_openings, true);
                build_move_edit(p_ast, p_sm, main, src_t, paste_at)
            },
            |p_ast, _, map| {
                let g = named(p_ast, DeclKind::Function, "g")[0];
                assert_eq!(map.unmapped_reason(g), Some(UnmappedReason::SignatureChanged));
            },
        );
    }

    // 2. Rebinding through using-directive, using-declaration, namespace alias, inline namespace.
    // 2a. Using-directive moved into Outer::N shadows ::T with Outer::Lib::T
    //     for kept Outer::N::g(T) (LCA(Outer::N, Outer::Lib) == Outer, nearer than ::).
    {
        let code = "struct T {};\nnamespace Outer {\nnamespace Lib { struct T {}; }\nnamespace Src {\nusing namespace Lib;\n}\nnamespace N {\nvoid g(T);\n}\n}\n";
        run_stage1_case(
            "rebind-via-using-directive",
            code,
            |p_ast, p_sm, main| {
                let ud = p_ast
                    .decls
                    .ids()
                    .find(|&d| p_ast.decls.get(d).kind() == DeclKind::UsingDirective)
                    .unwrap();
                let n_open = find_ns_openings(p_ast, "N");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &n_open, true);
                build_move_edit(p_ast, p_sm, main, ud, paste_at)
            },
            |p_ast, _, map| {
                let g = named(p_ast, DeclKind::Function, "g")[0];
                assert_eq!(map.unmapped_reason(g), Some(UnmappedReason::SignatureChanged));
            },
        );
    }
    // 2b. Using-declaration moved out of N rebinds kept g(T).
    {
        let code = "struct T {};\nnamespace Lib { struct T {}; }\nnamespace N {\nusing Lib::T;\nvoid g(T);\n}\nnamespace M {\n}\n";
        run_stage1_case(
            "rebind-via-using-decl",
            code,
            |p_ast, p_sm, main| {
                let u = named(p_ast, DeclKind::Using, "T")[0];
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, u, paste_at)
            },
            |p_ast, _, map| {
                let g = named(p_ast, DeclKind::Function, "g")[0];
                assert_eq!(map.unmapped_reason(g), Some(UnmappedReason::SignatureChanged));
            },
        );
    }
    // 2c. Namespace alias moved out of N rebinds kept `void g(A::T)`.
    {
        let code = "namespace A { struct T {}; }\nnamespace B { struct T {}; }\nnamespace N {\nnamespace A = B;\nvoid g(A::T);\n}\nnamespace M {\n}\n";
        run_stage1_case(
            "rebind-via-ns-alias",
            code,
            |p_ast, p_sm, main| {
                let alias = named(p_ast, DeclKind::NamespaceAlias, "A")[0];
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, alias, paste_at)
            },
            |p_ast, _, map| {
                let g = named(p_ast, DeclKind::Function, "g")[0];
                assert_eq!(map.unmapped_reason(g), Some(UnmappedReason::SignatureChanged));
            },
        );
    }
    // 2d. Inline namespace member moved out (into another inline namespace M so
    //     Rule A-chain holds) rebinds kept `void g(T)`.
    {
        let code = "struct T {};\nnamespace N {\ninline namespace V1 {\nstruct T {};\n}\nvoid g(T);\n}\ninline namespace M {\n}\n";
        run_stage1_case(
            "rebind-via-inline-ns",
            code,
            |p_ast, p_sm, main| {
                let v1 = find_ns_openings(p_ast, "V1")[0];
                let t = named(p_ast, DeclKind::CXXRecord, "T")
                    .into_iter()
                    .find(|&d| p_ast.enclosing_namespace(d) == v1)
                    .unwrap();
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, t, paste_at)
            },
            |p_ast, _, map| {
                let g = named(p_ast, DeclKind::Function, "g")[0];
                assert_eq!(map.unmapped_reason(g), Some(UnmappedReason::SignatureChanged));
            },
        );
    }
    // 3. Transitive change with NO changed name written: `using U = T; void h(U);`
    {
        let code = "struct T {};\nnamespace N {\nstruct T {};\nusing U = T;\nvoid h(U);\n}\nnamespace M {\n}\n";
        run_stage1_case(
            "transitive-alias-rebind",
            code,
            |p_ast, p_sm, main| {
                let n_ns = find_ns_openings(p_ast, "N")[0];
                let t = named(p_ast, DeclKind::CXXRecord, "T")
                    .into_iter()
                    .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                    .unwrap();
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, t, paste_at)
            },
            |p_ast, _, map| {
                let u = named(p_ast, DeclKind::TypeAlias, "U")[0];
                let h = named(p_ast, DeclKind::Function, "h")[0];
                assert_eq!(map.unmapped_reason(u), Some(UnmappedReason::SignatureChanged));
                assert_eq!(map.unmapped_reason(h), Some(UnmappedReason::SignatureChanged));
            },
        );
    }
}

#[test]
fn stage1_attack_signatures_nttp_concepts_sizeof_line_decltype() {
    // Return type, variable type, enum underlying type, `char a[sizeof(T)]`,
    // NTTP type, concept rebind, trailing requires, `char line_arr[__LINE__]`,
    // and `decltype(f(0))` overload change!
    let code = concat!(
        "struct T { char x[1]; };\n",
        "using BaseInt = short;\n",
        "template<class X> concept C = sizeof(X) > 0;\n",
        "int pick(long);\n",
        "namespace N {\n",
        "struct T { char x[8]; };\n",
        "using BaseInt = int;\n",
        "template<class X> concept C = sizeof(X) >= 1;\n",
        "double pick(int);\n",
        "T ret_fn();\n",
        "T var_t;\n",
        "enum E : BaseInt { E0 };\n",
        "char sz_arr[sizeof(T)];\n",
        "template<BaseInt V> struct NttpS {};\n",
        "template<C X> void c_fn(X);\n",
        "template<class X> void tr_fn(X) requires C<X>;\n",
        "decltype(pick(0)) picked_var;\n",
        "int untouched = 42;\n",
        "}\n",
        "namespace M {\n",
        "}\n",
        "char line_arr[__LINE__];\n",
    );
    run_stage1_case(
        "all-signature-channels",
        code,
        |p_ast, p_sm, main| {
            let n_ns = find_ns_openings(p_ast, "N")[0];
            let m_open = find_ns_openings(p_ast, "M");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
            let mv_t = named(p_ast, DeclKind::CXXRecord, "T")
                .into_iter()
                .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                .unwrap();
            let mv_bi = named(p_ast, DeclKind::TypeAlias, "BaseInt")
                .into_iter()
                .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                .unwrap();
            let mv_c = named(p_ast, DeclKind::Concept, "C")
                .into_iter()
                .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                .unwrap();
            let mv_pick = named(p_ast, DeclKind::Function, "pick")
                .into_iter()
                .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                .unwrap();
            build_multi_move_edit(p_ast, p_sm, main, &[mv_t, mv_bi, mv_c, mv_pick], paste_at)
        },
        |p_ast, _, map| {
            for (kind, name) in [
                (DeclKind::Function, "ret_fn"),
                (DeclKind::Var, "var_t"),
                (DeclKind::Enum, "E"),
                (DeclKind::Var, "sz_arr"),
                (DeclKind::ClassTemplate, "NttpS"),
                (DeclKind::FunctionTemplate, "c_fn"),
                (DeclKind::FunctionTemplate, "tr_fn"),
                (DeclKind::Var, "picked_var"),
                (DeclKind::Var, "line_arr"),
            ] {
                let d = named(p_ast, kind, name)[0];
                assert_eq!(
                    map.unmapped_reason(d),
                    Some(UnmappedReason::SignatureChanged),
                    "kept {kind:?} '{name}' MUST be rejected as SignatureChanged, got mapped={:?} reason={:?}",
                    map.get(d),
                    map.unmapped_reason(d)
                );
            }
            // Control: untouched int var still maps!
            let ok = named(p_ast, DeclKind::Var, "untouched")[0];
            assert!(map.get(ok).is_some(), "untouched var must still map");
        },
    );
}

#[test]
fn stage1_attack_specs_guides_friends_using_target_set_implicit_copy_ctor() {
    // 1. Explicit & partial specializations whose arguments rebind + deduction guides + friends.
    {
        let code = concat!(
            "struct T {};\n",
            "namespace N {\n",
            "struct T {};\n",
            "template<class X> struct S {};\n",
            "template<> struct S<T> {};\n",
            "template<class X, class Y> struct P {};\n",
            "template<class X> struct P<X, T> {};\n",
            "template<class X> struct G { G(X); };\n",
            "G(T) -> G<T>;\n",
            "struct FHost { friend T; };\n",
            "}\n",
            "namespace M {\n",
            "}\n",
        );
        run_stage1_case(
            "specs-guides-friends-rebind",
            code,
            |p_ast, p_sm, main| {
                let n_ns = find_ns_openings(p_ast, "N")[0];
                let mv_t = named(p_ast, DeclKind::CXXRecord, "T")
                    .into_iter()
                    .find(|&d| {
                        p_ast.enclosing_namespace(d) == n_ns && p_ast.decl_extents.get(d).is_some()
                    })
                    .unwrap();
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, mv_t, paste_at)
            },
            |p_ast, _, map| {
                let expl_spec = p_ast
                    .decls
                    .ids()
                    .find(|&d| {
                        p_ast.spec_info(d).is_some()
                            && p_ast.decl_extents.get(d).is_some()
                            && decl_ident(p_ast, d) == "S"
                    })
                    .unwrap();
                let part_spec = p_ast
                    .decls
                    .ids()
                    .find(|&d| p_ast.partial_spec_info(d).is_some() && decl_ident(p_ast, d) == "P")
                    .unwrap();
                let guide = p_ast
                    .decls
                    .ids()
                    .find(|&d| {
                        p_ast.decls.get(d).kind() == DeclKind::CXXDeductionGuide
                            && !p_ast.decls.get(d).has(DeclFlags::IMPLICIT)
                    })
                    .unwrap();
                let friend_d = p_ast
                    .decls
                    .ids()
                    .find(|&d| p_ast.decls.get(d).kind() == DeclKind::Friend)
                    .unwrap();
                assert_eq!(map.unmapped_reason(expl_spec), Some(UnmappedReason::SignatureChanged));
                assert_eq!(map.unmapped_reason(part_spec), Some(UnmappedReason::SignatureChanged));
                assert_eq!(map.unmapped_reason(guide), Some(UnmappedReason::SignatureChanged));
                assert_eq!(map.unmapped_reason(friend_d), Some(UnmappedReason::SignatureChanged));
            },
        );
    }

    // 2. Using-declaration whose target set loses an overload (and gains one).
    {
        let code = "namespace Lib {\nvoid ov(int);\nvoid ov(double);\n}\nnamespace Use {\nusing Lib::ov;\n}\nnamespace Other {\n}\n";
        run_stage1_case(
            "using-decl-loses-overload",
            code,
            |p_ast, p_sm, main| {
                let ov_dbl = named(p_ast, DeclKind::Function, "ov")[1];
                let other = find_ns_openings(p_ast, "Other");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &other, true);
                build_move_edit(p_ast, p_sm, main, ov_dbl, paste_at)
            },
            |p_ast, _, map| {
                let u = named(p_ast, DeclKind::Using, "ov")[0];
                assert_eq!(map.unmapped_reason(u), Some(UnmappedReason::SignatureChanged));
            },
        );
    }
    {
        let code = "namespace Lib {\nvoid ov(int);\n}\nnamespace Extra {\nvoid ov(double);\n}\nnamespace Use {\nusing Lib::ov;\n}\n";
        run_stage1_case(
            "using-decl-gains-overload",
            code,
            |p_ast, p_sm, main| {
                let extra_ns = find_ns_openings(p_ast, "Extra")[0];
                let ov_dbl = named(p_ast, DeclKind::Function, "ov")
                    .into_iter()
                    .find(|&d| p_ast.enclosing_namespace(d) == extra_ns)
                    .unwrap();
                let lib = find_ns_openings(p_ast, "Lib");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &lib, false);
                build_move_edit(p_ast, p_sm, main, ov_dbl, paste_at)
            },
            |p_ast, _, map| {
                let u = named(p_ast, DeclKind::Using, "ov")[0];
                assert_eq!(map.unmapped_reason(u), Some(UnmappedReason::SignatureChanged));
            },
        );
    }

    // 3. Implicit copy constructor whose parameter constness changes with a member's type!
    {
        let code = concat!(
            "struct M { M() = default; M(const M&) = default; };\n",
            "namespace N {\n",
            "struct M { M() = default; M(M&) = default; };\n",
            "struct S { M m; };\n",
            "void use() { S a; S b(a); }\n",
            "}\n",
            "namespace Dst {\n",
            "}\n",
        );
        run_stage1_case(
            "implicit-copy-ctor-constness",
            code,
            |p_ast, p_sm, main| {
                let n_ns = find_ns_openings(p_ast, "N")[0];
                let mv_m = named(p_ast, DeclKind::CXXRecord, "M")
                    .into_iter()
                    .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                    .unwrap();
                let dst = find_ns_openings(p_ast, "Dst");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst, true);
                build_move_edit(p_ast, p_sm, main, mv_m, paste_at)
            },
            |p_ast, _, map| {
                let s_rec = named(p_ast, DeclKind::CXXRecord, "S")[0];
                let copy_ctor = p_ast
                    .members(s_rec)
                    .find(|&m| {
                        p_ast.decls.get(m).kind() == DeclKind::CXXConstructor
                            && p_ast.decls.get(m).has(DeclFlags::IMPLICIT)
                            && p_ast
                                .decls
                                .function(m)
                                .is_some_and(|f| p_ast.lists.get(f.params).len() == 1)
                    })
                    .expect("implicit copy ctor of S");
                // Under Stage 2 r6 MED-1 (`I-reads`), `S` itself records a
                // `Layout` semantic read of moved `N::M`, so `S` is evicted as
                // `ReferentUnmapped` and its implicit copy constructor cascades
                // to `OwnerUnmapped` (strictly stronger than Stage 1 where `S`
                // remained mapped and only `copy_ctor` caught `SignatureChanged`).
                assert!(
                    matches!(
                        map.unmapped_reason(s_rec),
                        Some(UnmappedReason::ReferentUnmapped { .. })
                    ),
                    "S whose member M moved MUST be ReferentUnmapped, got {:?}",
                    map.unmapped_reason(s_rec)
                );
                assert!(
                    matches!(
                        map.unmapped_reason(copy_ctor),
                        Some(UnmappedReason::OwnerUnmapped | UnmappedReason::SignatureChanged)
                    ),
                    "implicit copy ctor changing S(S&) -> S(const S&) MUST be unmapped, got {:?}",
                    map.unmapped_reason(copy_ctor)
                );
            },
        );
    }
}

#[test]
fn stage1_attack_entity_merge_split_redecl_swap_and_collision_cascade() {
    // 1. One P entity splitting into two P' entities:
    //    `namespace N { void f(); void f(); }` — moving the second `void f();`
    //    to `namespace M` splits one P entity into N::f and M::f -> I-entity
    //    poisons BOTH declarations as Ambiguous!
    {
        let code = "namespace N {\nvoid f();\nvoid f();\n}\nnamespace M {\n}\n";
        run_stage1_case(
            "entity-split",
            code,
            |p_ast, p_sm, main| {
                let fs = named(p_ast, DeclKind::Function, "f");
                assert_eq!(fs.len(), 2);
                assert_eq!(p_ast.first(fs[0]), p_ast.first(fs[1]));
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, fs[1], paste_at)
            },
            |p_ast, _, map| {
                let fs = named(p_ast, DeclKind::Function, "f");
                assert_eq!(map.get(fs[0]), None);
                assert_eq!(map.get(fs[1]), None);
                assert_eq!(map.unmapped_reason(fs[0]), Some(UnmappedReason::Ambiguous));
                assert_eq!(map.unmapped_reason(fs[1]), Some(UnmappedReason::Ambiguous));
            },
        );
    }

    // 2. Two P entities merging into one P' entity:
    //    `namespace N { void f(); } namespace M { void f(); }` — moving `N::f`
    //    into `M` merges two distinct P entities into one P' entity `M::f` ->
    //    I-entity poisons BOTH as Ambiguous!
    {
        let code = "namespace N {\nvoid f();\n}\nnamespace M {\nvoid f();\n}\n";
        run_stage1_case(
            "entity-merge",
            code,
            |p_ast, p_sm, main| {
                let n_ns = find_ns_openings(p_ast, "N")[0];
                let n_f = named(p_ast, DeclKind::Function, "f")
                    .into_iter()
                    .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                    .unwrap();
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_move_edit(p_ast, p_sm, main, n_f, paste_at)
            },
            |p_ast, _, map| {
                let fs = named(p_ast, DeclKind::Function, "f");
                assert_eq!(fs.len(), 2);
                assert_eq!(map.get(fs[0]), None);
                assert_eq!(map.get(fs[1]), None);
                assert_eq!(map.unmapped_reason(fs[0]), Some(UnmappedReason::Ambiguous));
                assert_eq!(map.unmapped_reason(fs[1]), Some(UnmappedReason::Ambiguous));
            },
        );
    }

    // 3. `void f(); void f();` with the first deleted: first is DeletedByEdit,
    //    second stays mapped!
    {
        let code = "namespace N {\nvoid f();\nvoid f();\n}\n";
        run_stage1_case(
            "redecl-first-deleted",
            code,
            |p_ast, p_sm, main| {
                let fs = named(p_ast, DeclKind::Function, "f");
                let fr = p_ast.decl_extents.decl_file_range(fs[0], p_sm).unwrap();
                ExactPathEdit {
                    file_edits: vec![FileEdit {
                        path: main.to_path_buf(),
                        replacements: vec![TextReplacement::delete(fr.start, fr.end)],
                    }],
                    moves: vec![],
                    paste_floor: None,
                }
            },
            |p_ast, _, map| {
                let fs = named(p_ast, DeclKind::Function, "f");
                assert_eq!(map.unmapped_reason(fs[0]), Some(UnmappedReason::DeletedByEdit));
                assert!(map.get(fs[1]).is_some(), "second redecl must still map cleanly");
            },
        );
    }

    // 4. `void f(); void f();` with the two explicitly swapped by the edit ->
    //    both map cleanly to their designated target slots (1-to-1, same entity)!
    {
        let code = "namespace N {\nvoid f();\nvoid f();\n}\nnamespace M {\n}\n";
        run_stage1_case(
            "redecl-two-swapped",
            code,
            |p_ast, p_sm, main| {
                let fs = named(p_ast, DeclKind::Function, "f");
                let fr0 = p_ast.decl_extents.decl_file_range(fs[0], p_sm).unwrap();
                let fr1 = p_ast.decl_extents.decl_file_range(fs[1], p_sm).unwrap();
                let t0 = fr0.text(p_sm).unwrap().to_owned();
                let t1 = fr1.text(p_sm).unwrap().to_owned();
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                let del = (fr0.end - fr0.start) + (fr1.end - fr1.start);
                let base = paste_at - del + 1;
                let s1 = base;
                let e1 = s1 + u32_of(t1.len());
                let s0 = e1 + 1;
                let e0 = s0 + u32_of(t0.len());
                ExactPathEdit {
                    file_edits: vec![FileEdit {
                        path: main.to_path_buf(),
                        replacements: vec![
                            TextReplacement::delete(fr0.start, fr0.end),
                            TextReplacement::delete(fr1.start, fr1.end),
                            TextReplacement::insert(paste_at, format!("\n{t1}\n{t0}\n")),
                        ],
                    }],
                    moves: vec![
                        MovedDecl {
                            decl: fs[0],
                            target_file: main.to_path_buf(),
                            target_start: s0,
                            target_end: e0,
                        },
                        MovedDecl {
                            decl: fs[1],
                            target_file: main.to_path_buf(),
                            target_start: s1,
                            target_end: e1,
                        },
                    ],
                    paste_floor: None,
                }
            },
            |p_ast, _, map| {
                let fs = named(p_ast, DeclKind::Function, "f");
                let m0 = map.get(fs[0]).expect("first swapped redecl maps");
                let m1 = map.get(fs[1]).expect("second swapped redecl maps");
                assert_ne!(m0, m1);
            },
        );
    }
}

#[test]
fn stage1_attack_collision_eviction_cascades_to_dependent() {
    // Two moves claiming the SAME target `B::S` -> both S's evicted as
    // Ambiguous during proposing, AND kept `void use(S)` in `Keep` (which via
    // `using namespace A; using namespace B;` compiles in both P and P') MUST
    // NOT remain mapped — it must become `ReferentUnmapped`!
    let valid_code = concat!(
        "namespace B {}\n",
        "namespace A {\nstruct S {};\n}\n",
        "namespace C {\nstruct S {};\n}\n",
        "namespace Keep {\nusing namespace A;\nusing namespace B;\nvoid use(S);\n}\n",
    );
    run_stage1_case(
        "collision-cascade",
        valid_code,
        |p_ast, p_sm, main| {
            let ss = named(p_ast, DeclKind::CXXRecord, "S");
            assert_eq!(ss.len(), 2);
            let fr0 = p_ast.decl_extents.decl_file_range(ss[0], p_sm).unwrap();
            let fr1 = p_ast.decl_extents.decl_file_range(ss[1], p_sm).unwrap();
            let t0 = fr0.text(p_sm).unwrap().to_owned();
            let b_open = find_ns_openings(p_ast, "B");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_open, true);
            // Paste ONE `struct S {};` into B (before A and C), delete both A::S and C::S,
            // and list BOTH moves pointing at that single `B::S` target!
            let ts = paste_at + 1;
            let te = ts + u32_of(t0.len());
            ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.to_path_buf(),
                    replacements: vec![
                        TextReplacement::insert(paste_at, format!("\n{t0}\n")),
                        TextReplacement::delete(fr0.start, fr0.end),
                        TextReplacement::delete(fr1.start, fr1.end),
                    ],
                }],
                moves: vec![
                    MovedDecl {
                        decl: ss[0],
                        target_file: main.to_path_buf(),
                        target_start: ts,
                        target_end: te,
                    },
                    MovedDecl {
                        decl: ss[1],
                        target_file: main.to_path_buf(),
                        target_start: ts,
                        target_end: te,
                    },
                ],
                paste_floor: None,
            }
        },
        |p_ast, _, map| {
            let ss = named(p_ast, DeclKind::CXXRecord, "S");
            assert_eq!(map.unmapped_reason(ss[0]), Some(UnmappedReason::Ambiguous));
            assert_eq!(map.unmapped_reason(ss[1]), Some(UnmappedReason::Ambiguous));
            let use_fn = named(p_ast, DeclKind::Function, "use")[0];
            assert!(
                matches!(
                    map.unmapped_reason(use_fn),
                    Some(UnmappedReason::ReferentUnmapped {
                        read: kiln_driver::exact_path::ReferentReadKind::Signature,
                        ..
                    })
                ),
                "dependent of collision-evicted S MUST NOT stay mapped (must be ReferentUnmapped), got {:?}",
                map.unmapped_reason(use_fn)
            );
        },
    );
}

#[test]
fn stage1_attack_mutual_refs_referent_unmapped_depth_cap_and_tier3() {
    // 1. Mutually referring classes moved together -> MUST map (greatest fixed point!).
    {
        let code = "namespace A {\nstruct B;\nstruct A1 { B* b; };\nstruct B { A1* a; };\n}\nnamespace Dst {\n}\n";
        run_stage1_case(
            "mutual-classes-moved-together",
            code,
            |p_ast, p_sm, main| {
                let a_ns = find_ns_openings(p_ast, "A")[0];
                let members: Vec<DeclId> = p_ast.members(a_ns).collect();
                let dst = find_ns_openings(p_ast, "Dst");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst, true);
                build_multi_move_edit(p_ast, p_sm, main, &members, paste_at)
            },
            |p_ast, _, map| {
                let a1 = named(p_ast, DeclKind::CXXRecord, "A1")[0];
                let bs = named(p_ast, DeclKind::CXXRecord, "B");
                let fa = named(p_ast, DeclKind::Field, "a")[0];
                let fb = named(p_ast, DeclKind::Field, "b")[0];
                assert!(map.get(a1).is_some(), "mutually referring A1 must map");
                assert!(bs.iter().all(|&b| map.get(b).is_some()), "mutually referring B must map");
                assert!(map.get(fa).is_some(), "field A1* a must map");
                assert!(map.get(fb).is_some(), "field B* b must map");
            },
        );
    }

    // 2. Mutual rebinding -> MUST NOT map!
    {
        let code = concat!(
            "struct B;\nstruct A1 { B* b; };\nstruct B { A1* a; };\n",
            "namespace N {\n",
            "struct B;\nstruct A1 { B* b; };\nstruct B { A1* a; };\n",
            "void use_a(A1*);\nvoid use_b(B*);\n",
            "}\nnamespace M {\n}\n",
        );
        run_stage1_case(
            "mutual-rebinding",
            code,
            |p_ast, p_sm, main| {
                let n_ns = find_ns_openings(p_ast, "N")[0];
                let mv: Vec<DeclId> = p_ast
                    .members(n_ns)
                    .filter(|&d| p_ast.decls.get(d).kind() == DeclKind::CXXRecord)
                    .collect();
                let m_open = find_ns_openings(p_ast, "M");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
                build_multi_move_edit(p_ast, p_sm, main, &mv, paste_at)
            },
            |p_ast, _, map| {
                let ua = named(p_ast, DeclKind::Function, "use_a")[0];
                let ub = named(p_ast, DeclKind::Function, "use_b")[0];
                assert_eq!(map.unmapped_reason(ua), Some(UnmappedReason::SignatureChanged));
                assert_eq!(map.unmapped_reason(ub), Some(UnmappedReason::SignatureChanged));
            },
        );
    }

    // 3. Signature naming a macro-made type or edited class -> ReferentUnmapped (never mapped!).
    {
        let code = concat!(
            "#define DECL_TAG(name) struct name {};\n",
            "DECL_TAG(MacT)\n",
            "struct EditT { int x; };\n",
            "void uses_mac(MacT);\n",
            "void uses_edit(EditT);\n",
            "void pure_kept(int);\n",
        );
        run_stage1_case(
            "referent-unmapped-macro-and-edited",
            code,
            |p_ast, p_sm, main| {
                let edit_t = named(p_ast, DeclKind::CXXRecord, "EditT")[0];
                let fr = p_ast.decl_extents.decl_file_range(edit_t, p_sm).unwrap();
                ExactPathEdit {
                    file_edits: vec![FileEdit {
                        path: main.to_path_buf(),
                        replacements: vec![TextReplacement::new(
                            fr.start,
                            fr.end,
                            "struct EditT { int x; int y; };",
                        )],
                    }],
                    moves: vec![],
                    paste_floor: None,
                }
            },
            |p_ast, _, map| {
                let mac_t = named(p_ast, DeclKind::CXXRecord, "MacT")[0];
                let edit_t = named(p_ast, DeclKind::CXXRecord, "EditT")[0];
                let um = named(p_ast, DeclKind::Function, "uses_mac")[0];
                let ue = named(p_ast, DeclKind::Function, "uses_edit")[0];
                let pk = named(p_ast, DeclKind::Function, "pure_kept")[0];
                assert_eq!(map.unmapped_reason(mac_t), Some(UnmappedReason::MacroExpansion));
                assert_eq!(map.unmapped_reason(edit_t), Some(UnmappedReason::ExtentChangedByEdit));
                assert!(matches!(
                    map.unmapped_reason(um),
                    Some(UnmappedReason::ReferentUnmapped {
                        referent,
                        read: kiln_driver::exact_path::ReferentReadKind::Signature,
                    }) if referent == kiln_driver::exact_path::UnmappedReferent::Decl(mac_t)
                ));
                assert!(matches!(
                    map.unmapped_reason(ue),
                    Some(UnmappedReason::ReferentUnmapped {
                        referent,
                        read: kiln_driver::exact_path::ReferentReadKind::Signature,
                    }) if referent == kiln_driver::exact_path::UnmappedReferent::Decl(edit_t)
                ));
                assert!(map.get(pk).is_some(), "unaffected pure_kept must stay mapped");
            },
        );
    }

    // 4. Nesting deeper than comparator's depth cap (MAX_DEPTH = 48) -> ReferentUnmapped!
    {
        let stars = "*".repeat(55);
        let code = format!("void deep(int{stars} p);\nvoid shallow(int* p);\n");
        run_stage1_case(
            "depth-cap-unmapped",
            &code,
            |_p_ast, _p_sm, main| ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.to_path_buf(),
                    replacements: vec![TextReplacement::insert(0, "// comment\n")],
                }],
                moves: vec![],
                paste_floor: None,
            },
            |p_ast, _, map| {
                let deep = named(p_ast, DeclKind::Function, "deep")[0];
                let shallow = named(p_ast, DeclKind::Function, "shallow")[0];
                assert!(
                    matches!(
                        map.unmapped_reason(deep),
                        Some(UnmappedReason::ReferentUnmapped {
                            read: kiln_driver::exact_path::ReferentReadKind::Signature,
                            ..
                        })
                    ),
                    "type nested past MAX_DEPTH must be unmapped as ReferentUnmapped, got {:?}",
                    map.unmapped_reason(deep)
                );
                assert!(map.get(shallow).is_some(), "shallow pointer fn must map");
            },
        );
    }

    // 5. Tier 3 rule: body-only, initializer-only, and default-argument-only
    //    changes on moved declarations stay mapped!
    {
        let code = concat!(
            "namespace A {\n",
            "int body_fn(int x) { return x + 1; }\n",
            "int init_var = 10;\n",
            "void def_fn(int x = 1);\n",
            "}\nnamespace B {\n}\n",
        );
        run_stage1_case(
            "tier3-body-init-defarg-stay-mapped",
            code,
            |p_ast, p_sm, main| {
                let body_fn = named(p_ast, DeclKind::Function, "body_fn")[0];
                let init_var = named(p_ast, DeclKind::Var, "init_var")[0];
                let def_fn = named(p_ast, DeclKind::Function, "def_fn")[0];
                let fr_body = p_ast.decl_extents.decl_file_range(body_fn, p_sm).unwrap();
                let fr_init = p_ast.decl_extents.decl_file_range(init_var, p_sm).unwrap();
                let fr_defarg = p_ast.decl_extents.decl_file_range(def_fn, p_sm).unwrap();
                let body_text = "int body_fn(int x) { return x * 99; }";
                let init_text = "int init_var = 20;";
                let defarg_text = "void def_fn(int x = 2);";
                let b_open = find_ns_openings(p_ast, "B");
                let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_open, true);
                let del = (fr_body.end - fr_body.start)
                    + (fr_init.end - fr_init.start)
                    + (fr_defarg.end - fr_defarg.start);
                let mut cur = paste_at - del + 1;
                let body_start = cur;
                let body_end = body_start + u32_of(body_text.len());
                cur = body_end + 1;
                let init_start = cur;
                let init_end = init_start + u32_of(init_text.len());
                cur = init_end + 1;
                let defarg_start = cur;
                let defarg_end = defarg_start + u32_of(defarg_text.len());
                ExactPathEdit {
                    file_edits: vec![FileEdit {
                        path: main.to_path_buf(),
                        replacements: vec![
                            TextReplacement::delete(fr_body.start, fr_body.end),
                            TextReplacement::delete(fr_init.start, fr_init.end),
                            TextReplacement::delete(fr_defarg.start, fr_defarg.end),
                            TextReplacement::insert(
                                paste_at,
                                format!("\n{body_text}\n{init_text}\n{defarg_text}\n"),
                            ),
                        ],
                    }],
                    moves: vec![
                        MovedDecl {
                            decl: body_fn,
                            target_file: main.to_path_buf(),
                            target_start: body_start,
                            target_end: body_end,
                        },
                        MovedDecl {
                            decl: init_var,
                            target_file: main.to_path_buf(),
                            target_start: init_start,
                            target_end: init_end,
                        },
                        MovedDecl {
                            decl: def_fn,
                            target_file: main.to_path_buf(),
                            target_start: defarg_start,
                            target_end: defarg_end,
                        },
                    ],
                    paste_floor: None,
                }
            },
            |p_ast, _, map| {
                let bf = named(p_ast, DeclKind::Function, "body_fn")[0];
                let iv = named(p_ast, DeclKind::Var, "init_var")[0];
                let df = named(p_ast, DeclKind::Function, "def_fn")[0];
                assert!(map.get(bf).is_some(), "body-only change must stay mapped (Tier 3)");
                assert!(map.get(iv).is_some(), "initializer-only change must stay mapped (Tier 3)");
                assert!(map.get(df).is_some(), "default-arg-only change must stay mapped (Tier 3)");
            },
        );
    }
}

/// WP-4032 condition (d): tests all 4 `FloorViolation` refusal variants AND
/// confirms a valid paste at/after the floor succeeds cleanly!
#[test]
fn stage1_attack_floor_violating_paste_wp4032_condition_d() {
    let dir = Scratch::new("wp4032-floor");
    let hdr = dir.write("pre.h", "namespace Pre { int pre_x = 1; }\n");
    let code = concat!(
        "#include \"pre.h\"\n",
        "namespace Early {\nint e = 1;\n}\n",
        "struct FloorAnchor { int field; };\n",
        "namespace LateA {\nint mv = 2;\n}\n",
        "namespace LateB {\n}\n",
    );
    let main = dir.write("m.cpp", code);
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++20", "-I", dir.0.to_str().unwrap(), main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let floor_decl = named(p_ast, DeclKind::CXXRecord, "FloorAnchor")[0];
        let member_field = named(p_ast, DeclKind::Field, "field")[0];
        let mv_decl = named(p_ast, DeclKind::Var, "mv")[0];
        let early_ns = find_ns_openings(p_ast, "Early");
        let late_b = find_ns_openings(p_ast, "LateB");

        // 1. InvalidFloor: class member is not a namespace-scope declaration.
        let bad_floor_edit =
            ExactPathEdit { file_edits: vec![], moves: vec![], paste_floor: Some(member_field) };
        let err1 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &bad_floor_edit,
            |_| (),
        )
        .expect_err("non-namespace-scope floor must be refused");
        assert!(
            matches!(err1, ExactPathError::FloorViolation(FloorViolation::InvalidFloor { .. })),
            "expected InvalidFloor, got {err1:?}"
        );

        // 2. PastedTokenBeforeFloor (in same file before FloorAnchor).
        let early_paste = paste_offset_for_dst(p_ast, p_sm, &early_ns, true);
        let mut paste_before_edit = build_move_edit(p_ast, p_sm, &main, mv_decl, early_paste);
        paste_before_edit.paste_floor = Some(floor_decl);
        let err2 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &paste_before_edit,
            |_| (),
        )
        .expect_err("pasting before floor must be refused");
        assert!(
            matches!(
                err2,
                ExactPathError::FloorViolation(FloorViolation::PastedTokenBeforeFloor { .. })
            ),
            "expected PastedTokenBeforeFloor, got {err2:?}"
        );

        // 3. PastedTokenBeforeFloor across #include header included before FloorAnchor!
        let hdr_paste_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: hdr.clone(),
                replacements: vec![TextReplacement::insert(0, "int injected_in_hdr = 0;\n")],
            }],
            moves: vec![],
            paste_floor: Some(floor_decl),
        };
        let err3 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &hdr_paste_edit,
            |_| (),
        )
        .expect_err("pasting into header included before floor must be refused");
        assert!(
            matches!(
                err3,
                ExactPathError::FloorViolation(FloorViolation::PastedTokenBeforeFloor { .. })
            ),
            "expected PastedTokenBeforeFloor for header paste, got {err3:?}"
        );

        // 4a. NewNamespaceBeforeFloor: end-to-end refusal + direct post-parse
        //     `validate_paste_floor_in_p_prime` check confirming exact variant.
        let new_ns_at = u32_of(code.find("namespace Early").unwrap());
        let new_ns_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(new_ns_at, "namespace Fresh {}\n")],
            }],
            moves: vec![],
            paste_floor: Some(floor_decl),
        };
        let err4 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &new_ns_edit,
            |_| (),
        )
        .expect_err("new namespace before floor must be refused");
        assert!(
            matches!(err4, ExactPathError::FloorViolation(_)),
            "expected FloorViolation for new namespace before floor, got {err4:?}"
        );
        let new_ns_no_floor = ExactPathEdit { paste_floor: None, ..new_ns_edit };
        run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &new_ns_no_floor,
            |u| {
                let post_err = kiln_ast::exact_map::validate_paste_floor_in_p_prime(
                    p_ast,
                    p_sm,
                    u.front_end.ast,
                    u.front_end.sm,
                    u.decl_map,
                    &[],
                    &[],
                    floor_decl,
                )
                .expect_err("post-parse check must catch NewNamespaceBeforeFloor");
                assert!(
                    matches!(post_err, FloorViolation::NewNamespaceBeforeFloor { .. }),
                    "expected NewNamespaceBeforeFloor, got {post_err:?}"
                );
            },
        )
        .unwrap();

        // 4b. MovedDeclBeforeFloor: direct post-parse `validate_paste_floor_in_p_prime`
        //     check confirming a moved declaration landing before the floor is refused.
        let file_ident = kiln_ast::exact_map::file_identity_of_path(&main);
        let resolved_early_moves: Vec<kiln_ast::exact_map::ResolvedMove> = paste_before_edit
            .moves
            .iter()
            .map(|m| kiln_ast::exact_map::ResolvedMove {
                decl: m.decl,
                target_file: file_ident.clone(),
                target_start: m.target_start,
                target_end: m.target_end,
            })
            .collect();
        let mv_before_no_floor = ExactPathEdit { paste_floor: None, ..paste_before_edit };
        run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &mv_before_no_floor,
            |u| {
                let post_err = kiln_ast::exact_map::validate_paste_floor_in_p_prime(
                    p_ast,
                    p_sm,
                    u.front_end.ast,
                    u.front_end.sm,
                    u.decl_map,
                    &[],
                    &resolved_early_moves,
                    floor_decl,
                )
                .expect_err("post-parse check must catch MovedDeclBeforeFloor");
                assert!(
                    matches!(post_err, FloorViolation::MovedDeclBeforeFloor { .. }),
                    "expected MovedDeclBeforeFloor, got {post_err:?}"
                );
            },
        )
        .unwrap();

        // 5. Valid paste AFTER FloorAnchor (with comment-only edit before floor):
        //    MUST SUCCEED!
        let late_paste = paste_offset_for_dst(p_ast, p_sm, &late_b, true);
        let mut ok_edit = build_move_edit(p_ast, p_sm, &main, mv_decl, late_paste);
        let comment = "// ok\n";
        let shift = u32_of(comment.len());
        ok_edit.file_edits[0].replacements.push(TextReplacement::insert(early_paste, comment));
        ok_edit.moves[0].target_start += shift;
        ok_edit.moves[0].target_end += shift;
        ok_edit.paste_floor = Some(floor_decl);
        let ok =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &ok_edit, |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).expect("invariants");
                assert!(u.decl_map.get(mv_decl).is_some());
            })
            .expect("valid paste after floor must succeed");
        assert_eq!(ok.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Contract Item #8 & Stage 1 order-independence:
/// Verifies that reversing sweep order (`reverse_sweep: true`), permuting
/// proposer phase & candidate order (`permute_proposers: true`), and enabling
/// BOTH hooks simultaneously all produce the BYTE-IDENTICAL `DeclMap`
/// (`to_canonical_string()`) on a unit with kept decls, moved decls, H1
/// rebindings, entity splits, and Pass 2 implicits!
#[test]
fn stage1_attack_order_independence_sweep_and_proposer_hooks() {
    let dir = Scratch::new("order-indep");
    let code = concat!(
        "struct T {};\n",
        "namespace N {\n",
        "struct T {};\n",
        "void g(T);\n",
        "void g(::T);\n",
        "struct Box { int x; };\n",
        "void split_fn();\n",
        "void split_fn();\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let n_ns = find_ns_openings(p_ast, "N")[0];
        let mv_t = named(p_ast, DeclKind::CXXRecord, "T")
            .into_iter()
            .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
            .unwrap();
        let mv_split = named(p_ast, DeclKind::Function, "split_fn")[1];
        let mv_box = named(p_ast, DeclKind::CXXRecord, "Box")[0];
        let m_open = find_ns_openings(p_ast, "M");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
        let edit = build_multi_move_edit(p_ast, p_sm, &main, &[mv_t, mv_box, mv_split], paste_at);

        let file_ident = kiln_ast::exact_map::file_identity_of_path(&main);
        let orig_bytes = std::fs::read(&main).unwrap();
        let (edited_bytes, sorted_reps) = kiln_ast::exact_map::validate_and_apply_replacements(
            &orig_bytes,
            &edit.file_edits[0].replacements,
        )
        .unwrap();
        let resolved_edits = vec![kiln_ast::exact_map::ResolvedFileEdit {
            file: file_ident.clone(),
            replacements: sorted_reps,
        }];
        let resolved_moves: Vec<kiln_ast::exact_map::ResolvedMove> = edit
            .moves
            .iter()
            .map(|m| kiln_ast::exact_map::ResolvedMove {
                decl: m.decl,
                target_file: file_ident.clone(),
                target_start: m.target_start,
                target_end: m.target_end,
            })
            .collect();

        let mut ov = kiln_source::Overlay::new();
        ov.write(&main, Arc::from(edited_bytes)).unwrap();
        let mut o2 = opts_with_extents();
        o2.overlay = Some(Arc::new(ov));

        run_front_end("kiln++", &cl, o2, |fe_prime| {
            let (n_ast, n_sm) = (fe_prime.ast, fe_prime.sm);
            let mut hooks_list = vec![
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: false,
                    permute_proposers: false,
                    proposer_seed: None,
                },
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: true,
                    permute_proposers: false,
                    proposer_seed: None,
                },
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: false,
                    permute_proposers: true,
                    proposer_seed: None,
                },
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: true,
                    permute_proposers: true,
                    proposer_seed: None,
                },
            ];
            for seed in 0..12u64 {
                hooks_list.push(kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: seed % 2 == 1,
                    permute_proposers: false,
                    proposer_seed: Some(seed),
                });
            }
            let (base_map, base_stats) = DeclMap::build_with_hooks_and_stats(
                p_ast,
                p_sm,
                n_ast,
                n_sm,
                &resolved_edits,
                &resolved_moves,
                hooks_list[0],
            );
            base_map.verify_invariants(p_ast, n_ast).expect("base invariants");
            let base_canon = base_map.to_canonical_string();
            assert!(base_stats.sweeps >= 2 && base_stats.entity_rounds >= 1);

            for hooks in &hooks_list[1..] {
                let (m, _stats) = DeclMap::build_with_hooks_and_stats(
                    p_ast,
                    p_sm,
                    n_ast,
                    n_sm,
                    &resolved_edits,
                    &resolved_moves,
                    *hooks,
                );
                m.verify_invariants(p_ast, n_ast).expect("hook invariants");
                assert_eq!(
                    m.to_canonical_string(),
                    base_canon,
                    "DeclMap MUST be byte-identical under hooks={hooks:?}"
                );
            }
        })
        .unwrap();
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// M1 fix verification + Review L4 perf probe: verifies K explicit moves map
/// cleanly and scale near-linearly (fast CI run for K = 40, 160).
#[test]
fn stage1_perf_many_moves_scaling() {
    run_many_moves_scaling(&[40, 160]);
}

/// Heavy r4 perf probe (Review L4): run with `--ignored --nocapture`.
#[test]
#[ignore = "heavy K-moves scaling perf probe; run with --ignored --nocapture"]
fn perf_many_moves_scaling_heavy() {
    run_many_moves_scaling(&[250, 1000, 4000]);
}

fn run_many_moves_scaling(ks: &[usize]) {
    for &k in ks {
        let dir = Scratch::new("perf-k-moves");
        let lines: Vec<String> =
            (0..k).map(|i| format!("struct S{i} {{ int a; void m(int); }};")).collect();
        let block: String = lines.iter().flat_map(|l| [l.as_str(), "\n"]).collect();
        let head = "namespace A {\n";
        let code = format!("{head}{block}}}\nnamespace B {{\n}}\n");
        let main = dir.write("t.cpp", &code);
        let del_s = head.len();
        let del_e = del_s + block.len();
        let paste_at = code.find("namespace B {\n").unwrap() + "namespace B {\n".len();
        let base = paste_at - block.len();
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let mut moves = Vec::with_capacity(k);
            let mut off = 0usize;
            for l in &lines {
                let s = del_s + off;
                let d = decl_at(p_ast, p_sm, u32_of(s), u32_of(s + l.len()), DeclKind::CXXRecord);
                moves.push(MovedDecl {
                    decl: d,
                    target_file: main.clone(),
                    target_start: u32_of(base + off),
                    target_end: u32_of(base + off + l.len()),
                });
                off += l.len() + 1;
            }
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![
                        TextReplacement::delete(u32_of(del_s), u32_of(del_e)),
                        TextReplacement::insert(u32_of(paste_at), block.clone()),
                    ],
                }],
                moves,
                paste_floor: None,
            };
            let t0 = std::time::Instant::now();
            let out = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |un| {
                    un.decl_map.verify_invariants(p_ast, un.front_end.ast).expect("invariants");
                    (un.decl_map.mapped_len(), un.decl_map.unmapped_len())
                },
            )
            .unwrap();
            let total = t0.elapsed();
            assert_eq!(out.report.errors, 0);
            let (mapped, unmapped) = out.report.value.unwrap();
            assert!(mapped >= k * 3, "expected all moved structs + members to map");
            eprintln!("perf_many_moves k={k} mapped={mapped} unmapped={unmapped} wall={total:?}");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

// ===========================================================================
// Part 7: Stage 2 Input Drift Attack List (§4, §6 Stage 2: D1-D6)
// ===========================================================================

#[test]
fn stage2_attack_lookup_log_disabled_refused() {
    let dir = Scratch::new("s2-no-log");
    let code = "namespace A { int x = 1; }\nnamespace B {}\n";
    let main = dir.write("m.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let mut no_log = FrontEndOptions::default();
    no_log.decl_extents = true;
    no_log.record_lookups = false;

    let r = run_front_end("kiln++", &cl, no_log, |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        assert!(!cfg.has_lookup_log());
        let edit = ExactPathEdit::default();
        let err =
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("P without record_lookups MUST be refused (never silent pass)");
        assert!(
            matches!(err, ExactPathError::LookupLogDisabled),
            "expected LookupLogDisabled, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

#[test]
fn stage2_attack_include_next_quoted_includer_and_forced_include_shadowing() {
    // 1. Shadowing through `#include_next`.
    {
        let dir = Scratch::new("s2-inc-next");
        let (d1, d2, d3) = (dir.0.join("d1"), dir.0.join("d2"), dir.0.join("d3"));
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::create_dir_all(&d3).unwrap();
        std::fs::write(d1.join("h.h"), "#include_next <h.h>\n").unwrap();
        std::fs::write(d3.join("h.h"), "typedef int T;\n").unwrap();
        let code = "#include <h.h>\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let extra = vec![
            format!("-I{}", d1.display()),
            format!("-I{}", d2.display()),
            format!("-I{}", d3.display()),
        ];
        let shadow = d2.join("h.h");
        let res = run_drift_probe("inc-next", &main, code, &extra, || {
            std::fs::write(&shadow, "typedef long T;\n").unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "#include_next shadowing must be refused with InputDrift, got {res:?}"
        );
    }

    // 2. New file beside the includer shadowing a quoted `#include "h.h"` from `-I`.
    {
        let dir = Scratch::new("s2-includer-shadow");
        let inc_dir = dir.0.join("inc");
        std::fs::create_dir_all(&inc_dir).unwrap();
        std::fs::write(inc_dir.join("h.h"), "typedef int T;\n").unwrap();
        let code = "#include \"h.h\"\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let extra = vec![format!("-I{}", inc_dir.display())];
        let beside = dir.0.join("h.h");
        let res = run_drift_probe("includer-shadow", &main, code, &extra, || {
            std::fs::write(&beside, "typedef long T;\n").unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "new file beside includer must be refused with InputDrift, got {res:?}"
        );
    }

    // 3. Forced include (`-include forced.h`) shadowed in an earlier `-I` dir.
    {
        let dir = Scratch::new("s2-forced-inc");
        let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::write(d2.join("forced.h"), "typedef int T;\n").unwrap();
        let code = "void f(T);\nnamespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let extra = vec![
            format!("-I{}", d1.display()),
            format!("-I{}", d2.display()),
            "-include".into(),
            "forced.h".into(),
        ];
        let shadow = d1.join("forced.h");
        let res = run_drift_probe("forced-inc", &main, code, &extra, || {
            std::fs::write(&shadow, "typedef long T;\n").unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "forced -include shadowing must be refused with InputDrift, got {res:?}"
        );
    }
}

#[test]
fn stage2_attack_hardlink_symlink_probed_file_and_case_collision() {
    // 1. Hard link giving the SAME inode under a different path in an earlier `-I` dir.
    {
        let dir = Scratch::new("s2-hardlink");
        let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        let orig = d2.join("h.h");
        std::fs::write(&orig, "typedef int T;\n").unwrap();
        let code = "#include <h.h>\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let extra = vec![format!("-I{}", d1.display()), format!("-I{}", d2.display())];
        let link = d1.join("h.h");
        let res = run_drift_probe("hardlink-shadow", &main, code, &extra, || {
            std::fs::hard_link(&orig, &link).unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "hard-link shadowing (same inode, new path) must be refused with InputDrift, got {res:?}"
        );
    }

    // 2. Symlink retargeted to a different inode with IDENTICAL bytes -> caught by D2 identity!
    #[cfg(unix)]
    {
        let dir = Scratch::new("s2-symlink");
        let real1 = dir.write("real1.h", "typedef int T;\n");
        let real2 = dir.write("real2.h", "typedef int T;\n");
        let link = dir.0.join("link.h");
        std::os::unix::fs::symlink(&real1, &link).unwrap();
        let code = "#include \"link.h\"\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let res = run_drift_probe("symlink-retarget", &main, code, &[], || {
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&real2, &link).unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "symlink retargeted to new inode must be refused with InputDrift, got {res:?}"
        );
    }

    // 3. File P only probed (`__has_include` without entering) that disappears!
    {
        let dir = Scratch::new("s2-probed-gone");
        let probed = dir.write("probe_only.h", "int unused = 0;\n");
        let code = concat!(
            "#if __has_include(\"probe_only.h\")\n",
            "int have_it = 1;\n",
            "#else\n",
            "int have_it = 0;\n",
            "#endif\n",
            "namespace A { int x; }\nnamespace B {}\n",
        );
        let main = dir.write("m.cpp", code);
        let res = run_drift_probe("probed-gone", &main, code, &[], || {
            std::fs::remove_file(&probed).unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "disappearing probe-only file must be refused with InputDrift, got {res:?}"
        );
    }

    // 4. Case-insensitive name collision / miss-cache interaction:
    //    Multiple misses populate the ASCII-lowercased directory listing cache.
    //    Adding a different-case sibling `H.h` when `h.h` is missing does not
    //    falsely drift on case-sensitive Linux, whereas adding `h.h` after
    //    misses (even via overlay) defeats the miss cache and IS refused!
    {
        let dir = Scratch::new("s2-case-miss-cache");
        let (d1, d2) = (dir.0.join("d1"), dir.0.join("d2"));
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        for name in ["m1.h", "m2.h", "m3.h", "m4.h", "m5.h", "target.h"] {
            std::fs::write(d2.join(name), "\n").unwrap();
        }
        let code = concat!(
            "#include <m1.h>\n#include <m2.h>\n#include <m3.h>\n#include <m4.h>\n#include <m5.h>\n",
            "#include <target.h>\n",
            "namespace A { int x; }\nnamespace B {}\n",
        );
        let main = dir.write("m.cpp", code);
        let extra = vec![format!("-I{}", d1.display()), format!("-I{}", d2.display())];

        // 4a. Adding `TARGET.h` in `d1` (case-sensitive Linux): `target.h` still
        //     resolves in `d2`, no false drift!
        let upper = d1.join("TARGET.h");
        let ok_res = run_drift_probe("case-sibling-ok", &main, code, &extra, || {
            std::fs::write(&upper, "typedef double Bad;\n").unwrap();
            None
        });
        assert!(
            ok_res.is_ok(),
            "unrelated case sibling TARGET.h on case-sensitive FS should not drift: {ok_res:?}"
        );

        // 4b. Adding `target.h` via overlay in `d1` defeats the miss cache -> InputDrift!
        let exact_shadow = d1.join("target.h");
        let drift_res = run_drift_probe("miss-cache-defeated-overlay", &main, code, &extra, || {
            let mut ov = kiln_source::Overlay::new();
            ov.create(&exact_shadow, Arc::from(&b"typedef long Shadow;\n"[..])).unwrap();
            Some(Arc::new(ov))
        });
        assert!(
            matches!(drift_res, Err(ExactPathError::InputDrift { .. })),
            "overlay entry defeating directory miss cache must be refused with InputDrift, got {drift_res:?}"
        );
    }
}

#[test]
fn stage2_attack_overlay_removes_unedited_file() {
    // 1. Base overlay removes an unedited header loaded by P -> InputDrift.
    {
        let dir = Scratch::new("s2-ov-rem-hdr");
        let hdr = dir.write("keep.h", "typedef int T;\n");
        let code = "#include \"keep.h\"\nvoid f(T);\nnamespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let res = run_drift_probe("ov-remove-hdr", &main, code, &[], || {
            let mut ov = kiln_source::Overlay::new();
            ov.remove(&hdr).unwrap();
            Some(Arc::new(ov))
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "overlay removing unedited header must be refused with InputDrift, got {res:?}"
        );
    }

    // 2. Base overlay removes the unedited main file itself (zero file_edits) -> InputDrift.
    {
        let dir = Scratch::new("s2-ov-rem-main");
        let code = "namespace A { int x; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let mut ov = kiln_source::Overlay::new();
            ov.remove(&main).unwrap();
            let mut o2 = opts_with_extents();
            o2.overlay = Some(Arc::new(ov));
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                o2,
                &ExactPathEdit::default(),
                |_| (),
            )
            .expect_err("overlay removing unedited main file must be refused");
            assert!(
                matches!(err, ExactPathError::InputDrift { .. }),
                "expected InputDrift when overlay removes main file, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

#[test]
fn stage2_attack_embed_limit_offset_and_empty_vs_nonempty() {
    // 1. `#embed` with `limit`/`offset`: changing bytes in the embedded resource
    //    (even outside the sliced window!) drifts `Content` -> InputDrift (D3).
    {
        let dir = Scratch::new("s2-embed-lim-off");
        let blob = dir.write("data.bin", "ABCDEF");
        let code = concat!(
            "constexpr unsigned char k[] = {\n",
            "#embed \"data.bin\" limit(2) clang::offset(1)\n",
            "};\n",
            "namespace A { int x; }\nnamespace B {}\n",
        );
        let main = dir.write("m.cpp", code);
        let res =
            run_drift_probe("embed-limit-offset", &main, code, &["-std=c++26".into()], || {
                // Change byte 5 (outside offset=1, limit=2 window!): full resource digest still changes!
                std::fs::write(&blob, "ABCDEZ").unwrap();
                None
            });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "#embed with limit/offset resource drift must be refused with InputDrift, got {res:?}"
        );
    }

    // 2. `__has_embed` of an EMPTY vs NON-EMPTY resource -> InputDrift (D3)!
    {
        let dir = Scratch::new("s2-has-embed-empty");
        let blob = dir.write("res.bin", "");
        let code = concat!(
            "#if __has_embed(\"res.bin\") == __STDC_EMBED_EMPTY__\n",
            "typedef int T;\n",
            "#else\n",
            "typedef long T;\n",
            "#endif\n",
            "void f(T);\n",
            "namespace A { int x; }\nnamespace B {}\n",
        );
        let main = dir.write("m.cpp", code);
        let res = run_drift_probe("has-embed-empty-to-nonempty", &main, code, &[], || {
            std::fs::write(&blob, "nonempty").unwrap();
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "__has_embed empty -> non-empty must be refused with InputDrift, got {res:?}"
        );
    }
}

#[test]
fn stage2_attack_module_prebuilt_appearing_and_load_time_swap() {
    let kiln_bin = env!("CARGO_BIN_EXE_kiln");

    // 1. Module file appearing in `-fprebuilt-module-path` between P and P':
    //    P probes `<prebuilt>/PreMod.pcm` (miss) and falls back to `PreMod.cppm`;
    //    P' sees newly created `PreMod.pcm` -> refused by D1 (LookupForm::Module) + D4!
    {
        let dir = Scratch::new("s2-prebuilt-appear");
        let prebuilt = dir.0.join("prebuilt");
        std::fs::create_dir_all(&prebuilt).unwrap();
        let mod_src = prebuilt.join("PreMod.cppm");
        std::fs::write(&mod_src, "export module PreMod;\nexport int pm(int x) { return x; }\n")
            .unwrap();
        let code = "import PreMod;\nnamespace A { int x = 1; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let pcm = prebuilt.join("PreMod.pcm");
        let extra = vec![format!("-fprebuilt-module-path={}", prebuilt.display())];
        let res = run_drift_probe("prebuilt-appear", &main, code, &extra, || {
            let out = std::process::Command::new(kiln_bin)
                .args([
                    "-std=c++20",
                    "--precompile",
                    mod_src.to_str().unwrap(),
                    "-o",
                    pcm.to_str().unwrap(),
                ])
                .output()
                .expect("precompile PreMod.pcm");
            assert!(
                out.status.success(),
                "precompile failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "module file appearing in prebuilt path must be refused with InputDrift, got {res:?}"
        );
    }

    // 2. Module file swapped on disk between P and P' (verified via load-time
    //    `(size, digest)` recorded directly in `ModState::loaded_bmis` with zero
    //    second disk read!).
    {
        let dir = Scratch::new("s2-bmi-swap");
        let mod_src = dir.0.join("SwapMod.cppm");
        let pcm = dir.0.join("SwapMod.pcm");
        std::fs::write(&mod_src, "export module SwapMod;\nexport int sm(int x) { return x; }\n")
            .unwrap();
        let out1 = std::process::Command::new(kiln_bin)
            .args([
                "-std=c++20",
                "--precompile",
                mod_src.to_str().unwrap(),
                "-o",
                pcm.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(out1.status.success());

        let code = "import SwapMod;\nnamespace A { int x = 1; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let extra = vec![format!("-fmodule-file=SwapMod={}", pcm.display())];
        let res = run_drift_probe("bmi-swap", &main, code, &extra, || {
            std::fs::write(
                &mod_src,
                "export module SwapMod;\nexport long sm(long x) { return x; }\n",
            )
            .unwrap();
            let out2 = std::process::Command::new(kiln_bin)
                .args([
                    "-std=c++20",
                    "--precompile",
                    mod_src.to_str().unwrap(),
                    "-o",
                    pcm.to_str().unwrap(),
                ])
                .output()
                .unwrap();
            assert!(out2.status.success());
            None
        });
        assert!(
            matches!(res, Err(ExactPathError::InputDrift { .. })),
            "swapped BMI must be refused by load-time digest (D4), got {res:?}"
        );
    }
}

#[test]
fn stage2_attack_response_file_and_env_var_drift() {
    // 1. Changed `@response.rsp` between P and P' -> ConfigMismatch.
    {
        let dir = Scratch::new("s2-rsp-change");
        let rsp = dir.write("flags.rsp", "-DVAL=1\n");
        let code = "int v = VAL;\nnamespace A { int x = 1; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let cl = vec![
            "-fsyntax-only".to_owned(),
            "-std=c++20".to_owned(),
            format!("@{}", rsp.display()),
            main.to_str().unwrap().to_owned(),
        ];
        let mut o = opts_with_extents();
        o.response_files = true;
        let r = run_front_end("kiln++", &cl, o, |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            std::fs::write(&rsp, "-DVAL=2\n").unwrap();
            let mut o2 = opts_with_extents();
            o2.response_files = true;
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                o2,
                &ExactPathEdit::default(),
                |_| (),
            )
            .expect_err("changed response file must be refused");
            assert!(
                matches!(err, ExactPathError::ConfigMismatch { .. }),
                "expected ConfigMismatch for changed response file, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 2. Changed environment variable (`CPLUS_INCLUDE_PATH`) -> ConfigMismatch.
    {
        let dir = Scratch::new("s2-env-change");
        let extra_inc = dir.0.join("inc");
        std::fs::create_dir_all(&extra_inc).unwrap();
        let code = "namespace A { int x = 1; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let mut o2 = opts_with_extents();
            o2.environment = kiln_driver::env::Environment::fixed([(
                "CPLUS_INCLUDE_PATH",
                extra_inc.as_os_str().to_os_string(),
            )]);
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                o2,
                &ExactPathEdit::default(),
                |_| (),
            )
            .expect_err("changed environment variable must be refused");
            assert!(
                matches!(err, ExactPathError::ConfigMismatch { .. }),
                "expected ConfigMismatch for changed env var, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

#[test]
fn stage2_attack_clock_date_time_and_timestamp_d5() {
    // 1. `__DATE__` and `__TIME__`: injecting P's captured instant into P' keeps
    //    `__DATE__` / `__TIME__` identical in P' even when the wall clock differs.
    {
        let dir = Scratch::new("s2-date-time");
        let code = concat!(
            "constexpr const char* kDate = __DATE__;\n",
            "constexpr const char* kTime = __TIME__;\n",
            "namespace A { int x = 1; }\nnamespace B {}\n",
        );
        let main = dir.write("m.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let p_dt = fe.pp.date_time().expect("P expanded __DATE__/__TIME__").clone();
            let mut cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let b_open = find_ns_openings(p_ast, "B");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_open, true);
            let edit = build_move_edit(p_ast, p_sm, &main, x, paste_at);

            // 1a. Normal run: P' receives P's exact captured (date, time).
            let ok =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert_eq!(
                        u.front_end.pp.date_time(),
                        Some(&p_dt),
                        "P' must receive P's exact __DATE__/__TIME__"
                    );
                })
                .unwrap();
            assert_eq!(ok.report.errors, 0);

            // 1b. Deterministically prove clock injection by overriding the
            //     captured instant on `cfg` to a distinct date/time: P' MUST
            //     expand that exact injected instant!
            cfg.override_date_time_for_test("Jan  1 2001", "01:02:03");
            let injected =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert_eq!(
                        u.front_end.pp.date_time(),
                        Some(&("Jan  1 2001".to_owned(), "01:02:03".to_owned())),
                        "P' must use injected fixed_date_time"
                    );
                })
                .unwrap();
            assert_eq!(injected.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 2. `__TIMESTAMP__` expanded in an EDITED file -> refused with InputDrift (D5)!
    {
        let dir = Scratch::new("s2-timestamp-edited");
        let code = concat!(
            "constexpr const char* kTs = __TIMESTAMP__;\n",
            "namespace A { int x = 1; }\nnamespace B {}\n",
        );
        let main = dir.write("m.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let b_open = find_ns_openings(p_ast, "B");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_open, true);
            let edit = build_move_edit(p_ast, p_sm, &main, x, paste_at);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("__TIMESTAMP__ in edited file must be refused");
            assert!(
                matches!(err, ExactPathError::InputDrift { .. }),
                "expected InputDrift for __TIMESTAMP__ in edited file, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 3. Control: `__TIMESTAMP__` only in an UNEDITED header (not in file_edits) -> succeeds!
    {
        let dir = Scratch::new("s2-timestamp-unedited");
        let _hdr = dir.write("ts.h", "constexpr const char* kHdrTs = __TIMESTAMP__;\n");
        let code = "#include \"ts.h\"\nnamespace A { int x = 1; }\nnamespace B {}\n";
        let main = dir.write("m.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let b_open = find_ns_openings(p_ast, "B");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_open, true);
            let edit = build_move_edit(p_ast, p_sm, &main, x, paste_at);
            let ok =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(x).is_some());
                })
                .expect("__TIMESTAMP__ in unedited header must succeed");
            assert_eq!(ok.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

#[test]
fn stage2_attack_directives_in_edits_and_moves_d6() {
    let dir = Scratch::new("s2-d6-directives");
    let _extra = dir.write("extra.h", "int from_extra = 1;\n");
    let code = concat!(
        "#define KEEP_MACRO 1\n",
        "namespace A {\n",
        "int has_dir() {\n",
        "#ifdef KEEP_MACRO\n",
        "  return 1;\n",
        "#else\n",
        "  return 2;\n",
        "#endif\n",
        "}\n",
        "const char* has_hash_in_str() {\n",
        "  // #include <not-a-directive>\n",
        "  /*\n#define NOT_A_DIRECTIVE 1\n*/\n",
        "  const char* a = \"#include <in-str>\";\n",
        "  const char* b = R\"(\n#define IN_RAW 1\n)\";\n",
        "  int n = 1'000;\n",
        "  return n ? a : b;\n",
        "}\n",
        "}\n",
        "namespace B {\n}\n",
    );
    let main = dir.write("m.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let b_open = find_ns_openings(p_ast, "B");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &b_open, true);

        // 1. Edit inserting `#include "extra.h"\n` -> refused with InvalidMove (D6).
        let add_inc_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(0, "#include \"extra.h\"\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err1 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &add_inc_edit,
            |_| (),
        )
        .expect_err("edit inserting #include must be refused");
        assert!(
            matches!(err1, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for inserted #include, got {err1:?}"
        );

        // 2. Edit inserting digraph `%:define DIG 1\n` -> refused with InvalidMove (D6).
        let add_digraph_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(0, "%:define DIG 1\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err2 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &add_digraph_edit,
            |_| (),
        )
        .expect_err("edit inserting digraph directive must be refused");
        assert!(
            matches!(err2, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for inserted digraph directive, got {err2:?}"
        );

        // 3. Edit removing `#define KEEP_MACRO 1\n` -> refused with InvalidMove (D6).
        let del_def_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::delete(
                    0,
                    u32_of("#define KEEP_MACRO 1\n".len()),
                )],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err3 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &del_def_edit,
            |_| (),
        )
        .expect_err("edit removing #define must be refused");
        assert!(
            matches!(err3, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for removed #define, got {err3:?}"
        );

        // 4. Moved declaration containing `#ifdef` inside its body -> refused
        //    with `InvalidMove { decl: has_dir, .. }` (D6)!
        let has_dir = named(p_ast, DeclKind::Function, "has_dir")[0];
        let move_dir_edit = build_move_edit(p_ast, p_sm, &main, has_dir, paste_at);
        let err4 = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &move_dir_edit,
            |_| (),
        )
        .expect_err("moved decl with #ifdef inside must be refused");
        assert!(
            matches!(err4, ExactPathError::InvalidMove { decl, .. } if decl == has_dir),
            "expected InvalidMove naming has_dir ({has_dir:?}), got {err4:?}"
        );

        // 5. Negative control: moving a decl whose body contains `#` inside
        //    strings, raw strings, comments, and C++14 digit separators MUST SUCCEED!
        let has_str = named(p_ast, DeclKind::Function, "has_hash_in_str")[0];
        let move_str_edit = build_move_edit(p_ast, p_sm, &main, has_str, paste_at);
        let ok = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &move_str_edit,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).expect("invariants");
                assert!(
                    u.decl_map.get(has_str).is_some(),
                    "hash in string/raw-string/comment must NOT be rejected as directive"
                );
            },
        )
        .expect("hash in string/raw-string/comment must succeed");
        assert_eq!(ok.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ===========================================================================
// Part 8: Stage-1 Review Regression Tests (HIGH #1, M1, M2, M3, LOWs)
// ===========================================================================

/// Stage-1 review HIGH #1: an EXISTING macro-made header namespace (such as
/// libstdc++'s `_GLIBCXX_BEGIN_NAMESPACE_CXX11`) before the paste floor is NOT
/// a new namespace opening in P' and MUST NOT trigger `NewNamespaceBeforeFloor`!
#[test]
fn stage1_review_floor_unmapped_header_ns_is_not_new() {
    let dir = Scratch::new("s1-rev-floor-macro-ns");
    let _hdr = dir.write(
        "h.h",
        "#define BEGIN_NS namespace macro_ns {\n#define END_NS }\nBEGIN_NS\nint hx;\nEND_NS\n",
    );
    let code =
        "#include \"h.h\"\nint floor_decl;\nnamespace N {\nstruct T {};\n}\nnamespace M {\n}\n";
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let t = named(p_ast, DeclKind::CXXRecord, "T")[0];
        let floor = named(p_ast, DeclKind::Var, "floor_decl")[0];
        let m_open = find_ns_openings(p_ast, "M");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
        let mut edit = build_move_edit(p_ast, p_sm, &main, t, paste_at);
        edit.paste_floor = Some(floor);

        let ok =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).expect("invariants");
                assert!(u.decl_map.get(t).is_some(), "moved T must map");
                assert!(u.decl_map.get(floor).is_some(), "floor_decl must map");
            })
            .expect(
                "existing unmapped macro-made header namespace before floor must NOT be refused",
            );
        assert_eq!(ok.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-1 review M2: `validate_paste_floor_in_p_prime` MUST fail CLOSED with
/// `FloorViolation::FloorUnlocated` when the floor declaration's file/inclusion
/// instance is dropped or cannot be uniquely located in P' (never `Ok(())`!).
#[test]
fn stage1_review_floor_unlocated_fails_closed() {
    let dir = Scratch::new("s1-rev-floor-dropped");
    let _hdr = dir.write("h.h", "int floor_decl;\n");
    let code_p = "#include \"h.h\"\nnamespace N {\nstruct T {};\n}\nnamespace M {\n}\n";
    let code_pp = "namespace N {\n}\nnamespace M {\nstruct T {};\n}\n";
    let main = dir.write("t.cpp", code_p);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe_p| {
        let (p_ast, p_sm) = (fe_p.ast, fe_p.sm);
        let floor = named(p_ast, DeclKind::Var, "floor_decl")[0];
        let mut ov = kiln_source::Overlay::new();
        ov.write(&main, Arc::from(code_pp.as_bytes())).unwrap();
        let mut o2 = opts_with_extents();
        o2.overlay = Some(Arc::new(ov));
        run_front_end("kiln++", &cl, o2, |fe_pp| {
            let dm = DeclMap::build(p_ast, p_sm, fe_pp.ast, fe_pp.sm, &[], &[]);
            let err = kiln_ast::exact_map::validate_paste_floor_in_p_prime(
                p_ast,
                p_sm,
                fe_pp.ast,
                fe_pp.sm,
                &dm,
                &[],
                &[],
                floor,
            )
            .expect_err("dropped floor header MUST fail closed with FloorUnlocated");
            assert_eq!(err, FloorViolation::FloorUnlocated { floor });
        })
        .unwrap();
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-1 review M1: strict existential monotonicity of `I-sig` guarantees
/// exact byte-identical `DeclMap` across forward sweep, reverse sweep, and
/// permuted proposers even under a transient redeclaration split!
#[test]
fn stage1_review_order_independence_transient_split() {
    let dir = Scratch::new("s1-rev-order-split");
    let code = concat!(
        "struct T {};\n",
        "namespace N {\n",
        "void f(::T);\n",
        "void f(T);\n",
        "}\n",
        "template<void (*)(::T)> struct H {};\n",
        "H<&N::f> h;\n",
        "namespace Src {\n",
        "struct T {};\n",
        "}\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let src_ns = find_ns_openings(p_ast, "Src")[0];
        let src_t = named(p_ast, DeclKind::CXXRecord, "T")
            .into_iter()
            .find(|&d| p_ast.enclosing_namespace(d) == src_ns)
            .unwrap();
        let n_open = find_ns_openings(p_ast, "N");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &n_open, true);
        let edit = build_move_edit(p_ast, p_sm, &main, src_t, paste_at);

        let file_ident = kiln_ast::exact_map::file_identity_of_path(&main);
        let orig_bytes = std::fs::read(&main).unwrap();
        let (edited_bytes, sorted_reps) = kiln_ast::exact_map::validate_and_apply_replacements(
            &orig_bytes,
            &edit.file_edits[0].replacements,
        )
        .unwrap();
        let resolved_edits = vec![kiln_ast::exact_map::ResolvedFileEdit {
            file: file_ident.clone(),
            replacements: sorted_reps,
        }];
        let resolved_moves: Vec<kiln_ast::exact_map::ResolvedMove> = edit
            .moves
            .iter()
            .map(|m| kiln_ast::exact_map::ResolvedMove {
                decl: m.decl,
                target_file: file_ident.clone(),
                target_start: m.target_start,
                target_end: m.target_end,
            })
            .collect();
        let moves_set: BTreeSet<DeclId> = [src_t].into_iter().collect();

        let mut ov = kiln_source::Overlay::new();
        ov.write(&main, Arc::from(edited_bytes)).unwrap();
        let mut o2 = opts_with_extents();
        o2.overlay = Some(Arc::new(ov));
        run_front_end("kiln++", &cl, o2, |fe_prime| {
            let (n_ast, n_sm) = (fe_prime.ast, fe_prime.sm);
            let mut base_canon: Option<String> = None;
            let h_var = named(p_ast, DeclKind::Var, "h")[0];
            let fs = named(p_ast, DeclKind::Function, "f");
            assert_eq!(fs.len(), 2);

            let mut all_hooks = vec![
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: false,
                    permute_proposers: false,
                    proposer_seed: None,
                },
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: true,
                    permute_proposers: false,
                    proposer_seed: None,
                },
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: false,
                    permute_proposers: true,
                    proposer_seed: None,
                },
                kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: true,
                    permute_proposers: true,
                    proposer_seed: None,
                },
            ];
            for seed in 0..12u64 {
                all_hooks.push(kiln_ast::exact_map::BuildTestHooks {
                    reverse_sweep: seed % 2 == 1,
                    permute_proposers: false,
                    proposer_seed: Some(seed),
                });
            }
            for hooks in all_hooks {
                let (m, _stats) = DeclMap::build_with_hooks_and_stats(
                    p_ast,
                    p_sm,
                    n_ast,
                    n_sm,
                    &resolved_edits,
                    &resolved_moves,
                    hooks,
                );
                m.verify_invariants(p_ast, n_ast).expect("invariants");
                assert!(
                    check_decl_map_oracle(p_ast, n_ast, n_sm, &m, &moves_set).is_empty(),
                    "0 oracle findings required under {hooks:?}"
                );
                // r1 = f(::T) and h = H<&N::f> MUST stay mapped in EVERY sweep order,
                // while r2 = f(T) (now f(N::T)) MUST be rejected as SignatureChanged!
                assert!(m.get(fs[0]).is_some(), "f(::T) must map ({hooks:?})");
                assert_eq!(
                    m.unmapped_reason(fs[1]),
                    Some(UnmappedReason::SignatureChanged),
                    "rebound f(T) must be SignatureChanged ({hooks:?})"
                );
                assert!(m.get(h_var).is_some(), "H<&N::f> h must map ({hooks:?})");

                let c = m.to_canonical_string();
                if let Some(prev) = &base_canon {
                    assert_eq!(
                        &c, prev,
                        "DeclMap MUST be byte-identical across sweep/proposer orders ({hooks:?})"
                    );
                } else {
                    base_canon = Some(c);
                }
            }
        })
        .unwrap();
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-1 review M3 (client condition-3 harness case): moving `N::val` out
/// rebinds a name inside BOTH a default argument (`void u(int x = val);`) AND
/// an enumerator initializer (`enum E { k = val };`) of UNMOVED declarations.
/// Under Stage 1/2 (Tier 3 rule), both stay mapped with 0 oracle findings.
#[test]
fn stage1_review_tier3_default_arg_and_enumerator_rebind_on_unmoved() {
    let code = concat!(
        "constexpr int val = 1;\n",
        "namespace N {\n",
        "constexpr int val = 2;\n",
        "void u(int x = val);\n",
        "enum E { k = val };\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    run_stage1_case(
        "tier3-defarg-enumerator-unmoved",
        code,
        |p_ast, p_sm, main| {
            let n_ns = find_ns_openings(p_ast, "N")[0];
            let n_val = named(p_ast, DeclKind::Var, "val")
                .into_iter()
                .find(|&d| p_ast.enclosing_namespace(d) == n_ns)
                .unwrap();
            let m_open = find_ns_openings(p_ast, "M");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);
            build_move_edit(p_ast, p_sm, main, n_val, paste_at)
        },
        |p_ast, _, map| {
            let u_fn = named(p_ast, DeclKind::Function, "u")[0];
            let e_enum = named(p_ast, DeclKind::Enum, "E")[0];
            let k_enum = named(p_ast, DeclKind::EnumConstant, "k")[0];
            // STAGE-H: `u`'s unevaluated default argument stays mapped here until
            // written-ref projection checks it; under r7 `R-equal` + stored-value
            // comparison, `E` is evicted as `ReferentUnmapped(ConstantValue)` because
            // its enumerator `k` changed value from `2` to `1`, cascading `OwnerUnmapped`
            // to `k`.
            assert!(
                map.get(u_fn).is_some(),
                "Tier 3: unmoved decl with rebound default argument stays mapped in Stage 1/2"
            );
            assert!(
                matches!(
                    map.unmapped_reason(e_enum),
                    Some(UnmappedReason::ReferentUnmapped {
                        read: kiln_ast::exact_map::ReferentReadKind::ConstantValue,
                        ..
                    })
                ),
                "r7: enum `E` whose enumerator value changed (2 -> 1) is evicted: {:?}",
                map.unmapped_reason(e_enum)
            );
            assert_eq!(
                map.unmapped_reason(k_enum),
                Some(UnmappedReason::OwnerUnmapped),
                "r7: enumerator `k` cascades OwnerUnmapped from evicted enum `E`"
            );
        },
    );
}

/// Stage-1 review LOWs:
/// 1. Macro-made `extern "C"` `LinkageSpec` (`__BEGIN_DECLS`) does NOT cascade
///    `OwnerUnmapped` to declarations inside it, while moving a function OUT of
///    `extern "C"` into C++ linkage IS rejected as `SignatureChanged`.
/// 2. `CXXPseudoDestructorExpr` (`noexcept(declval<T&>().~T())`) certifies!
#[test]
fn stage1_review_extern_c_macro_wrapper_and_pseudo_destructor() {
    let dir = Scratch::new("s1-rev-extern-c-pseudo-dtor");
    let _hdr = dir.write(
        "c_hdr.h",
        concat!(
            "#define BEGIN_C extern \"C\" {\n",
            "#define END_C }\n",
            "BEGIN_C\n",
            "int c_lib_fn(int);\n",
            "END_C\n",
        ),
    );
    let code = concat!(
        "#include \"c_hdr.h\"\n",
        "template<class T> T& declval_ref() noexcept;\n",
        "template<class T> void destroy_at_like(T* p) noexcept(noexcept(declval_ref<T&>().~T()));\n",
        "extern \"C\" {\n",
        "void moved_out_of_c(int);\n",
        "}\n",
        "namespace N { int plain_moved = 7; }\n",
        "namespace M {\n",
        "int stay = 1;\n",
        "}\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let c_lib_fn = named(p_ast, DeclKind::Function, "c_lib_fn")[0];
        let destroy_tmpl = named(p_ast, DeclKind::FunctionTemplate, "destroy_at_like")[0];
        let moved_c = named(p_ast, DeclKind::Function, "moved_out_of_c")[0];
        let plain_moved = named(p_ast, DeclKind::Var, "plain_moved")[0];
        let m_open = find_ns_openings(p_ast, "M");
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &m_open, true);

        // 1. Plain move confirms macro-wrapped `extern "C"` header decl and
        //    `CXXPseudoDestructorExpr` template both map cleanly.
        let edit_plain = build_move_edit(p_ast, p_sm, &main, plain_moved, paste_at);
        let moves_set: BTreeSet<DeclId> = [plain_moved].into_iter().collect();
        let ok = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit_plain,
            |u| {
                u.decl_map.verify_invariants(p_ast, u.front_end.ast).expect("invariants");
                assert!(
                    check_decl_map_oracle(
                        p_ast,
                        u.front_end.ast,
                        u.front_end.sm,
                        u.decl_map,
                        &moves_set
                    )
                    .is_empty(),
                    "0 oracle findings"
                );
                // Macro-wrapped `extern "C"` function in header MUST map!
                assert!(
                    u.decl_map.get(c_lib_fn).is_some(),
                    "c_lib_fn inside macro-made extern \"C\" must map, got {:?}",
                    u.decl_map.unmapped_reason(c_lib_fn)
                );
                // Template with `CXXPseudoDestructorExpr` in noexcept MUST map!
                assert!(
                    u.decl_map.get(destroy_tmpl).is_some(),
                    "destroy_at_like with CXXPseudoDestructorExpr must map, got {:?}",
                    u.decl_map.unmapped_reason(destroy_tmpl)
                );
            },
        )
        .unwrap();
        assert_eq!(ok.report.errors, 0);

        // 2. Function moved OUT of `extern "C"` into plain C++ namespace M
        //    refuses under Rule A-chain (`LexicalContextMismatch { LinkageSpec }`).
        let edit_c = build_move_edit(p_ast, p_sm, &main, moved_c, paste_at);
        let err =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit_c, |_| ())
                .expect_err("moving extern \"C\" function out of linkage spec MUST refuse");
        assert!(
            matches!(
                err,
                ExactPathError::InvalidMove {
                    decl,
                    reason: InvalidMoveReason::LexicalContextMismatch {
                        component: LexicalContextComponent::LinkageSpec
                    },
                    ..
                } if decl == moved_c
            ),
            "expected LexicalContextMismatch(LinkageSpec), got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ===========================================================================
// Stage-2 Review Root-Fix Attack Tests (HIGH-1a/1b/1c, HIGH-2, HIGH-3a/3b)
// ===========================================================================

/// Stage-2 review HIGH-1a: adding a trailing `\` to comment lines above a kept
/// `#pragma pack(1)` and `#define V 2` swallows both directives via line
/// splicing. Preprocessor-observed directive sequence comparison MUST refuse
/// with `ExactPathError::InvalidMove`.
#[test]
fn stage2_review_high1a_line_splice_swallows_pragma_and_define() {
    let dir = Scratch::new("s2-rev-high1a-splice");
    let code = concat!(
        "#define V 1\n",
        "// keep pack\n",
        "#pragma pack(1)\n",
        "struct S { char c; int i; };\n",
        "constexpr unsigned sz = sizeof(S);\n",
        "// keep val\n",
        "#define V 2\n",
        "constexpr int val = V;\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);

        // Insert trailing `\` right before `\n` on both `// keep pack` and `// keep val`.
        let p1 = u32_of(code.find("// keep pack\n").unwrap() + "// keep pack".len());
        let p2 = u32_of(code.find("// keep val\n").unwrap() + "// keep val".len());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::insert(p1, "\\"),
                    TextReplacement::insert(p2, "\\"),
                ],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("line-spliced comment swallowing #pragma/#define MUST be refused");
        assert!(
            matches!(err, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for line-spliced directives, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 review HIGH-1b: inserting ` /*` after `int q;` and `*/ ` before
/// `int pad;` hides a kept `#define V 2` inside a block comment.
/// Preprocessor-observed directive sequence comparison MUST refuse with
/// `ExactPathError::InvalidMove`.
#[test]
fn stage2_review_high1b_block_comment_hides_define() {
    let dir = Scratch::new("s2-rev-high1b-comment");
    let code = concat!(
        "#define V 1\n",
        "int q;\n",
        "#define V 2\n",
        "int pad;\n",
        "constexpr int val = V;\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);

        let after_q = u32_of(code.find("int q;").unwrap() + "int q;".len());
        let before_pad = u32_of(code.find("int pad;").unwrap());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::insert(after_q, " /*"),
                    TextReplacement::insert(before_pad, "*/ "),
                ],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("block comment hiding #define MUST be refused");
        assert!(
            matches!(err, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for block-comment-hidden #define, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 review HIGH-1c: moving `namespace Src` containing `_Pragma("pack(1)")`
/// (both direct `_Pragma("pack(1)")` and macro-expanded `PACK1`) past a kept
/// `struct S` changes `sizeof(S)` from 5 to 8. Preprocessor-observed `_Pragma`
/// tracking MUST refuse with `ExactPathError::InvalidMove`.
#[test]
fn stage2_review_high1c_moved_namespace_with_pragma_op() {
    for (label, code) in [
        (
            "direct-_Pragma",
            concat!(
                "namespace Src {\n",
                "_Pragma(\"pack(1)\")\n",
                "int a;\n",
                "}\n",
                "struct S { char c; int i; };\n",
                "constexpr unsigned sz = sizeof(S);\n",
                "namespace Dst {\n",
                "}\n",
            ),
        ),
        (
            "macro-expanded-_Pragma",
            concat!(
                "#define PACK1 _Pragma(\"pack(1)\")\n",
                "namespace Src {\n",
                "PACK1\n",
                "int a;\n",
                "}\n",
                "struct S { char c; int i; };\n",
                "constexpr unsigned sz = sizeof(S);\n",
                "namespace Dst {\n",
                "}\n",
            ),
        ),
    ] {
        let dir = Scratch::new(&format!("s2-rev-high1c-{label}"));
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let src_ns = find_ns_openings(p_ast, "Src")[0];
            let dst_open = find_ns_openings(p_ast, "Dst");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_open, true);
            let edit = build_move_edit(p_ast, p_sm, &main, src_ns, paste_at);

            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("moving namespace containing _Pragma MUST be refused");
            assert!(
                matches!(err, ExactPathError::InvalidMove { decl, .. } if decl == src_ns),
                "[{label}] expected InvalidMove naming moved Src, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 review HIGH-2: `"h.h"` and `"inc/../h.h"` where `inc` is a symlink
/// to `other/sub` resolve to TWO DIFFERENT physical files (`h.h` vs `other/h.h`).
/// Keying D2 loaded files and D3 consulted resources strictly by `FileIdentity`
/// (NEVER by lexically collapsed `..` path!) MUST refuse when `other/h.h`,
/// `other/res.bin`, or the symlink target changes between `P` and `P'`.
#[cfg(unix)]
#[test]
fn stage2_review_high2_symlink_parent_dir_file_identity() {
    use std::os::unix::fs::symlink;

    let dir = Scratch::new("s2-rev-high2-symlink");
    let _h_local = dir.write("h.h", "#define LOCAL_V 10\n");
    let other_h = dir.write("other/h.h", "#define K 1\n");
    let _other_sub_marker = dir.write("other/sub/.keep", "");
    let _third_h = dir.write("third/h.h", "#define K 1\n");
    let _third_sub_marker = dir.write("third/sub/.keep", "");
    let _res_local = dir.write("res.bin", "AAAA");
    let other_res = dir.write("other/res.bin", "BBBB");
    let inc_link = dir.0.join("inc");
    symlink(dir.0.join("other/sub"), &inc_link).unwrap();

    let code = concat!(
        "#include \"h.h\"\n",
        "#include \"inc/../h.h\"\n",
        "constexpr unsigned char local_b[] = {\n",
        "#embed \"res.bin\"\n",
        "};\n",
        "constexpr unsigned char other_b[] = {\n",
        "#embed \"inc/../res.bin\"\n",
        "};\n",
        "constexpr int local_v = LOCAL_V;\n",
        "constexpr int other_v = K;\n",
        "namespace M {}\n",
    );
    let main = dir.write("main.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++26", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let at = u32_of(code.find("namespace M").unwrap());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "// noop\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };

        // 1. Modify `other/h.h` (included via `"inc/../h.h"`): D2 MUST refuse with InputDrift!
        std::fs::write(&other_h, "#define K 2\n").unwrap();
        let err1 =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("modifying symlink-aliased other/h.h MUST be refused");
        assert!(
            matches!(err1, ExactPathError::InputDrift { .. }),
            "expected InputDrift for other/h.h change, got {err1:?}"
        );
        std::fs::write(&other_h, "#define K 1\n").unwrap();

        // 2. Modify `other/res.bin` (#embed via `"inc/../res.bin"`): D3 MUST refuse with InputDrift!
        std::fs::write(&other_res, "CCCC").unwrap();
        let err2 =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("modifying symlink-aliased other/res.bin MUST be refused");
        assert!(
            matches!(err2, ExactPathError::InputDrift { .. }),
            "expected InputDrift for other/res.bin change, got {err2:?}"
        );
        std::fs::write(&other_res, "BBBB").unwrap();

        // 3. Repoint `inc` symlink to `third/sub` (identical file text, different FileIdentity!):
        //    D2/D3 FileIdentity check MUST refuse with InputDrift!
        std::fs::remove_file(&inc_link).unwrap();
        symlink(dir.0.join("third/sub"), &inc_link).unwrap();
        let _third_res = dir.write("third/res.bin", "BBBB");
        let err3 =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err(
                    "repointing symlink to different physical FileIdentity MUST be refused",
                );
        assert!(
            matches!(err3, ExactPathError::InputDrift { .. }),
            "expected InputDrift for symlink target switch, got {err3:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 review HIGH-3: paste-floor validation must NEVER fail open at its
/// boundary:
/// (a) Inserting `int extra_tok;` at the exact first byte (`floor_start`) of
///     `floor_decl` MUST refuse with `FloorViolation`.
/// (b) Replacing `floor_decl` with `namespace NEWNS { struct T {}; }` holding
///     moved `T` MUST refuse with `FloorViolation` (both pre-parse and in
///     direct `validate_paste_floor_in_p_prime`).
#[test]
fn stage2_review_high3_floor_boundary_and_floor_replaced() {
    let dir = Scratch::new("s2-rev-high3-floor-boundary");
    let code = concat!(
        "int floor_decl;\n",
        "namespace Src {\n",
        "struct T {};\n",
        "}\n",
        "namespace Dst {\n",
        "}\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let floor_decl = named(p_ast, DeclKind::Var, "floor_decl")[0];
        let floor_fr = p_ast.decl_extents.decl_file_range(floor_decl, p_sm).unwrap();
        let t_decl = named(p_ast, DeclKind::CXXRecord, "T")[0];
        let t_fr = p_ast.decl_extents.decl_file_range(t_decl, p_sm).unwrap();

        // (a) Insert `int extra_tok;` at the EXACT first byte (`floor_start`) of `floor_decl`.
        let insert_at_floor_start = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(floor_fr.start, "int extra_tok;\n")],
            }],
            moves: vec![],
            paste_floor: Some(floor_decl),
        };
        let err_a = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &insert_at_floor_start,
            |_| (),
        )
        .expect_err("inserting token at exact floor_start MUST be refused");
        assert!(
            matches!(
                err_a,
                ExactPathError::FloorViolation(FloorViolation::PastedTokenBeforeFloor { floor, .. })
                    if floor == floor_decl
            ),
            "expected PastedTokenBeforeFloor at floor_start, got {err_a:?}"
        );

        // (b) Replace `floor_decl` with `namespace NEWNS { struct T {}; }` holding moved `T`.
        let repl_text = "namespace NEWNS { struct T {}; }";
        let t_offset_in_repl = u32_of(repl_text.find("struct T {};").unwrap());
        let t_len = u32_of("struct T {};".len());
        let target_start = floor_fr.start + t_offset_in_repl;
        let target_end = target_start + t_len;
        let replace_floor_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::new(floor_fr.start, floor_fr.end, repl_text),
                    TextReplacement::delete(t_fr.start, t_fr.end),
                ],
            }],
            moves: vec![MovedDecl {
                decl: t_decl,
                target_file: main.clone(),
                target_start,
                target_end,
            }],
            paste_floor: Some(floor_decl),
        };
        let err_b = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &replace_floor_edit,
            |_| (),
        )
        .expect_err("replacing floor_decl MUST be refused with FloorViolation");
        assert!(
            matches!(
                err_b,
                ExactPathError::FloorViolation(FloorViolation::FloorModified { floor, .. })
                    if floor == floor_decl
            ),
            "expected FloorModified when floor_decl is replaced, got {err_b:?}"
        );

        // Also verify `validate_paste_floor_in_p_prime` directly refuses even if
        // called with empty `edits` after `floor_decl` was replaced (no raw-offset fallback!).
        let no_floor_edit = ExactPathEdit { paste_floor: None, ..replace_floor_edit };
        run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &no_floor_edit,
            |u| {
                let post_err = kiln_ast::exact_map::validate_paste_floor_in_p_prime(
                    p_ast,
                    p_sm,
                    u.front_end.ast,
                    u.front_end.sm,
                    u.decl_map,
                    &[],
                    &[],
                    floor_decl,
                )
                .expect_err("validate_paste_floor_in_p_prime MUST refuse replaced floor");
                assert_eq!(post_err, FloorViolation::FloorUnlocated { floor: floor_decl });
            },
        )
        .unwrap();
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ===========================================================================
// Stage-2 r3 Review Root-Fix Attack Tests (MED-2, MED-1, LOW-1)
// ===========================================================================

/// Stage-2 r3 MED-2:
/// (a) Wrapping a kept `#pragma pack(1)` inside a macro argument (`IGN(` after
///     `int a;` and `)` after `int b;`) hits `pp_embedded_directive` so the
///     pragma is NOT executed. Both `active = false` in `observed_directives`
///     AND the deny-by-default new-`P'`-error gate MUST refuse with
///     `ExactPathError::InvalidMove`.
/// (b) Any edit with zero directive changes that introduces a compile error in
///     `P'` not present in `P` MUST also be refused with `InvalidMove`.
#[test]
fn stage2_r3_med2_embedded_directive_and_p_prime_new_error() {
    let dir = Scratch::new("s2-r3-med2-embedded");
    let code = concat!(
        "#define IGN(x)\n",
        "int a;\n",
        "#pragma pack(1)\n",
        "int b;\n",
        "struct S { char c; int i; };\n",
        "constexpr unsigned sz = sizeof(S);\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);

        // (a) Insert `IGN(` after `int a;` and `)` after `int b;`.
        let after_a = u32_of(code.find("int a;").unwrap() + "int a;".len());
        let after_b = u32_of(code.find("int b;").unwrap() + "int b;".len());
        let ign_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::insert(after_a, "\nIGN("),
                    TextReplacement::insert(after_b, "\n)"),
                ],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err_a = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &ign_edit,
            |_| (),
        )
        .expect_err("embedded directive inside macro argument MUST be refused");
        assert!(
            matches!(err_a, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for IGN(... #pragma pack(1) ...), got {err_a:?}"
        );

        // (b) Pure syntax/type error in P' (no directive touched at all) when P had 0 errors.
        let end = u32_of(code.len());
        let bad_edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(end, "UnknownType broken_decl;\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err_b = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &bad_edit,
            |_| (),
        )
        .expect_err("P' introducing a new error diagnostic MUST be refused");
        assert!(
            matches!(err_b, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for new P' error diagnostic, got {err_b:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 r3 MED-1: moving a declaration across ANY state-changing pragma
/// (`#pragma pack`, `#pragma GCC visibility`, `#pragma clang attribute`) MUST
/// refuse with `ExactPathError::InvalidMove`, while moving within the SAME
/// pragma state region MUST succeed!
#[test]
fn stage2_r3_med1_pragma_state_pack_visibility_clang_attr() {
    // 1. `#pragma pack(1)` around second `namespace N`, moving `struct S` to
    //    first `namespace N` (outside pack(1)) -> refused with InvalidMove;
    //    moving `struct S` to `namespace SamePack` (inside pack(1)) -> succeeds!
    {
        let dir = Scratch::new("s2-r3-med1-pack");
        let code = concat!(
            "namespace N {\n",
            "}\n",
            "#pragma pack(1)\n",
            "namespace N {\n",
            "struct S { char c; int i; };\n",
            "}\n",
            "namespace SamePack {\n",
            "}\n",
            "#pragma pack()\n",
            "static_assert(sizeof(N::S) == 5);\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let s_decl = named(p_ast, DeclKind::CXXRecord, "S")[0];
            let n_openings = find_ns_openings(p_ast, "N");
            assert_eq!(n_openings.len(), 2);
            // Move S from second `namespace N` (packed) into first `namespace N` (unpacked).
            let paste_first_n = paste_offset_for_dst(p_ast, p_sm, &[n_openings[0]], true);
            let bad_edit = build_move_edit(p_ast, p_sm, &main, s_decl, paste_first_n);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &bad_edit,
                |_| (),
            )
            .expect_err("moving struct S out of #pragma pack(1) MUST be refused");
            assert!(
                matches!(err, ExactPathError::InvalidMove { .. }),
                "expected InvalidMove for #pragma pack(1) escape, got {err:?}"
            );

            // Positive control: moving S into `SamePack` (still under `#pragma pack(1)`),
            // without the `static_assert` referencing `N::S`:
        })
        .unwrap();
        assert_eq!(r.errors, 0);

        // Positive control in clean unit without `static_assert(sizeof(N::S))`.
        let pos_code = concat!(
            "#pragma pack(1)\n",
            "namespace Src {\n",
            "struct S { char c; int i; };\n",
            "}\n",
            "namespace Dst {\n",
            "}\n",
            "#pragma pack()\n",
        );
        let pos_main = dir.write("pos.cpp", pos_code);
        let pos_cl: Vec<String> = ["-fsyntax-only", "-std=c++20", pos_main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let rp = run_front_end("kiln++", &pos_cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let s_decl = named(p_ast, DeclKind::CXXRecord, "S")[0];
            let dst_open = find_ns_openings(p_ast, "Dst");
            let paste_at = paste_offset_for_dst(p_ast, p_sm, &dst_open, true);
            let edit = build_move_edit(p_ast, p_sm, &pos_main, s_decl, paste_at);
            let moves_set: BTreeSet<DeclId> = [s_decl].into_iter().collect();
            let ok = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &pos_cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(p_ast, u.front_end.ast).expect("invariants");
                    assert!(
                        check_decl_map_oracle(
                            p_ast,
                            u.front_end.ast,
                            u.front_end.sm,
                            u.decl_map,
                            &moves_set
                        )
                        .is_empty()
                    );
                    assert!(u.decl_map.get(s_decl).is_some(), "same-pack move MUST map");
                },
            )
            .expect("moving struct S within same #pragma pack(1) region MUST succeed");
            assert_eq!(ok.report.errors, 0);
        })
        .unwrap();
        assert_eq!(rp.errors, 0);
    }

    // 2. `#pragma GCC visibility push(hidden)` / `pop`: moving OUT and moving INTO -> refused!
    {
        let dir = Scratch::new("s2-r3-med1-vis");
        let code = concat!(
            "namespace Out {\n",
            "void f_out();\n",
            "}\n",
            "#pragma GCC visibility push(hidden)\n",
            "namespace In {\n",
            "void f_in();\n",
            "}\n",
            "#pragma GCC visibility pop\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let f_in = named(p_ast, DeclKind::Function, "f_in")[0];
            let f_out = named(p_ast, DeclKind::Function, "f_out")[0];
            let out_ns = find_ns_openings(p_ast, "Out");
            let in_ns = find_ns_openings(p_ast, "In");

            // Move f_in OUT of hidden visibility region.
            let edit_out = build_move_edit(
                p_ast,
                p_sm,
                &main,
                f_in,
                paste_offset_for_dst(p_ast, p_sm, &out_ns, true),
            );
            let err1 = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_out,
                |_| (),
            )
            .expect_err("moving decl out of #pragma GCC visibility push(hidden) MUST be refused");
            assert!(
                matches!(err1, ExactPathError::InvalidMove { decl, .. } if decl == f_in),
                "expected InvalidMove for visibility exit, got {err1:?}"
            );

            // Move f_out INTO hidden visibility region.
            let edit_in = build_move_edit(
                p_ast,
                p_sm,
                &main,
                f_out,
                paste_offset_for_dst(p_ast, p_sm, &in_ns, true),
            );
            let err2 = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_in,
                |_| (),
            )
            .expect_err("moving decl into #pragma GCC visibility push(hidden) MUST be refused");
            assert!(
                matches!(err2, ExactPathError::InvalidMove { decl, .. } if decl == f_out),
                "expected InvalidMove for visibility entry, got {err2:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 3. `#pragma clang attribute push(...)` / `pop`: moving OUT and moving INTO -> refused!
    {
        let dir = Scratch::new("s2-r3-med1-clang-attr");
        let code = concat!(
            "namespace Out {\n",
            "void g_out();\n",
            "}\n",
            "#pragma clang attribute push(__attribute__((annotate(\"tagged\"))), apply_to = function)\n",
            "namespace In {\n",
            "void g_in();\n",
            "void stay_in();\n",
            "}\n",
            "#pragma clang attribute pop\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let g_in = named(p_ast, DeclKind::Function, "g_in")[0];
            let g_out = named(p_ast, DeclKind::Function, "g_out")[0];
            let out_ns = find_ns_openings(p_ast, "Out");
            let in_ns = find_ns_openings(p_ast, "In");

            // Move g_in OUT of `#pragma clang attribute push` region.
            let edit_out = build_move_edit(
                p_ast,
                p_sm,
                &main,
                g_in,
                paste_offset_for_dst(p_ast, p_sm, &out_ns, true),
            );
            let err1 = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_out,
                |_| (),
            )
            .expect_err("moving decl out of #pragma clang attribute push MUST be refused");
            assert!(
                matches!(err1, ExactPathError::InvalidMove { decl, .. } if decl == g_in),
                "expected InvalidMove for clang attribute exit, got {err1:?}"
            );

            // Move g_out INTO `#pragma clang attribute push` region.
            let edit_in = build_move_edit(
                p_ast,
                p_sm,
                &main,
                g_out,
                paste_offset_for_dst(p_ast, p_sm, &in_ns, true),
            );
            let err2 = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_in,
                |_| (),
            )
            .expect_err("moving decl into #pragma clang attribute push MUST be refused");
            assert!(
                matches!(err2, ExactPathError::InvalidMove { decl, .. } if decl == g_out),
                "expected InvalidMove for clang attribute entry, got {err2:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r3 LOW-1: a line-number shift above a kept `#pragma clang attribute`
/// whose operand expands `__LINE__` changes the macro-expanded token digest in
/// `Preprocessor::observed_directives()` and MUST be refused with `InvalidMove`.
#[test]
fn stage2_r3_low1_expanded_pragma_operand_line_shift() {
    let dir = Scratch::new("s2-r3-low1-pragma-line");
    let code = concat!(
        "#define STR1(x) #x\n",
        "#define STR(x) STR1(x)\n",
        "namespace Top {}\n",
        "#pragma clang attribute push(__attribute__((annotate(STR(__LINE__)))), apply_to = function)\n",
        "void tagged();\n",
        "#pragma clang attribute pop\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let at = u32_of(code.find("namespace Top").unwrap());
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "\n// shift line\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("__LINE__ shift inside #pragma clang attribute MUST be refused");
        assert!(
            matches!(err, ExactPathError::InvalidMove { .. }),
            "expected InvalidMove for expanded pragma operand drift, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Helper: moves `decl` (its §19 extent) into the end of `dst_ns` reopening
/// `dst_idx` in `file` and returns the `run_exact_path` result.
fn move_into_ns_edit(
    ast: &Ast,
    sm: &SourceManager,
    file: &Path,
    decl: DeclId,
    dst_ns: &str,
    dst_idx: usize,
) -> ExactPathEdit {
    let fr = ast.decl_extents.decl_file_range(decl, sm).expect("extent");
    let text = fr.text(sm).unwrap().to_owned();
    let ns_decl = named(ast, DeclKind::Namespace, dst_ns)[dst_idx];
    let ns_ext = ast.decl_extents.get(ns_decl).unwrap();
    let paste_at =
        kiln_ast::decl_extents::DeclExtents::span_file_range(ns_ext.body, sm).unwrap().end - 1;
    let ins = format!("\n{text}\n");
    let removed_len = fr.end - fr.start;
    let base = if fr.end <= paste_at { paste_at - removed_len } else { paste_at };
    let ts = base + 1;
    ExactPathEdit {
        file_edits: vec![FileEdit {
            path: file.to_path_buf(),
            replacements: vec![
                TextReplacement::delete(fr.start, fr.end),
                TextReplacement::insert(paste_at, ins),
            ],
        }],
        moves: vec![MovedDecl {
            decl,
            target_file: file.to_path_buf(),
            target_start: ts,
            target_end: ts + u32_of(text.len()),
        }],
        paste_floor: None,
    }
}

/// Stage-2 r4 H1: file-scope floating-point pragmas (`STDC FENV_ROUND`,
/// `clang fp contract`, `STDC FP_CONTRACT`, `float_control`, `STDC FENV_ACCESS`)
/// are `STATE` pragmas: moving a declaration across any of them MUST refuse
/// with `InvalidMoveReason::PragmaStateMismatch`, while moving within the SAME
/// FP state maps cleanly.
#[test]
fn stage2_r4_h1_fp_pragmas_and_positive_control() {
    let cases = [
        (
            "stdc-fenv-round",
            "namespace N { }\n#pragma STDC FENV_ROUND FE_UPWARD\nnamespace N { constexpr double x = 1.0 / 3.0; }\n",
            DeclKind::Var,
            "x",
        ),
        (
            "clang-fp-contract",
            "namespace N { }\n#pragma clang fp contract(fast)\nnamespace N { double f(double a, double b, double c) { return a * b + c; } }\n",
            DeclKind::Function,
            "f",
        ),
        (
            "stdc-fp-contract",
            "namespace N { }\n#pragma STDC FP_CONTRACT OFF\nnamespace N { double f(double a, double b, double c) { return a * b + c; } }\n",
            DeclKind::Function,
            "f",
        ),
        (
            "float-control",
            "namespace N { }\n#pragma float_control(precise, off)\nnamespace N { double f(double a, double b, double c) { return (a + b) + c; } }\n",
            DeclKind::Function,
            "f",
        ),
        (
            "stdc-fenv-access",
            "namespace N { }\n#pragma STDC FENV_ACCESS ON\nnamespace N { double g = 1.0 / 3.0; }\n",
            DeclKind::Var,
            "g",
        ),
    ];
    for (label, code, kind, name) in cases {
        let dir = Scratch::new(&format!("s2-r4-h1-{label}"));
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let target = named(p_ast, kind, name)[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, target, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("move across FP pragma MUST be refused");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::AmbientStateMismatch { field: AmbientField::FpPragma },
                        ..
                    } if decl == target
                ),
                "[{label}] expected AmbientStateMismatch(FpPragma) for {target:?}, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0, "[{label}] P should parse cleanly");
    }

    // Positive control: moving within the SAME `STDC FENV_ROUND FE_UPWARD` region succeeds.
    let dir = Scratch::new("s2-r4-h1-control");
    let code = concat!(
        "#pragma STDC FENV_ROUND FE_UPWARD\n",
        "namespace N { }\n",
        "namespace N { constexpr double x = 1.0 / 3.0; }\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let x = named(p_ast, DeclKind::Var, "x")[0];
        let edit = move_into_ns_edit(p_ast, p_sm, &main, x, "N", 0);
        let rep =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                assert!(u.decl_map.get(x).is_some(), "x should map within identical FP state");
                let findings = check_decl_map_oracle(
                    p_ast,
                    u.front_end.ast,
                    u.front_end.sm,
                    u.decl_map,
                    &BTreeSet::from([x]),
                );
                assert!(findings.is_empty(), "oracle findings: {findings:?}");
            })
            .expect("move within identical FP state should succeed");
        assert_eq!(rep.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 r4 H2: effective namespace visibility (including attribute-suspended
/// stacks) distinguishes plain `namespace N {}` from
/// `namespace __attribute__((visibility("hidden"))) N {}`.
#[test]
fn stage2_r4_h2_namespace_visibility_attribute() {
    // Refusal: moving from hidden-visibility namespace into plain reopening.
    {
        let dir = Scratch::new("s2-r4-h2-refuse");
        let code = concat!(
            "namespace N { }\n",
            "namespace __attribute__((visibility(\"hidden\"))) N { void f() {} }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(p_ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, f, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("moving from hidden-vis namespace to plain reopening MUST be refused");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::LexicalContextMismatch {
                            component: LexicalContextComponent::NamespaceAttributes
                        },
                        ..
                    } if decl == f
                ),
                "expected LexicalContextMismatch(NamespaceAttributes) for namespace visibility, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Positive control: moving between two hidden-visibility reopenings succeeds.
    {
        let dir = Scratch::new("s2-r4-h2-control");
        let code = concat!(
            "namespace __attribute__((visibility(\"hidden\"))) N { }\n",
            "namespace __attribute__((visibility(\"hidden\"))) N { void f() {} }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(p_ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, f, "N", 0);
            let rep =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(f).is_some());
                })
                .expect("move between matching visibility namespaces should succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r4 H3: `#pragma clang attribute` snapshots digest the macro-expanded
/// attribute tokens (not raw source line text), refusing `#define SEC ".a"` vs
/// `#define SEC ".b"` while allowing two identical pushes on different lines.
#[test]
fn stage2_r4_h3_clang_attribute_macro_expanded_digest() {
    // Refusal: identical raw pragma line, different macro-expanded section name.
    {
        let dir = Scratch::new("s2-r4-h3-refuse");
        let code = concat!(
            "#define SEC \".a\"\n",
            "#pragma clang attribute push(__attribute__((section(SEC))), apply_to = variable(is_global))\n",
            "namespace N { }\n",
            "#pragma clang attribute pop\n",
            "#undef SEC\n",
            "#define SEC \".b\"\n",
            "#pragma clang attribute push(__attribute__((section(SEC))), apply_to = variable(is_global))\n",
            "namespace N { int v = 1; }\n",
            "#pragma clang attribute pop\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let v = named(p_ast, DeclKind::Var, "v")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, v, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("moving across different macro-expanded clang attribute MUST be refused");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::AmbientStateMismatch {
                            field: AmbientField::ClangAttribute
                        },
                        ..
                    } if decl == v
                ),
                "expected AmbientStateMismatch(ClangAttribute) for macro-expanded clang attribute, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Positive control: two identical pushes on different lines map cleanly.
    {
        let dir = Scratch::new("s2-r4-h3-control");
        let code = concat!(
            "#pragma clang attribute push(__attribute__((abi_tag(\"x\"))), apply_to = function)\n",
            "namespace N { }\n",
            "#pragma clang attribute pop\n",
            "#pragma clang attribute push(__attribute__((abi_tag(\"x\"))), apply_to = function)\n",
            "namespace N { void f() {} }\n",
            "#pragma clang attribute pop\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(p_ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, f, "N", 0);
            let rep =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(f).is_some());
                })
                .expect("two identical clang attribute pushes should succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r4 H4: `ORDERED` pragmas (`#pragma redefine_extname` and
/// `#pragma weak`) refuse any move that crosses them in TU order OR declares an
/// identifier they name, with closed `InvalidMoveReason::OrderedPragmaConflict`.
#[test]
fn stage2_r4_h4_ordered_pragmas_redefine_extname_and_weak() {
    for (label, pragma_line, expected_kind) in [
        ("redefine-extname", "#pragma redefine_extname foo bar\n", "redefine_extname"),
        ("weak", "#pragma weak foo\n", "weak"),
    ] {
        let dir = Scratch::new(&format!("s2-r4-h4-{label}"));
        let code = format!(
            "extern \"C\" {{ namespace N {{ }} }}\n{pragma_line}extern \"C\" {{ namespace N {{ int foo(); }} }}\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let foo = named(p_ast, DeclKind::Function, "foo")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, foo, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("moving across ordered pragma MUST be refused");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::OrderedPragmaConflict { pragma, .. },
                        ..
                    } if decl == foo && pragma == expected_kind
                ),
                "[{label}] expected OrderedPragmaConflict({expected_kind}), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Unrelated decl crossing `#pragma weak foo` is also refused; not crossing succeeds.
    let dir = Scratch::new("s2-r4-h4-unrelated");
    let code = concat!(
        "namespace N { }\n",
        "extern \"C\" int foo();\n",
        "#pragma weak foo\n",
        "namespace N { }\n",
        "namespace N { int other(); }\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let other = named(p_ast, DeclKind::Function, "other")[0];

        // Crossing `#pragma weak foo` into N[0] -> refused.
        let edit_cross = move_into_ns_edit(p_ast, p_sm, &main, other, "N", 0);
        let err = run_exact_path(
            p_ast,
            p_sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit_cross,
            |_| (),
        )
        .expect_err("crossing #pragma weak MUST be refused");
        assert!(
            matches!(
                err,
                ExactPathError::InvalidMove {
                    decl,
                    reason: InvalidMoveReason::OrderedPragmaConflict { pragma: "weak", .. },
                    ..
                } if decl == other
            ),
            "expected OrderedPragmaConflict(weak), got {err:?}"
        );

        // Moving into N[1] without crossing `#pragma weak foo` -> succeeds.
        let edit_ok = move_into_ns_edit(p_ast, p_sm, &main, other, "N", 1);
        let rep =
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit_ok, |u| {
                assert!(u.decl_map.get(other).is_some());
            })
            .expect("move not crossing #pragma weak should succeed");
        assert_eq!(rep.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// WP-4259 (origin WP-3994): `#pragma unused(...)` is an `ORDERED` pragma
/// (`OrderedPragmaKind::Unused`) whenever any target does not resolve to a
/// parameter or non-`extern` function-local declaration — including all
/// namespace-scope pragmas and in-function, inline-member-body, and
/// lambda-initializer pragmas referencing namespace-scope, block-scope
/// `extern`, or undeclared names. Moving a named declaration (forward or
/// reverse), crossing the pragma, or moving a declaration containing such a
/// pragma refuses with
/// `InvalidMoveReason::OrderedPragmaConflict { pragma: "unused", .. }`,
/// whereas in-function `#pragma unused(...)` whose targets all resolve to
/// parameters or non-`extern` function-local declarations is not recorded and
/// MUST NOT refuse unrelated namespace-scope moves.
#[test]
#[allow(clippy::too_many_lines, reason = "WP-4259 sub-case matrix for #pragma unused")]
fn stage2_r4_h4_ordered_pragma_unused_namespace_vs_function() {
    // 1. Namespace-scope repro: move `static int foo = 1;` past `#pragma unused(foo)`.
    {
        let dir = Scratch::new("s2-r4-h4-unused-ns");
        let code = concat!("static int foo = 1;\n", "#pragma unused(foo)\n", "int anchor = 0;\n");
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let foo = named(p_ast, DeclKind::Var, "foo")[0];
            let edit = build_move_edit(p_ast, p_sm, &main, foo, u32_of(code.len()));
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err(
                "moving static int foo past namespace-scope #pragma unused(foo) MUST be refused",
            );
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::OrderedPragmaConflict {
                            pragma: "unused",
                            ref targets,
                        },
                        ..
                    } if decl == foo && targets.as_slice() == ["foo"]
                ),
                "expected OrderedPragmaConflict(unused, [\"foo\"]), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 2. Unrelated namespace-scope decl crossing `#pragma unused(foo)` is
    //    refused; moving without crossing succeeds.
    {
        let dir = Scratch::new("s2-r4-h4-unused-ns-cross");
        let code = concat!(
            "namespace N { }\n",
            "static int foo = 1;\n",
            "#pragma unused(foo)\n",
            "namespace N { }\n",
            "namespace N { int other(); }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let other = named(p_ast, DeclKind::Function, "other")[0];

            let edit_cross = move_into_ns_edit(p_ast, p_sm, &main, other, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_cross,
                |_| (),
            )
            .expect_err("crossing namespace-scope #pragma unused MUST be refused");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::OrderedPragmaConflict { pragma: "unused", .. },
                        ..
                    } if decl == other
                ),
                "expected OrderedPragmaConflict(unused), got {err:?}"
            );

            let edit_ok = move_into_ns_edit(p_ast, p_sm, &main, other, "N", 1);
            let rep = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_ok,
                |u| {
                    assert!(u.decl_map.get(other).is_some());
                },
            )
            .expect("move not crossing #pragma unused should succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 3. In-function, inline-member-body, and lambda-initializer
    //    `#pragma unused(g)` referencing a namespace-scope, block-scope
    //    `extern`, or undeclared name is NOT local: both forward and reverse
    //    moves of `g` MUST be refused with `OrderedPragmaConflict`.
    {
        let cases: &[(&str, &str, DeclKind, &str, bool)] = &[
            (
                "in-fn-forward-g",
                concat!(
                    "static int g = 0;\n",
                    "void f() {\n",
                    "#pragma unused(g)\n",
                    "}\n",
                    "int anchor;\n",
                ),
                DeclKind::Var,
                "g",
                true,
            ),
            (
                "in-fn-reverse-g",
                concat!(
                    "void f() {\n",
                    "#pragma unused(g)\n",
                    "}\n",
                    "int anchor;\n",
                    "static int g = 0;\n",
                ),
                DeclKind::Var,
                "g",
                false,
            ),
            (
                "inline-member-forward-g",
                concat!(
                    "static int g = 0;\n",
                    "struct S {\n",
                    "    void m() {\n",
                    "#pragma unused(g)\n",
                    "    }\n",
                    "};\n",
                    "int anchor;\n",
                ),
                DeclKind::Var,
                "g",
                true,
            ),
            (
                "inline-member-reverse-g",
                concat!(
                    "struct S {\n",
                    "    void m() {\n",
                    "#pragma unused(g)\n",
                    "    }\n",
                    "};\n",
                    "int anchor;\n",
                    "static int g = 0;\n",
                ),
                DeclKind::Var,
                "g",
                false,
            ),
            (
                "lambda-init-forward-g",
                concat!(
                    "static int g = 0;\n",
                    "int k = [] {\n",
                    "#pragma unused(g)\n",
                    "    return 0;\n",
                    "}();\n",
                    "int anchor;\n",
                ),
                DeclKind::Var,
                "g",
                true,
            ),
            (
                "lambda-init-reverse-g",
                concat!(
                    "int k = [] {\n",
                    "#pragma unused(g)\n",
                    "    return 0;\n",
                    "}();\n",
                    "int anchor;\n",
                    "static int g = 0;\n",
                ),
                DeclKind::Var,
                "g",
                false,
            ),
            (
                "mixed-param-and-global-g",
                concat!(
                    "static int g = 0;\n",
                    "void f(int x) {\n",
                    "#pragma unused(x, g)\n",
                    "}\n",
                    "int anchor;\n",
                ),
                DeclKind::Var,
                "g",
                true,
            ),
            (
                "block-scope-extern-g",
                concat!(
                    "int g = 0;\n",
                    "void f() {\n",
                    "    extern int g;\n",
                    "#pragma unused(g)\n",
                    "}\n",
                    "int anchor;\n",
                ),
                DeclKind::Var,
                "g",
                true,
            ),
        ];

        for &(label, code, kind, decl_name, move_to_end) in cases {
            let dir = Scratch::new(&format!("s2-r4-h4-unused-{label}"));
            let main = dir.write("t.cpp", code);
            let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
                assert_eq!(
                    fe.ordered_pragmas.len(),
                    1,
                    "[{label}] expected 1 recorded ordered pragma, got {:?}",
                    fe.ordered_pragmas
                );
                assert_eq!(
                    fe.ordered_pragmas[0].targets.as_slice(),
                    ["g"],
                    "[{label}] expected non-local target [\"g\"], got {:?}",
                    fe.ordered_pragmas[0].targets
                );
                let (p_ast, p_sm) = (fe.ast, fe.sm);
                let cfg = ExactPathConfig::from_front_end(fe);
                let target_decl = named(p_ast, kind, decl_name)[0];
                let paste_at = if move_to_end { u32_of(code.len()) } else { 0 };
                let edit = build_move_edit(p_ast, p_sm, &main, target_decl, paste_at);
                let err = run_exact_path(
                    p_ast,
                    p_sm,
                    &cfg,
                    "kiln++",
                    &cl,
                    opts_with_extents(),
                    &edit,
                    |_| (),
                )
                .expect_err(&format!(
                    "[{label}] moving {decl_name} past/with non-local #pragma unused(g) MUST be refused"
                ));
                assert!(
                    matches!(
                        err,
                        ExactPathError::InvalidMove {
                            decl,
                            reason: InvalidMoveReason::OrderedPragmaConflict {
                                pragma: "unused",
                                ref targets,
                            },
                            ..
                        } if decl == target_decl && targets.as_slice() == ["g"]
                    ),
                    "[{label}] expected OrderedPragmaConflict(unused, [\"g\"]), got {err:?}"
                );
            })
            .unwrap();
            assert_eq!(r.errors, 0, "[{label}] expected 0 parse/sema errors");
        }
    }

    // 4. In-function `#pragma unused(x, y, z)` targeting only parameters and
    //    non-`extern` function-local variables MUST NOT record an ordered
    //    pragma or refuse an unrelated namespace-scope move crossing the
    //    function.
    {
        let dir = Scratch::new("s2-r4-h4-unused-in-fn-local");
        let code = concat!(
            "namespace N { }\n",
            "void f(int x) {\n",
            "    int y = 1;\n",
            "    static int z = 2;\n",
            "    #pragma unused(x, y, z)\n",
            "}\n",
            "namespace N { int other(); }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            assert!(
                fe.ordered_pragmas.is_empty(),
                "in-function #pragma unused(x, y, z) on parameter/local vars must not record an ordered pragma, got {:?}",
                fe.ordered_pragmas
            );
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let other = named(p_ast, DeclKind::Function, "other")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, other, "N", 0);
            let rep =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(other).is_some());
                })
                .expect(
                    "in-function #pragma unused(x, y, z) MUST NOT refuse unrelated namespace move",
                );
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r4 macro environment (deny-by-default) with closed
/// `InvalidMoveReason::MacroBindingMismatch`:
/// (a) redefined object-like macro, (b) defined -> undefined, (c) undefined ->
/// defined, (d) function-like macro without `(`, (e) transitive macro
/// redefinition (`OUTER -> INNER`), (f) `#pragma push_macro` / `pop_macro`,
/// (g) positive control with identical macro binding at source and target.
#[test]
fn stage2_r4_macro_env_direct_undef_fnlike_transitive_and_push_pop() {
    // (a) Redefined macro `#define V 1` -> `#undef V; #define V 2`.
    {
        let dir = Scratch::new("s2-r4-macro-redef");
        let code = concat!(
            "#define V 1\n",
            "namespace N { }\n",
            "#undef V\n",
            "#define V 2\n",
            "namespace N { constexpr int x = V; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, x, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("redefined macro V MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::MacroBindingMismatch(ref m),
                        ..
                    } if decl == x
                        && m.ident == "V"
                        && matches!(
                            (&m.source, &m.target),
                            (
                                MacroBindingState::Defined { is_function_like: false, digest: d1, .. },
                                MacroBindingState::Defined { is_function_like: false, digest: d2, .. },
                            ) if d1 != d2
                        )
                ),
                "expected MacroBindingMismatch(V) Defined!=Defined, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (b) Defined at source -> Undefined at target.
    {
        let dir = Scratch::new("s2-r4-macro-def-to-undef");
        let code = concat!(
            "namespace N { }\n",
            "#define V 1\n",
            "namespace N { constexpr int x = V; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, x, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("defined->undefined macro V MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::MacroBindingMismatch(ref m),
                        ..
                    } if decl == x
                        && m.ident == "V"
                        && matches!(m.source, MacroBindingState::Defined { .. })
                        && matches!(m.target, MacroBindingState::Undefined)
                ),
                "expected MacroBindingMismatch(V) Defined->Undefined, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (c) Undefined at source -> Defined at target.
    {
        let dir = Scratch::new("s2-r4-macro-undef-to-def");
        let code = concat!(
            "#define VAL 99\n",
            "namespace N { }\n",
            "#undef VAL\n",
            "namespace N { constexpr int VAL = 1; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let v = named(p_ast, DeclKind::Var, "VAL")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, v, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("undefined->defined macro VAL MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::MacroBindingMismatch(ref m),
                        ..
                    } if decl == v
                        && m.ident == "VAL"
                        && matches!(m.source, MacroBindingState::Undefined)
                        && matches!(m.target, MacroBindingState::Defined { .. })
                ),
                "expected MacroBindingMismatch(VAL) Undefined->Defined, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (d) Function-like macro `#define FN(x) ...` NOT followed by `(`.
    {
        let dir = Scratch::new("s2-r4-macro-fnlike-no-lparen");
        let code = concat!(
            "namespace N { }\n",
            "#define FN(x) ((x) + 1)\n",
            "namespace N { int FN = 7; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let fn_var = named(p_ast, DeclKind::Var, "FN")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, fn_var, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("function-like macro FN without '(' MUST still refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::MacroBindingMismatch(ref m),
                        ..
                    } if decl == fn_var
                        && m.ident == "FN"
                        && matches!(m.source, MacroBindingState::Defined { is_function_like: true, .. })
                        && matches!(m.target, MacroBindingState::Undefined)
                ),
                "expected MacroBindingMismatch(FN) is_function_like=true -> Undefined, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (e) Transitive macro redefinition: `OUTER -> INNER`, only `INNER` changes!
    {
        let dir = Scratch::new("s2-r4-macro-transitive");
        let code = concat!(
            "#define INNER 1\n",
            "#define OUTER INNER\n",
            "namespace N { }\n",
            "#undef INNER\n",
            "#define INNER 2\n",
            "namespace N { constexpr int x = OUTER; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, x, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("transitive macro INNER redefinition MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::MacroBindingMismatch(ref m),
                        ..
                    } if decl == x
                        && m.ident == "INNER"
                        && matches!(
                            (&m.source, &m.target),
                            (
                                MacroBindingState::Defined { digest: d1, .. },
                                MacroBindingState::Defined { digest: d2, .. },
                            ) if d1 != d2
                        )
                ),
                "expected MacroBindingMismatch(INNER), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (f) `#pragma push_macro` / `pop_macro` mutation.
    {
        let dir = Scratch::new("s2-r4-macro-push-pop");
        let code = concat!(
            "#define V 1\n",
            "namespace N { }\n",
            "#pragma push_macro(\"V\")\n",
            "#undef V\n",
            "#define V 2\n",
            "namespace N { constexpr int x = V; }\n",
            "#pragma pop_macro(\"V\")\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, x, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("push_macro/redefine MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::MacroBindingMismatch(ref m),
                        ..
                    } if decl == x && m.ident == "V"
                ),
                "expected MacroBindingMismatch(V), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (g) Positive control: identical macro binding at source and target (even
    //     when `#define V 1` shifts byte offset in the edited file!) maps cleanly.
    {
        let dir = Scratch::new("s2-r4-macro-control");
        let code = concat!(
            "#define V 1\n",
            "namespace N { }\n",
            "namespace N { constexpr int x = V; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(p_ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, x, "N", 0);
            let rep =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(x).is_some(), "x should map with identical macro V");
                    assert!(u.line_file_notes.is_empty());
                    let findings = check_decl_map_oracle(
                        p_ast,
                        u.front_end.ast,
                        u.front_end.sm,
                        u.decl_map,
                        &BTreeSet::from([x]),
                    );
                    assert!(findings.is_empty(), "oracle findings: {findings:?}");
                })
                .expect("move with identical macro V should succeed");
            assert_eq!(rep.report.errors, 0);
            assert!(rep.line_file_notes.is_empty());
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r4 `__COUNTER__` refusals (direct, transitive via macro, and
/// crossing a kept `__COUNTER__` use) with closed
/// `InvalidMoveReason::CounterConflict`, plus `__LINE__`, `__FILE__`, and
/// `__BASE_FILE__` (direct and transitive via `MY_ASSERT`) producing closed,
/// counted `MovedLineFileNote`s WITHOUT refusal.
#[test]
fn stage2_r4_counter_and_line_file_notes() {
    // (a) Direct `__COUNTER__` in moved decl -> CounterConflict(InMovedSpan).
    {
        let dir = Scratch::new("s2-r4-counter-direct");
        let code =
            concat!("namespace N { }\n", "namespace N { constexpr int c = __COUNTER__; }\n",);
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let c = named(p_ast, DeclKind::Var, "c")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, c, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("direct __COUNTER__ in moved decl MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::CounterConflict {
                            kind: CounterConflictKind::InMovedSpan,
                            ..
                        },
                        ..
                    } if decl == c
                ),
                "expected CounterConflict(InMovedSpan), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (b) Indirect `#define NEXT __COUNTER__` in moved decl -> CounterConflict(InMovedSpan).
    {
        let dir = Scratch::new("s2-r4-counter-indirect");
        let code = concat!(
            "#define NEXT __COUNTER__\n",
            "namespace N { }\n",
            "namespace N { constexpr int c = NEXT; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let c = named(p_ast, DeclKind::Var, "c")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, c, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("indirect NEXT->__COUNTER__ in moved decl MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::CounterConflict {
                            kind: CounterConflictKind::InMovedSpan,
                            ..
                        },
                        ..
                    } if decl == c
                ),
                "expected CounterConflict(InMovedSpan) for NEXT, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (c) Move crossing a kept `__COUNTER__` expansion -> CounterConflict(CrossedKeptUse).
    {
        let dir = Scratch::new("s2-r4-counter-crossed");
        let code = concat!(
            "namespace N { }\n",
            "int kept = __COUNTER__;\n",
            "namespace N { int m = 42; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let m = named(p_ast, DeclKind::Var, "m")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, m, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("move crossing kept __COUNTER__ MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::CounterConflict {
                            kind: CounterConflictKind::CrossedKeptUse,
                            ..
                        },
                        ..
                    } if decl == m
                ),
                "expected CounterConflict(CrossedKeptUse), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (d) Direct `__LINE__`, `__FILE__`, `__BASE_FILE__` inside moved decl ->
    //     NOT refused, attaches exact closed counted `MovedLineFileNote`s!
    {
        let dir = Scratch::new("s2-r4-line-file-direct");
        let code = concat!(
            "namespace N { }\n",
            "namespace N {\n",
            "int f() { const char *a = __FILE__; const char *b = __BASE_FILE__; return __LINE__ + __LINE__ + (a != b); }\n",
            "}\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(p_ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, f, "N", 0);
            // Same-file move: only `__LINE__` actually changes value (2 uses);
            // `__FILE__` and `__BASE_FILE__` stay identical so emit 0 notes, while
            // `coordinate_read_count` records all 4 coordinate reads in P.
            let expected =
                vec![MovedLineFileNote { decl: f, kind: LineFileMacroKind::Line, count: 2 }];
            let rep =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(f).is_some(), "f should map cleanly");
                    assert_eq!(u.line_file_notes, expected.as_slice());
                    assert_eq!(u.coordinate_read_count, 4);
                })
                .expect("__LINE__/__FILE__/__BASE_FILE__ MUST NOT cause refusal");
            assert_eq!(rep.report.errors, 0);
            assert_eq!(rep.line_file_notes, expected);
            assert_eq!(rep.coordinate_read_count, 4);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (e) Transitive `#define MY_ASSERT(x) ... __LINE__ ... __FILE__` inside
    //     moved decl -> NOT refused, attaches exact changed-only note!
    {
        let dir = Scratch::new("s2-r4-line-file-transitive");
        let code = concat!(
            "#define MY_ASSERT(cond) ((cond) ? 0 : (__LINE__ + (int)(__FILE__[0])))\n",
            "namespace N { }\n",
            "\n",
            "namespace N { int check(int v) { return MY_ASSERT(v > 0); } }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let check = named(p_ast, DeclKind::Function, "check")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, check, "N", 0);
            let expected =
                vec![MovedLineFileNote { decl: check, kind: LineFileMacroKind::Line, count: 1 }];
            let rep =
                run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                    assert!(u.decl_map.get(check).is_some());
                    assert_eq!(u.line_file_notes, expected.as_slice());
                    assert_eq!(u.coordinate_read_count, 2);
                })
                .expect("transitive MY_ASSERT(__LINE__, __FILE__) MUST NOT cause refusal");
            assert_eq!(rep.report.errors, 0);
            assert_eq!(rep.line_file_notes, expected);
            assert_eq!(rep.coordinate_read_count, 2);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r4: `#pragma GCC system_header` state check AND LOW-1 symmetric
/// error-multiset gate (refusing when an error present in `P` disappears in
/// `P'`, e.g. under `-Werror` moved into `#pragma clang diagnostic ignored`).
#[test]
fn stage2_r4_system_header_and_low1_symmetric_error_multiset() {
    // 1. Moving across `#pragma GCC system_header` in a header -> PragmaStateMismatch.
    {
        let dir = Scratch::new("s2-r4-sys-header");
        let hdr = dir.write(
            "h.h",
            concat!(
                "namespace N { }\n",
                "#pragma GCC system_header\n",
                "namespace N { struct S { char c; int i; }; }\n",
            ),
        );
        let main = dir.write("t.cpp", "#include \"h.h\"\n");
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let s_decl = named(p_ast, DeclKind::CXXRecord, "S")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &hdr, s_decl, "N", 0);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("move across #pragma GCC system_header MUST be refused");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::AmbientStateMismatch {
                            field: AmbientField::SystemHeader
                        },
                        ..
                    } if decl == s_decl
                ),
                "expected AmbientStateMismatch(SystemHeader) for system_header, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 2. LOW-1 symmetric error multiset: an error present in P vanishes in P'
    //    (without any diagnostic pragma difference, so the symmetric error
    //    gate itself catches it).
    {
        let dir = Scratch::new("s2-r4-low1-sym-errors");
        let code = concat!(
            "namespace N { int user() { return late_val; } }\n",
            "namespace N { int late_val = 42; }\n",
            "namespace N { }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let (p_ast, p_sm) = (fe.ast, fe.sm);
            let cfg = ExactPathConfig::from_front_end(fe);
            let user = named(p_ast, DeclKind::Function, "user")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, user, "N", 2);
            let err = run_exact_path(
                p_ast,
                p_sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("vanishing P error MUST be refused symmetrically");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        reason: InvalidMoveReason::DiagnosticErrorMismatch,
                        ..
                    }
                ),
                "expected DiagnosticErrorMismatch for symmetric error gate, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 1);
    }
}

/// Stage-2 r5 Rule A-chain: M1 (GMF -> purview), M2 (`export namespace`), M3
/// (`export { namespace }`), S6/S6w (attributed namespace), inline/unnamed
/// namespaces refuse with closed `LexicalContextMismatch`, while plain moves
/// between different namespaces and matching blocks remain `Ok`.
#[test]
fn stage2_r5_a_chain_modules_and_lexical_context() {
    // M1: global module fragment -> module purview refuses with ModuleRegion.
    {
        let dir = Scratch::new("s2-r5-m1");
        let code = concat!(
            "module;\n",
            "namespace N { int f() { return 1; } }\n",
            "export module M;\n",
            "namespace N { }\n",
        );
        let main = dir.write("m1.cppm", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, f, "N", 1);
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("M1 GMF -> purview MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::LexicalContextMismatch {
                            component: LexicalContextComponent::ModuleRegion
                        },
                        ..
                    } if decl == f
                ),
                "[M1] expected LexicalContextMismatch(ModuleRegion), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // M2 (`export namespace N`) and M3 (`export { namespace N { ... } }`) -> plain `namespace N`.
    for (label, code) in [
        (
            "M2",
            concat!(
                "export module M;\n",
                "export namespace N { int f() { return 1; } }\n",
                "namespace N { }\n",
            ),
        ),
        (
            "M3",
            concat!(
                "export module M;\n",
                "export { namespace N { int f() { return 1; } } }\n",
                "namespace N { }\n",
            ),
        ),
    ] {
        let dir = Scratch::new(&format!("s2-r5-{label}"));
        let main = dir.write("m.cppm", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, f, "N", 1);
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("export -> non-export MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::LexicalContextMismatch {
                            component: LexicalContextComponent::Export
                        },
                        ..
                    } if decl == f
                ),
                "[{label}] expected LexicalContextMismatch(Export), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Plain move between two plain blocks of DIFFERENT namespaces (and nested -> single) stays Ok.
    {
        let dir = Scratch::new("s2-r5-plain-diff-ns");
        let code = concat!(
            "namespace A { namespace B { int f() { return 42; } } }\n",
            "namespace C { }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, f, "C", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect("plain move across different namespaces must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Inline namespace -> plain namespace refuses with InlineNamespace.
    {
        let dir = Scratch::new("s2-r5-inline-ns");
        let code = concat!("inline namespace V1 { int f() { return 1; } }\n", "namespace V2 { }\n");
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, f, "V2", 0);
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("inline -> plain namespace MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::LexicalContextMismatch {
                            component: LexicalContextComponent::InlineNamespace
                        },
                        ..
                    } if decl == f
                ),
                "expected LexicalContextMismatch(InlineNamespace), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r5 Rule A-sample: late-parsed inline member body `#pragma pack(2)`
/// (S20 refuses moving `Q` across `O`; S20b push+pop stays `Ok`).
#[test]
fn stage2_r5_a_sample_late_parse_s20_and_s20b() {
    // S20: `#pragma pack(2)` inside late-parsed `O::f()` leaks to `Q`; moving `Q` before `O` refuses.
    {
        let dir = Scratch::new("s2-r5-s20");
        let code = concat!(
            "namespace N { }\n",
            "namespace N {\n",
            "struct O {\n",
            "  void f() {\n",
            "#pragma pack(2)\n",
            "  }\n",
            "  struct I { char c; int i; };\n",
            "};\n",
            "struct Q { char c; int q; };\n",
            "}\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let q = named(fe.ast, DeclKind::CXXRecord, "Q")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, q, "N", 0);
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("S20: moving Q across late-parsed #pragma pack(2) MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::AmbientStateMismatch { field: AmbientField::Pack },
                        ..
                    } if decl == q
                ),
                "[S20] expected AmbientStateMismatch(Pack), got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // S20b: balanced `#pragma pack(push, 2)` + `#pragma pack(pop)` in `O::f()` leaves `Q` at default pack -> Ok.
    {
        let dir = Scratch::new("s2-r5-s20b");
        let code = concat!(
            "namespace N { }\n",
            "namespace N {\n",
            "struct O {\n",
            "  void f() {\n",
            "#pragma pack(push, 2)\n",
            "#pragma pack(pop)\n",
            "  }\n",
            "  struct I { char c; int i; };\n",
            "};\n",
            "struct Q { char c; int q; };\n",
            "}\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let q = named(fe.ast, DeclKind::CXXRecord, "Q")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, q, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(u.decl_map.get(q).is_some(), "Q must map in S20b");
                },
            )
            .expect("S20b: balanced push+pop pack in late-parsed body should succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r5 Rule A-inert: moving a declaration that sets
/// `glibc_float128_alias` inside a system region refuses with
/// `MovedDeclChangesAmbientState { field: GlibcFloat128Alias }`.
#[test]
fn stage2_r5_a_inert_glibc_float128_alias() {
    let dir = Scratch::new("s2-r5-a-inert-f128");
    let hdr = dir.write(
        "sys_f128.h",
        concat!(
            "#pragma GCC system_header\n",
            "namespace Outer { }\n",
            "namespace Outer {\n",
            "namespace Inner { typedef __float128 _Float128; }\n",
            "}\n",
            "void use_f128(_Float128);\n",
        ),
    );
    let main = dir.write("t.cpp", "#include \"sys_f128.h\"\n");
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++20",
        "--target=x86_64-unknown-linux-gnu",
        main.to_str().unwrap(),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let inner = named(fe.ast, DeclKind::Namespace, "Inner")[0];
        let edit = move_into_ns_edit(fe.ast, fe.sm, &hdr, inner, "Outer", 0);
        let err =
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |_| ())
                .expect_err("moving decl setting glibc_float128_alias MUST refuse with A-inert");
        assert!(
            matches!(
                err,
                ExactPathError::InvalidMove {
                    decl,
                    reason: InvalidMoveReason::MovedDeclChangesAmbientState {
                        field: AmbientField::GlibcFloat128Alias
                    },
                    ..
                } if decl == inner
            ),
            "expected MovedDeclChangesAmbientState(GlibcFloat128Alias), got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 r5 Rule C (C-pp + C-sema + `KeptLineShift` + `Column` + changed-only
/// notes + `coordinate_read_count`): permanent tests for L1-L7, R12, T1, T2,
/// C5, same-depth `__INCLUDE_LEVEL__`, and function-name string controls.
#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r5_rule_c_probes_l1_to_l7_and_t1_t2_c5() {
    const MINIMAL_SRCLOC: &str = concat!(
        "namespace std {\n",
        "struct source_location {\n",
        "  struct __impl {\n",
        "    const char *_M_file_name;\n",
        "    const char *_M_function_name;\n",
        "    unsigned _M_line;\n",
        "    unsigned _M_column;\n",
        "  };\n",
        "  const __impl *_M_impl = nullptr;\n",
        "  static consteval source_location current(\n",
        "      const void *p = __builtin_source_location()) noexcept {\n",
        "    return source_location{static_cast<const __impl *>(p)};\n",
        "  }\n",
        "  constexpr unsigned line() const noexcept { return _M_impl ? _M_impl->_M_line : 0; }\n",
        "  constexpr unsigned column() const noexcept { return _M_impl ? _M_impl->_M_column : 0; }\n",
        "  constexpr const char *file_name() const noexcept { return _M_impl ? _M_impl->_M_file_name : \"\"; }\n",
        "  constexpr const char *function_name() const noexcept { return _M_impl ? _M_impl->_M_function_name : \"\"; }\n",
        "};\n",
        "}\n",
    );

    // Helper: move a declaration from `src_file` into the `dst_idx`-th block of
    // `namespace N` in `dst_file`.
    let move_cross_file = |p_ast: &Ast,
                           p_sm: &SourceManager,
                           src_file: &Path,
                           dst_file: &Path,
                           decl: DeclId,
                           dst_ns_name: &str,
                           dst_idx: usize|
     -> ExactPathEdit {
        let fr = p_ast.decl_extents.decl_file_range(decl, p_sm).unwrap();
        let src_text = std::fs::read_to_string(src_file).unwrap();
        let snippet = src_text[fr.start as usize..fr.end as usize].to_owned();
        let dst_text = std::fs::read_to_string(dst_file).unwrap();
        let needle = format!("namespace {dst_ns_name} {{");
        let mut search_from = 0usize;
        let mut insert_pos = None;
        for _ in 0..=dst_idx {
            let rel = dst_text[search_from..].find(&needle).unwrap();
            let open_brace = search_from + rel + needle.len();
            insert_pos = Some(open_brace as u32);
            search_from = open_brace;
        }
        let ins = insert_pos.unwrap();
        let pasted = format!(" {snippet} ");
        let target_start = ins + 1;
        let target_end = target_start + snippet.len() as u32;
        ExactPathEdit {
            file_edits: vec![
                FileEdit {
                    path: src_file.to_path_buf(),
                    replacements: vec![TextReplacement {
                        start: fr.start,
                        end: fr.end,
                        text: String::new(),
                    }],
                },
                FileEdit {
                    path: dst_file.to_path_buf(),
                    replacements: vec![TextReplacement { start: ins, end: ins, text: pasted }],
                },
            ],
            moves: vec![MovedDecl {
                decl,
                target_file: dst_file.to_path_buf(),
                target_start,
                target_end,
            }],
            paste_floor: None,
        }
    };

    // L1: kept `__LINE__` shifts line -> Ok, per-file KeptLineShift(uses=1, decls=1).
    {
        let dir = Scratch::new("s2-r5-l1");
        let code = concat!(
            "namespace N { constexpr int x =\n1; }\n",
            "constexpr int k = __LINE__;\n",
            "namespace N { }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(fe.ast, DeclKind::Var, "x")[0];
            let k = named(fe.ast, DeclKind::Var, "k")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, x, "N", 1);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(u.decl_map.get(x).is_some());
                    // Under r7 R-equal + stored-value comparison, `k` (`constexpr int k = __LINE__`)
                    // changed constant value from 3 to 2 due to the line shift, so it is evicted
                    // as ReferentUnmapped(ConstantValue) while `kept_line_shifts` still reports
                    // the shift.
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(k),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: kiln_ast::exact_map::ReferentReadKind::ConstantValue,
                                ..
                            })
                        ),
                        "L1: `k` changed constant value (3 -> 2), expected ReferentUnmapped(ConstantValue), got {:?}",
                        u.decl_map.unmapped_reason(k)
                    );
                    assert!(u.line_file_notes.is_empty());
                    assert_eq!(u.coordinate_read_count, 1);
                    assert_eq!(u.kept_line_shifts.len(), 1);
                    assert_eq!(u.kept_line_shifts[0].uses, 1);
                    assert_eq!(u.kept_line_shifts[0].declarations, 1);
                    assert_eq!(u.kept_line_shifts[0].sample_locations.len(), 1);
                    assert_eq!(u.kept_line_shifts[0].sample_locations[0].0, 3);
                },
            )
            .expect("L1 must succeed with KeptLineShift");
            assert_eq!(rep.report.errors, 0);
            assert_eq!(rep.kept_line_shifts.len(), 1);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // L2: kept `__builtin_LINE()` shifts line -> Ok, KeptLineShift(uses=1, decls=1).
    {
        let dir = Scratch::new("s2-r5-l2");
        let code = concat!(
            "namespace N { constexpr int x =\n1; }\n",
            "constexpr unsigned k = __builtin_LINE();\n",
            "namespace N { }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(fe.ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, x, "N", 1);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(u.line_file_notes.is_empty());
                    assert_eq!(u.kept_line_shifts.len(), 1);
                    assert_eq!(u.kept_line_shifts[0].uses, 1);
                    assert_eq!(u.kept_line_shifts[0].declarations, 1);
                    assert_eq!(u.coordinate_read_count, 1);
                },
            )
            .expect("L2 must succeed with KeptLineShift");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // L3: kept call of `f(unsigned l = __builtin_LINE())` whose line shifts -> KeptLineShift.
    {
        let dir = Scratch::new("s2-r5-l3");
        let code = concat!(
            "constexpr unsigned f(unsigned l = __builtin_LINE()) { return l; }\n",
            "namespace N { constexpr int x =\n1; }\n",
            "constexpr unsigned k = f();\n",
            "namespace N { }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(fe.ast, DeclKind::Var, "x")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, x, "N", 1);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(u.line_file_notes.is_empty());
                    assert_eq!(u.kept_line_shifts.len(), 1);
                    assert_eq!(u.kept_line_shifts[0].uses, 1);
                    assert_eq!(u.kept_line_shifts[0].declarations, 1);
                    assert_eq!(u.kept_line_shifts[0].sample_locations[0].0, 4);
                },
            )
            .expect("L3 must succeed with KeptLineShift");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // L4: `__builtin_FILE()` (and `__FILE__` macro form) moved from header to main file -> File note.
    {
        let dir = Scratch::new("s2-r5-l4");
        let hdr = dir.write(
            "h.h",
            "namespace N { constexpr const char *f() { return __builtin_FILE(); } constexpr const char *m() { return __FILE__; } }\n",
        );
        let main = dir.write("t.cpp", "#include \"h.h\"\nnamespace N { }\n");
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let m = named(fe.ast, DeclKind::Function, "m")[0];
            let edit_f = move_cross_file(fe.ast, fe.sm, &hdr, &main, f, "N", 0);
            let rep_f = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_f,
                |u| {
                    assert_eq!(
                        u.line_file_notes,
                        &[MovedLineFileNote { decl: f, kind: LineFileMacroKind::File, count: 1 }]
                    );
                },
            )
            .expect("L4 __builtin_FILE() cross-file move must succeed with File note");
            assert_eq!(rep_f.report.errors, 0);

            let edit_m = move_cross_file(fe.ast, fe.sm, &hdr, &main, m, "N", 0);
            let rep_m = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_m,
                |u| {
                    assert_eq!(
                        u.line_file_notes,
                        &[MovedLineFileNote { decl: m, kind: LineFileMacroKind::File, count: 1 }]
                    );
                },
            )
            .expect("L4 __FILE__ cross-file move must succeed with File note");
            assert_eq!(rep_m.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // L5: `std::source_location::current().line()` moved to a different line -> Line note.
    {
        let dir = Scratch::new("s2-r5-l5");
        let code = format!(
            "{MINIMAL_SRCLOC}\nnamespace N {{ }}\n\nnamespace N {{ constexpr unsigned f() {{ return std::source_location::current().line(); }} }}\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, f, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(
                        u.line_file_notes.contains(&MovedLineFileNote {
                            decl: f,
                            kind: LineFileMacroKind::Line,
                            count: 1
                        }),
                        "L5 must attach Line note on f, got {:?}",
                        u.line_file_notes
                    );
                },
            )
            .expect("L5 must succeed with Line note");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // L6: kept `std::meta::source_location_of(^^N::a).line()`, `a` moved -> note goes on `a`.
    {
        let dir = Scratch::new("s2-r5-l6");
        let code = format!(
            "{MINIMAL_SRCLOC}\n\
             namespace std::meta {{ using info = decltype(^^int); consteval std::source_location source_location_of(info r); }}\n\
             namespace N {{ }}\n\
             \n\
             namespace N {{ int a = 1; }}\n\
             constexpr unsigned ln = std::meta::source_location_of(^^N::a).line();\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> =
            ["-fsyntax-only", "-std=c++26", "-freflection", main.to_str().unwrap()]
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let a = named(fe.ast, DeclKind::Var, "a")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, a, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(
                        u.line_file_notes.contains(&MovedLineFileNote {
                            decl: a,
                            kind: LineFileMacroKind::Line,
                            count: 1
                        }),
                        "L6 must attach Line note on moved decl a, got {:?}",
                        u.line_file_notes
                    );
                },
            )
            .expect("L6 must succeed with Line note on a");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // L7 & R12: `__INCLUDE_LEVEL__` (macro-wrapped and direct) moved from header
    // (depth 1) to main file (depth 0) -> refuse BuiltinValueChanged(IncludeLevel).
    // Same-depth move -> Ok!
    {
        let dir = Scratch::new("s2-r5-l7-r12");
        let hdr = dir.write(
            "h.h",
            concat!(
                "#define LVL __INCLUDE_LEVEL__\n",
                "namespace N { }\n",
                "namespace N {\n",
                "constexpr int x_macro = LVL;\n",
                "constexpr int x_direct = __INCLUDE_LEVEL__;\n",
                "}\n",
            ),
        );
        let main = dir.write("t.cpp", "#include \"h.h\"\nnamespace N { }\n");
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let x_macro = named(fe.ast, DeclKind::Var, "x_macro")[0];
            let x_direct = named(fe.ast, DeclKind::Var, "x_direct")[0];

            // L7: macro-wrapped cross-depth -> BuiltinValueChanged(IncludeLevel).
            let edit_l7 = move_cross_file(fe.ast, fe.sm, &hdr, &main, x_macro, "N", 0);
            let err_l7 = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_l7,
                |_| (),
            )
            .expect_err("L7 must refuse with BuiltinValueChanged(IncludeLevel)");
            assert!(
                matches!(
                    err_l7,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::BuiltinValueChanged {
                            builtin: PositionBuiltin::IncludeLevel
                        },
                        ..
                    } if decl == x_macro
                ),
                "expected BuiltinValueChanged(IncludeLevel) for L7, got {err_l7:?}"
            );

            // R12: direct cross-depth -> BuiltinValueChanged(IncludeLevel).
            let edit_r12 = move_cross_file(fe.ast, fe.sm, &hdr, &main, x_direct, "N", 0);
            let err_r12 = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_r12,
                |_| (),
            )
            .expect_err("R12 must refuse with BuiltinValueChanged(IncludeLevel)");
            assert!(
                matches!(
                    err_r12,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::BuiltinValueChanged {
                            builtin: PositionBuiltin::IncludeLevel
                        },
                        ..
                    } if decl == x_direct
                ),
                "expected BuiltinValueChanged(IncludeLevel) for R12, got {err_r12:?}"
            );

            // Control: same-depth move inside h.h -> Ok!
            let edit_same = move_into_ns_edit(fe.ast, fe.sm, &hdr, x_direct, "N", 0);
            let rep_same = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_same,
                |u| {
                    assert!(u.decl_map.get(x_direct).is_some());
                    assert!(u.line_file_notes.is_empty());
                },
            )
            .expect("same-depth __INCLUDE_LEVEL__ move MUST stay Ok");
            assert_eq!(rep_same.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // T1: `__builtin_COLUMN()` (column changes) & `__builtin_FILE_NAME()` (cross-file)
    //     + T2: `[[gnu::annotate("tag")]]` + function-name string control.
    {
        let dir = Scratch::new("s2-r5-t1-t2-fnname");
        let hdr = dir.write(
            "h.h",
            concat!(
                "namespace N { }\n",
                "namespace N {\n",
                "    constexpr unsigned col_fn() { return __builtin_COLUMN(); }\n",
                "constexpr const char *fname_fn() { return __builtin_FILE_NAME(); }\n",
                "[[clang::annotate(\"tag\")]] int ann_var = 1;\n",
                "const char *fn_name() { return __func__; }\n",
                "const char *bfn_name() { return __builtin_FUNCTION(); }\n",
                "}\n",
            ),
        );
        let main = dir.write("t.cpp", "#include \"h.h\"\nnamespace N { }\n");
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let col_fn = named(fe.ast, DeclKind::Function, "col_fn")[0];
            let fname_fn = named(fe.ast, DeclKind::Function, "fname_fn")[0];
            let ann_var = named(fe.ast, DeclKind::Var, "ann_var")[0];
            let fn_name = named(fe.ast, DeclKind::Function, "fn_name")[0];
            let bfn_name = named(fe.ast, DeclKind::Function, "bfn_name")[0];

            // T1a: __builtin_COLUMN() moved to a different column -> Column note.
            let edit_col = move_into_ns_edit(fe.ast, fe.sm, &hdr, col_fn, "N", 0);
            let rep_col = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_col,
                |u| {
                    assert_eq!(
                        u.line_file_notes,
                        &[MovedLineFileNote {
                            decl: col_fn,
                            kind: LineFileMacroKind::Column,
                            count: 1
                        }]
                    );
                },
            )
            .expect("T1 __builtin_COLUMN() must succeed with Column note");
            assert_eq!(rep_col.report.errors, 0);

            // T1b: __builtin_FILE_NAME() moved across files -> File note.
            let edit_fn = move_cross_file(fe.ast, fe.sm, &hdr, &main, fname_fn, "N", 0);
            let rep_fn = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_fn,
                |u| {
                    assert_eq!(
                        u.line_file_notes,
                        &[MovedLineFileNote {
                            decl: fname_fn,
                            kind: LineFileMacroKind::File,
                            count: 1
                        }]
                    );
                },
            )
            .expect("T1 __builtin_FILE_NAME() must succeed with File note");
            assert_eq!(rep_fn.report.errors, 0);

            // T2: [[clang::annotate("tag")]] moved to a different line -> Line note.
            let edit_ann = move_into_ns_edit(fe.ast, fe.sm, &hdr, ann_var, "N", 0);
            let rep_ann = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_ann,
                |u| {
                    assert_eq!(
                        u.line_file_notes,
                        &[MovedLineFileNote {
                            decl: ann_var,
                            kind: LineFileMacroKind::Line,
                            count: 1
                        }]
                    );
                },
            )
            .expect("T2 [[clang::annotate]] must succeed with Line note");
            assert_eq!(rep_ann.report.errors, 0);

            // Function-name string controls: `__func__` and `__builtin_FUNCTION()`
            // MUST NOT emit coordinate notes.
            for d in [fn_name, bfn_name] {
                let edit = move_into_ns_edit(fe.ast, fe.sm, &hdr, d, "N", 0);
                let rep = run_exact_path(
                    fe.ast,
                    fe.sm,
                    &cfg,
                    "kiln++",
                    &cl,
                    opts_with_extents(),
                    &edit,
                    |u| {
                        assert!(u.decl_map.get(d).is_some());
                        assert!(
                            u.line_file_notes.is_empty(),
                            "function-name strings must emit no note, got {:?}",
                            u.line_file_notes
                        );
                    },
                )
                .expect("function-name string move must succeed");
                assert_eq!(rep.report.errors, 0);
            }
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // C5: kept `int k[__builtin_LINE()];` whose line shifts -> SignatureChanged + KeptLineShift.
    {
        let dir = Scratch::new("s2-r5-c5");
        let code = concat!(
            "namespace N { constexpr int x =\n1; }\n",
            "int k[__builtin_LINE()];\n",
            "namespace N { }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let x = named(fe.ast, DeclKind::Var, "x")[0];
            let k = named(fe.ast, DeclKind::Var, "k")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, x, "N", 1);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert_eq!(
                        u.decl_map.unmapped_reason(k),
                        Some(UnmappedReason::SignatureChanged)
                    );
                    assert_eq!(u.kept_line_shifts.len(), 1);
                    assert_eq!(
                        u.kept_line_shifts[0],
                        KeptLineShift {
                            file: u.kept_line_shifts[0].file.clone(),
                            uses: 1,
                            declarations: 1,
                            sample_locations: u.kept_line_shifts[0].sample_locations.clone(),
                        }
                    );
                },
            )
            .expect("C5 must succeed with SignatureChanged + KeptLineShift");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r5 Rule S-state: Q1 refuses with `DiagnosticStateMismatch`, while a
/// move between two regions with identical `#pragma clang diagnostic` mappings
/// stays `Ok`.
#[test]
fn stage2_r5_rule_s_state_q1_and_control() {
    // Q1: moving out of `#pragma clang diagnostic ignored "-Wincrement-bool"` -> refuses.
    {
        let dir = Scratch::new("s2-r5-q1");
        let code = concat!(
            "namespace N { }\n",
            "#pragma clang diagnostic push\n",
            "#pragma clang diagnostic ignored \"-Wincrement-bool\"\n",
            "namespace N {\n",
            "template <class T> auto probe(T x) -> decltype(++x, int{}) { return 1; }\n",
            "}\n",
            "#pragma clang diagnostic pop\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++17", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let probe = named(fe.ast, DeclKind::FunctionTemplate, "probe")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, probe, "N", 0);
            let err = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| (),
            )
            .expect_err("Q1 must refuse with DiagnosticStateMismatch");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        decl,
                        reason: InvalidMoveReason::DiagnosticStateMismatch,
                        ..
                    } if decl == probe
                ),
                "expected DiagnosticStateMismatch, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Control: two separate pragma regions with identical diagnostic mapping -> Ok!
    {
        let dir = Scratch::new("s2-r5-s-state-ok");
        let code = concat!(
            "#pragma clang diagnostic push\n",
            "#pragma clang diagnostic ignored \"-Wunused-variable\"\n",
            "namespace N { }\n",
            "#pragma clang diagnostic pop\n",
            "#pragma clang diagnostic push\n",
            "#pragma clang diagnostic ignored \"-Wunused-variable\"\n",
            "namespace N { int f() { int u = 1; return 0; } }\n",
            "#pragma clang diagnostic pop\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, f, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(u.decl_map.get(f).is_some());
                },
            )
            .expect("identical diagnostic pragma mapping must stay Ok");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r5 Item 12 (in-place-edit property):
/// - In-place rename of an opening containing `__COUNTER__`, `__LINE__`,
///   `__INCLUDE_LEVEL__`, and `#pragma clang diagnostic` is `Ok` with no refusal.
/// - Respelled qualifier changing only columns on its line gives at most a
///   `Column` note (never a `Line` or `File` note).
#[test]
fn stage2_r5_item12_in_place_edits() {
    // (a) In-place rename of a namespace opening containing __COUNTER__, __LINE__,
    //     __INCLUDE_LEVEL__, and #pragma clang diagnostic -> Ok, zero refusals,
    //     zero notes, zero KeptLineShift!
    {
        let dir = Scratch::new("s2-r5-item12-rename");
        let code = concat!(
            "namespace Old {\n",
            "#pragma clang diagnostic push\n",
            "#pragma clang diagnostic ignored \"-Wunused-variable\"\n",
            "constexpr int a = __COUNTER__;\n",
            "constexpr int b = __LINE__;\n",
            "constexpr int c = __INCLUDE_LEVEL__;\n",
            "int f() { int unused = 0; return a + b + c; }\n",
            "#pragma clang diagnostic pop\n",
            "}\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let old_pos = code.find("Old").unwrap() as u32;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![TextReplacement {
                        start: old_pos,
                        end: old_pos + 3,
                        text: "RenamedNamespace".to_owned(),
                    }],
                }],
                moves: Vec::new(),
                paste_floor: None,
            };
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(u.line_file_notes.is_empty());
                    assert!(u.kept_line_shifts.is_empty());
                    assert_eq!(u.coordinate_read_count, 2);
                },
            )
            .expect("in-place opening rename MUST stay Ok with zero refusals");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (b) Respelled qualifier changing only columns on its line:
    //     - with __builtin_LINE() + __builtin_COLUMN() in a moved decl on the SAME
    //       line -> ONLY a Column note (no Line or File note)!
    //     - with __builtin_LINE() only in a kept in-place edit -> zero shifts!
    {
        let dir = Scratch::new("s2-r5-item12-col-only");
        let code = concat!(
            "namespace A { constexpr unsigned v = 1; }\n",
            "namespace N { constexpr unsigned f() { return A::v + __builtin_LINE() + __builtin_COLUMN(); } } namespace M { }\n",
            "constexpr unsigned g() { return A::v + __builtin_LINE(); }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "f")[0];

            // Move `f` on the SAME line into `namespace M { }` with `A::v` respelled
            // to `::A::v`: line & file are identical, only column changes -> Column note only!
            let fr = fe.ast.decl_extents.decl_file_range(f, fe.sm).unwrap();
            let orig_snippet = &code[fr.start as usize..fr.end as usize];
            let respelled = orig_snippet.replace("A::v", "::A::v");
            let m_open = (code.find("namespace M {").unwrap() + "namespace M {".len()) as u32;
            let pasted = format!(" {respelled} ");
            // After removing [fr.start, fr.end), `m_open` shifts left by `fr.end - fr.start`.
            let shift = fr.end - fr.start;
            let target_start = m_open - shift + 1;
            let target_end = target_start + respelled.len() as u32;
            let edit_move = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![
                        TextReplacement { start: fr.start, end: fr.end, text: String::new() },
                        TextReplacement { start: m_open, end: m_open, text: pasted },
                    ],
                }],
                moves: vec![MovedDecl {
                    decl: f,
                    target_file: main.clone(),
                    target_start,
                    target_end,
                }],
                paste_floor: None,
            };
            let rep_move = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_move,
                |u| {
                    assert_eq!(
                        u.line_file_notes,
                        &[MovedLineFileNote { decl: f, kind: LineFileMacroKind::Column, count: 1 }],
                        "column-only respell on same line must give ONLY a Column note"
                    );
                    assert!(u.kept_line_shifts.is_empty());
                },
            )
            .expect("column-only respell must succeed");
            assert_eq!(rep_move.report.errors, 0);

            // Kept in-place qualifier respell on `g()` line (which only reads __builtin_LINE()):
            // column shifts, line unchanged -> ZERO notes, ZERO KeptLineShift!
            let g_av = code.rfind("A::v").unwrap() as u32;
            let edit_kept = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![TextReplacement {
                        start: g_av,
                        end: g_av + 4,
                        text: "::A::v".to_owned(),
                    }],
                }],
                moves: Vec::new(),
                paste_floor: None,
            };
            let rep_kept = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_kept,
                |u| {
                    assert!(u.line_file_notes.is_empty());
                    assert!(u.kept_line_shifts.is_empty());
                },
            )
            .expect("column-only respell before __builtin_LINE() must stay Ok with zero shifts");
            assert_eq!(rep_kept.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Rule C-sema (WP-5556): a source-location builtin in a macro invocation
/// reads the position of the invocation's last token, so a respelling
/// between the invocation's start and its `)` shifts the value, in a kept
/// and in a moved declaration; one after the `)` does not.
#[test]
fn builtin_in_a_macro_invocation_reads_its_last_token() {
    let dir = Scratch::new("s2-r5-macro-end");
    let code = concat!(
        "#define ID(c) c\n",
        "namespace A { constexpr unsigned v = 1; }\n",
        "unsigned g() { return ID(__builtin_COLUMN() + A::v) + A::v; }\n",
        "namespace N { unsigned f() { return ID(__builtin_COLUMN() + A::v); } }\n",
        "namespace N { }\n",
    );
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let run = |edit: &ExactPathEdit| {
            let mut seen = None;
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                edit,
                |u| {
                    seen = Some((u.line_file_notes.to_vec(), u.kept_line_shifts.to_vec()));
                },
            )
            .expect("respelling a qualifier must succeed");
            assert_eq!(rep.report.errors, 0);
            seen.expect("the unit was built")
        };
        let respell = |nth: usize| {
            let at = u32_of(code.match_indices("A::v").nth(nth).unwrap().0);
            ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![TextReplacement {
                        start: at,
                        end: at + 4,
                        text: "::A::v".to_owned(),
                    }],
                }],
                moves: Vec::new(),
                paste_floor: None,
            }
        };
        // Inside the invocation: its `)` was at 3:51.
        let (notes, shifts) = run(&respell(0));
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(shifts.len(), 1, "{shifts:?}");
        assert_eq!((shifts[0].uses, shifts[0].declarations), (1, 1));
        assert_eq!(shifts[0].sample_locations, [(3, 51)]);
        // After it.
        let (notes, shifts) = run(&respell(1));
        assert!(notes.is_empty() && shifts.is_empty(), "{notes:?} {shifts:?}");

        // Moved to the same columns of the next line but for the respelling:
        // the line did not enter the value, the column did.
        let f = named(fe.ast, DeclKind::Function, "f")[0];
        let fr = fe.ast.decl_extents.decl_file_range(f, fe.sm).unwrap();
        let old = &code[fr.start as usize..fr.end as usize];
        for (text, notes_want) in [
            (old.to_owned(), vec![]),
            (
                old.replace("A::v", "::A::v"),
                vec![MovedLineFileNote { decl: f, kind: LineFileMacroKind::Column, count: 1 }],
            ),
        ] {
            let ins = u32_of(code.rfind("namespace N {").unwrap() + "namespace N {".len());
            let target_start = ins + 1 - (fr.end - fr.start);
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![
                        TextReplacement::delete(fr.start, fr.end),
                        TextReplacement { start: ins, end: ins, text: format!(" {text}") },
                    ],
                }],
                moves: vec![MovedDecl {
                    decl: f,
                    target_file: main.clone(),
                    target_start,
                    target_end: target_start + u32_of(text.len()),
                }],
                paste_floor: None,
            };
            let (notes, shifts) = run(&edit);
            assert_eq!(notes, notes_want);
            assert!(shifts.is_empty(), "{shifts:?}");
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// Stage-2 r5 T-oracle (spec/ast.md §4.3.3, Rule T): preprocesses `P` and `P'`
/// with `token_table = true` and compares the exact preprocessed token streams
/// on every moved range and every kept range, replacing coordinate builtins
/// (`__LINE__`, `__FILE__`, `__FILE_NAME__`, `__BASE_FILE__`,
/// `__INCLUDE_LEVEL__`) with a placeholder. Any token difference on a run
/// `run_exact_path` accepted is a bug in Rule T.
#[test]
#[allow(clippy::too_many_lines, clippy::similar_names, clippy::type_complexity)]
fn stage2_r5_t_oracle_across_moves_and_macros() {
    use std::collections::BTreeSet;

    use kiln_ast::exact_map::{FileIdentity, build_file_id_map, file_identity_of_path};
    use kiln_driver::front_end::FrontEnd;
    use kiln_lex::TokKind;
    use kiln_pp::ObservedBuiltinMacroKind;
    use kiln_source::{Loc, Span};

    fn opts_t_oracle() -> FrontEndOptions {
        let mut o = opts_with_extents();
        o.token_table = true;
        o
    }

    fn canonical_tok(
        fe: &FrontEnd<'_, '_>,
        row: kiln_parse::TokenRow,
        coord_sites: &BTreeSet<(FileIdentity, u32)>,
        id_map: &BTreeMap<kiln_source::FileId, FileIdentity>,
    ) -> (Option<(FileIdentity, u32)>, String) {
        let sm = fe.sm;
        let exp = sm.expansion_loc(row.loc());
        let exp_pos = sm
            .offset_of(exp)
            .and_then(|(fid, off)| id_map.get(&fid).map(|ident| (ident.clone(), off)));
        if let Some(ref pos) = exp_pos
            && coord_sites.contains(pos)
            && row.from_macro()
            && matches!(row.kind(), TokKind::PpNumber | TokKind::StringLit(_))
        {
            return (exp_pos, "<COORD_BUILTIN>".to_owned());
        }
        let repr = match row.kind() {
            TokKind::Identifier(sym) => format!("id:{}", fe.interner.as_str(sym)),
            TokKind::Punct(p) => format!("p:{p:?}"),
            k => {
                let sp_lo = sm.spelling_loc(row.loc());
                let sp_hi = Loc::from_raw(sp_lo.to_raw().saturating_add(row.len()));
                let txt = sm.span_text(Span::new(sp_lo, sp_hi)).unwrap_or("");
                format!("{k:?}:{txt}")
            }
        };
        (exp_pos, repr)
    }

    fn coord_site_set(
        fe: &FrontEnd<'_, '_>,
        id_map: &BTreeMap<kiln_source::FileId, FileIdentity>,
    ) -> BTreeSet<(FileIdentity, u32)> {
        let mut out = BTreeSet::new();
        for u in fe.pp.observed_builtin_uses() {
            if matches!(
                u.kind,
                ObservedBuiltinMacroKind::Line
                    | ObservedBuiltinMacroKind::File
                    | ObservedBuiltinMacroKind::FileName
                    | ObservedBuiltinMacroKind::BaseFile
                    | ObservedBuiltinMacroKind::IncludeLevel
            ) && let Some(ident) = id_map.get(&u.file)
            {
                out.insert((ident.clone(), u.offset));
            }
        }
        out
    }

    fn extract_canonical_tokens(
        fe: &FrontEnd<'_, '_>,
    ) -> (BTreeMap<kiln_source::FileId, FileIdentity>, Vec<(Option<(FileIdentity, u32)>, String)>)
    {
        let table = fe.token_table.expect("token_table enabled");
        let ids = build_file_id_map(fe.sm);
        let coords = coord_site_set(fe, &ids);
        let toks = table.rows().iter().map(|&r| canonical_tok(fe, r, &coords, &ids)).collect();
        (ids, toks)
    }

    fn verify_t_oracle(
        label: &str,
        p_ast: &Ast,
        p_sm: &SourceManager,
        p_ids: &BTreeMap<kiln_source::FileId, FileIdentity>,
        p_toks: &[(Option<(FileIdentity, u32)>, String)],
        pp_fe: &FrontEnd<'_, '_>,
        edit: &ExactPathEdit,
    ) {
        let (_, pp_toks) = extract_canonical_tokens(pp_fe);

        // 1. Every moved declaration's preprocessed token stream in P must equal
        //    its preprocessed token stream in P' (with coordinate builtins replaced).
        for m in &edit.moves {
            let orig_fr = p_ast.decl_extents.decl_file_range(m.decl, p_sm).unwrap();
            let orig_file = p_ids.get(&orig_fr.file).unwrap().clone();
            let tgt_file = file_identity_of_path(&m.target_file);
            let p_moved: Vec<&str> = p_toks
                .iter()
                .filter_map(|(pos, s)| {
                    let (f, off) = pos.as_ref()?;
                    (*f == orig_file && orig_fr.start <= *off && *off < orig_fr.end)
                        .then_some(s.as_str())
                })
                .collect();
            let pp_moved: Vec<&str> = pp_toks
                .iter()
                .filter_map(|(pos, s)| {
                    let (f, off) = pos.as_ref()?;
                    (*f == tgt_file && m.target_start <= *off && *off < m.target_end)
                        .then_some(s.as_str())
                })
                .collect();
            assert_eq!(
                p_moved, pp_moved,
                "T-oracle mismatch on moved decl {:?} in '{label}'",
                m.decl
            );
        }

        // 2. All kept tokens (outside removed spans in P and outside inserted
        //    spans in P') must match identically in order!
        let mut removed_by_file: BTreeMap<FileIdentity, Vec<(u32, u32)>> = BTreeMap::new();
        let mut inserted_by_file: BTreeMap<FileIdentity, Vec<(u32, u32)>> = BTreeMap::new();
        for fe in &edit.file_edits {
            let ident = file_identity_of_path(&fe.path);
            let mut reps = fe.replacements.clone();
            reps.sort_by_key(|r| (r.start, r.end));
            let mut delta: i64 = 0;
            for r in &reps {
                if r.start < r.end {
                    removed_by_file.entry(ident.clone()).or_default().push((r.start, r.end));
                }
                let ns = u32::try_from(i64::from(r.start) + delta).unwrap();
                let ilen = u32::try_from(r.text.len()).unwrap();
                if ilen > 0 {
                    inserted_by_file.entry(ident.clone()).or_default().push((ns, ns + ilen));
                }
                delta += i64::from(ilen) - i64::from(r.end - r.start);
            }
        }
        let p_kept: Vec<&str> = p_toks
            .iter()
            .filter_map(|(pos, s)| {
                if let Some((f, off)) = pos
                    && removed_by_file
                        .get(f)
                        .is_some_and(|v| v.iter().any(|&(a, b)| a <= *off && *off < b))
                {
                    return None;
                }
                Some(s.as_str())
            })
            .collect();
        let pp_kept: Vec<&str> = pp_toks
            .iter()
            .filter_map(|(pos, s)| {
                if let Some((f, off)) = pos
                    && inserted_by_file
                        .get(f)
                        .is_some_and(|v| v.iter().any(|&(a, b)| a <= *off && *off < b))
                {
                    return None;
                }
                Some(s.as_str())
            })
            .collect();
        assert_eq!(p_kept, pp_kept, "T-oracle mismatch on kept token stream in '{label}'");
    }

    // Run T-oracle across diverse accepted exact-path edits:
    // (1) Same-file move with macros + __LINE__ + __FILE__ + __FILE_NAME__ + __BASE_FILE__.
    {
        let dir = Scratch::new("t-oracle-macros-coords");
        let code = concat!(
            "#define ADD(x, y) ((x) + (y))\n",
            "#define TAG(v) ADD((v), __LINE__)\n",
            "namespace N { }\n",
            "\n",
            "namespace N {\n",
            "constexpr int kept_before = 1;\n",
            "int moved_fn(int a) {\n",
            "  const char *f = __FILE__;\n",
            "  const char *fn = __FILE_NAME__;\n",
            "  const char *bf = __BASE_FILE__;\n",
            "  return TAG(a) + (f != nullptr) + (fn != nullptr) + (bf != nullptr);\n",
            "}\n",
            "constexpr int kept_after = __LINE__;\n",
            "}\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_t_oracle(), |p_fe| {
            let (p_ast, p_sm) = (p_fe.ast, p_fe.sm);
            let cfg = ExactPathConfig::from_front_end(p_fe);
            let (p_ids, p_toks) = extract_canonical_tokens(p_fe);
            let moved_fn = named(p_ast, DeclKind::Function, "moved_fn")[0];
            let edit = move_into_ns_edit(p_ast, p_sm, &main, moved_fn, "N", 0);
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_t_oracle(), &edit, |u| {
                verify_t_oracle(
                    "same-file-macros-coords",
                    p_ast,
                    p_sm,
                    &p_ids,
                    &p_toks,
                    u.front_end,
                    &edit,
                );
            })
            .expect("exact path should succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (2) Cross-file move from header to main file with __FILE__ + macros + template.
    {
        let dir = Scratch::new("t-oracle-cross-file");
        let hdr = dir.write(
            "h.h",
            concat!(
                "#define SCALE(x) ((x) * 2)\n",
                "namespace N {\n",
                "template <class T> T helper(T x) { return SCALE(x) + (int)(__FILE__[0]); }\n",
                "}\n",
            ),
        );
        let main = dir.write(
            "t.cpp",
            concat!(
                "#include \"h.h\"\n",
                "namespace N { }\n",
                "int use_it() { return N::helper(3); }\n",
            ),
        );
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_t_oracle(), |p_fe| {
            let (p_ast, p_sm) = (p_fe.ast, p_fe.sm);
            let cfg = ExactPathConfig::from_front_end(p_fe);
            let (p_ids, p_toks) = extract_canonical_tokens(p_fe);
            let helper = named(p_ast, DeclKind::FunctionTemplate, "helper")[0];
            let fr = p_ast.decl_extents.decl_file_range(helper, p_sm).unwrap();
            let hdr_text = std::fs::read_to_string(&hdr).unwrap();
            let snippet = hdr_text[fr.start as usize..fr.end as usize].to_owned();
            let main_text = std::fs::read_to_string(&main).unwrap();
            let ins = (main_text.find("namespace N {").unwrap() + "namespace N {".len()) as u32;
            let pasted = format!(" {snippet} ");
            let edit = ExactPathEdit {
                file_edits: vec![
                    FileEdit {
                        path: hdr.clone(),
                        replacements: vec![TextReplacement::delete(fr.start, fr.end)],
                    },
                    FileEdit {
                        path: main.clone(),
                        replacements: vec![TextReplacement::insert(ins, pasted)],
                    },
                ],
                moves: vec![MovedDecl {
                    decl: helper,
                    target_file: main.clone(),
                    target_start: ins + 1,
                    target_end: ins + 1 + snippet.len() as u32,
                }],
                paste_floor: None,
            };
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_t_oracle(), &edit, |u| {
                verify_t_oracle(
                    "cross-file-template-macro",
                    p_ast,
                    p_sm,
                    &p_ids,
                    &p_toks,
                    u.front_end,
                    &edit,
                );
            })
            .expect("cross-file move should succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (3) Same-depth header move with __INCLUDE_LEVEL__ and in-place opening rename.
    {
        let dir = Scratch::new("t-oracle-same-depth-and-rename");
        let hdr = dir.write(
            "h.h",
            concat!(
                "namespace Old {\n",
                "constexpr int lvl = __INCLUDE_LEVEL__;\n",
                "constexpr int ln = __LINE__;\n",
                "}\n",
            ),
        );
        let main = dir.write("t.cpp", "#include \"h.h\"\nint k = Old::lvl + Old::ln;\n");
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_t_oracle(), |p_fe| {
            let (p_ast, p_sm) = (p_fe.ast, p_fe.sm);
            let cfg = ExactPathConfig::from_front_end(p_fe);
            let (p_ids, p_toks) = extract_canonical_tokens(p_fe);
            let hdr_text = std::fs::read_to_string(&hdr).unwrap();
            let main_text = std::fs::read_to_string(&main).unwrap();
            let h_old = hdr_text.find("Old").unwrap() as u32;
            let m_old1 = main_text.find("Old").unwrap() as u32;
            let m_old2 = main_text.rfind("Old").unwrap() as u32;
            let edit = ExactPathEdit {
                file_edits: vec![
                    FileEdit {
                        path: hdr.clone(),
                        replacements: vec![TextReplacement {
                            start: h_old,
                            end: h_old + 3,
                            text: "NewNs".to_owned(),
                        }],
                    },
                    FileEdit {
                        path: main.clone(),
                        replacements: vec![
                            TextReplacement {
                                start: m_old1,
                                end: m_old1 + 3,
                                text: "NewNs".to_owned(),
                            },
                            TextReplacement {
                                start: m_old2,
                                end: m_old2 + 3,
                                text: "NewNs".to_owned(),
                            },
                        ],
                    },
                ],
                moves: Vec::new(),
                paste_floor: None,
            };
            run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_t_oracle(), &edit, |u| {
                verify_t_oracle(
                    "in-place-rename-with-coords",
                    p_ast,
                    p_sm,
                    &p_ids,
                    &p_toks,
                    u.front_end,
                    &edit,
                );
            })
            .expect("in-place rename should succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r6 HIGH-1: semantic function-name printers (`__PRETTY_FUNCTION__`
/// and `std::source_location::current().function_name()`) embed presumed
/// `(file, line, col)` when formatting unnamed tags or lambdas as
/// `(unnamed struct at F:L:C)` / `(lambda at F:L:C)` (`AstNames::pos_observer`
/// -> `Sema::note_pos_read`). Covers probes `N1`, `N1b`, `N1c`
/// (`-fclang-compat=22`), `N1d`, `N1e` (control), and `N2`.
#[test]
fn stage2_r6_high1_function_name_hidden_positions() {
    const H: &str = "constexpr unsigned hs(const char* s){unsigned r=0; for(;*s;++s) r = r*131u + (unsigned char)*s; return r;}\n";
    const MINIMAL_SRCLOC: &str = concat!(
        "namespace std {\n",
        "struct source_location {\n",
        "  struct __impl {\n",
        "    const char *_M_file_name;\n",
        "    const char *_M_function_name;\n",
        "    unsigned _M_line;\n",
        "    unsigned _M_column;\n",
        "  };\n",
        "  const __impl *_M_impl = nullptr;\n",
        "  static consteval source_location current(\n",
        "      const void *p = __builtin_source_location()) noexcept {\n",
        "    return source_location{static_cast<const __impl *>(p)};\n",
        "  }\n",
        "  constexpr unsigned line() const noexcept { return _M_impl ? _M_impl->_M_line : 0; }\n",
        "  constexpr unsigned column() const noexcept { return _M_impl ? _M_impl->_M_column : 0; }\n",
        "  constexpr const char *file_name() const noexcept { return _M_impl ? _M_impl->_M_file_name : \"\"; }\n",
        "  constexpr const char *function_name() const noexcept { return _M_impl ? _M_impl->_M_function_name : \"\"; }\n",
        "};\n",
        "}\n",
    );

    // N1: moved unnamed struct formatted by __PRETTY_FUNCTION__ -> MovedLineFileNote on `s`.
    {
        let dir = Scratch::new("s2-r6-n1");
        let code = format!(
            "{H}template<class T> constexpr const char* pf() {{ return __PRETTY_FUNCTION__; }}\n\
             namespace N {{ }}\n\n\n\
             namespace N {{ inline constexpr struct {{ int a; }} s{{}}; }}\n\
             constexpr unsigned k = hs(pf<decltype(N::s)>());\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let s = named(fe.ast, DeclKind::Var, "s")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, s, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(
                        u.coordinate_read_count >= 1,
                        "N1 must record the unnamed struct coordinate read"
                    );
                    assert!(
                        u.line_file_notes.iter().any(|n| {
                            n.decl == s && n.kind == LineFileMacroKind::Line && n.count >= 1
                        }),
                        "N1 must report Line note on moved `s`, got notes={:?} shifts={:?}",
                        u.line_file_notes,
                        u.kept_line_shifts
                    );
                },
            )
            .expect("N1 should succeed with coordinate note");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // N1b (default clang-19 compat) and N1c (`-fclang-compat=22`): moved lambda
    // formatted by __PRETTY_FUNCTION__ -> MovedLineFileNote on `lam`.
    for (tag, extra_flag) in [("s2-r6-n1b", None), ("s2-r6-n1c", Some("-fclang-compat=22"))] {
        let dir = Scratch::new(tag);
        let code = format!(
            "{H}template<class T> constexpr const char* pf() {{ return __PRETTY_FUNCTION__; }}\n\
             namespace N {{ }}\n\n\n\
             namespace N {{ inline constexpr auto lam = [] {{ return 1; }}; }}\n\
             constexpr unsigned k = hs(pf<decltype(N::lam)>());\n"
        );
        let main = dir.write("t.cpp", &code);
        let mut cl = vec!["-fsyntax-only".to_owned(), "-std=c++20".to_owned()];
        if let Some(flag) = extra_flag {
            cl.push(flag.to_owned());
        }
        cl.push(main.to_str().unwrap().to_owned());
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let lam = named(fe.ast, DeclKind::Var, "lam")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, lam, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(
                        u.coordinate_read_count >= 1,
                        "{tag} must record the lambda coordinate read"
                    );
                    assert!(
                        u.line_file_notes.iter().any(|n| {
                            n.decl == lam && n.kind == LineFileMacroKind::Line && n.count >= 1
                        }),
                        "{tag} must report Line note on moved `lam`, got notes={:?} shifts={:?}",
                        u.line_file_notes,
                        u.kept_line_shifts
                    );
                },
            )
            .unwrap_or_else(|e| panic!("{tag} should succeed with coordinate note, got {e:?}"));
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // N1d: kept unnamed struct shifts down a line when unrelated `m` moves above it ->
    // KeptLineShift fires (nothing formatted moved!).
    {
        let dir = Scratch::new("s2-r6-n1d");
        let code = format!(
            "{H}template<class T> constexpr const char* pf() {{ return __PRETTY_FUNCTION__; }}\n\
             namespace D {{ }}\n\
             inline constexpr struct {{ int a; }} s{{}};\n\
             constexpr unsigned k = hs(pf<decltype(s)>());\n\
             namespace N {{ constexpr int m =\n 1; }}\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let m = named(fe.ast, DeclKind::Var, "m")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, m, "D", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(
                        u.coordinate_read_count >= 1,
                        "N1d must record kept unnamed struct coordinate read"
                    );
                    assert!(
                        u.line_file_notes.is_empty(),
                        "N1d moved `m` has no coordinate reads, got {:?}",
                        u.line_file_notes
                    );
                    assert_eq!(
                        u.kept_line_shifts.len(),
                        1,
                        "N1d must report KeptLineShift for shifted unnamed struct `s`, got {:?}",
                        u.kept_line_shifts
                    );
                    assert!(u.kept_line_shifts[0].uses >= 1);
                    assert!(u.kept_line_shifts[0].declarations >= 1);
                },
            )
            .expect("N1d should succeed with KeptLineShift");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // N1e (control): moved unnamed enum enumerator as NTTP (`template<auto V> pf<N::e>()`) ->
    // prints enumerator name without `(unnamed enum at F:L:C)`, so 0 coordinate reads & 0 notes.
    {
        let dir = Scratch::new("s2-r6-n1e");
        let code = format!(
            "{H}template<auto V> constexpr const char* pf() {{ return __PRETTY_FUNCTION__; }}\n\
             namespace N {{ }}\n\n\n\
             namespace N {{ enum {{ e = 7 }}; }}\n\
             constexpr unsigned k = hs(pf<N::e>());\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let enm = fe
                .ast
                .decls
                .ids()
                .find(|&d| fe.ast.decls.get(d).kind() == DeclKind::Enum)
                .expect("unnamed enum");
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, enm, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert_eq!(
                        u.coordinate_read_count, 0,
                        "N1e control should have 0 coordinate reads"
                    );
                    assert!(u.line_file_notes.is_empty(), "N1e control should emit no notes");
                    assert!(u.kept_line_shifts.is_empty(), "N1e control should emit no shifts");
                },
            )
            .expect("N1e control should succeed cleanly");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // N2: moved unnamed struct formatted by `std::source_location::current().function_name()` ->
    // MovedLineFileNote on `s`.
    {
        let dir = Scratch::new("s2-r6-n2");
        let code = format!(
            "{MINIMAL_SRCLOC}{H}\
             template<class T> constexpr const char* fnm() {{ return std::source_location::current().function_name(); }}\n\
             namespace N {{ }}\n\n\n\
             namespace N {{ inline constexpr struct {{ int a; }} s{{}}; }}\n\
             constexpr unsigned k = hs(fnm<decltype(N::s)>());\n"
        );
        let main = dir.write("t.cpp", &code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let s = named(fe.ast, DeclKind::Var, "s")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, s, "N", 0);
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    assert!(
                        u.coordinate_read_count >= 1,
                        "N2 must record source_location::function_name unnamed-struct read"
                    );
                    assert!(
                        u.line_file_notes.iter().any(|n| {
                            n.decl == s && n.kind == LineFileMacroKind::Line && n.count >= 1
                        }),
                        "N2 must report Line note on moved `s`, got notes={:?} shifts={:?}",
                        u.line_file_notes,
                        u.kept_line_shifts
                    );
                },
            )
            .expect("N2 should succeed with coordinate note");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r6 MED-1: for kept declarations, `MAPPED` guarantees both identity
/// AND value are unchanged. Any kept declaration that directly or transitively
/// reads an unmapped referent's constant value, layout, access/satisfaction, or
/// overload outcome receives `UnmappedReason::ReferentUnmapped { referent, read }`
/// with exact closed `ReferentReadKind`, while pointer/reference/unevaluated
/// non-reading mentions stay `MAPPED`. Also verifies in-class and
/// template-default lambda closure numbering after reorders.
#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r6_med1_referent_unmapped_reads() {
    use kiln_driver::exact_path::{ReferentReadKind, UnmappedReferent};

    // Helper: replace exact substring `from` with `to` in `t.cpp`.
    let replace_once = |path: &Path, src: &str, from: &str, to: &str| -> ExactPathEdit {
        let start = src.find(from).unwrap_or_else(|| panic!("missing `{from}` in:\n{src}")) as u32;
        let end = start + from.len() as u32;
        ExactPathEdit {
            file_edits: vec![FileEdit {
                path: path.to_path_buf(),
                replacements: vec![TextReplacement::new(start, end, to)],
            }],
            moves: Vec::new(),
            paste_floor: None,
        }
    };

    // (1) O1: `private -> public` flips concept `HasX<S>` -> BOTH first check
    //     and `sat_cache`-hit second check become `ReferentUnmapped { AccessOrSatisfaction }`.
    {
        let dir = Scratch::new("s2-r6-med1-o1");
        let code = concat!(
            "struct S;\n",
            "struct S { private: int x; };\n",
            "template<class T> concept HasX = requires(T t) { t.x; };\n",
            "constexpr bool ok1 = HasX<S>;\n",
            "constexpr bool ok2 = HasX<S>;\n",
            "S *ptr_only = nullptr;\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let ok1 = named(fe.ast, DeclKind::Var, "ok1")[0];
            let ok2 = named(fe.ast, DeclKind::Var, "ok2")[0];
            let ptr_only = named(fe.ast, DeclKind::Var, "ptr_only")[0];
            let edit = replace_once(&main, code, "private:", "public:");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(ok1),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::AccessOrSatisfaction,
                                ..
                            })
                        ),
                        "O1: ok1 must be ReferentUnmapped(AccessOrSatisfaction), got {:?}",
                        u.decl_map.unmapped_reason(ok1)
                    );
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(ok2),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::AccessOrSatisfaction,
                                ..
                            })
                        ),
                        "O1: sat_cache-hit ok2 must also be ReferentUnmapped(AccessOrSatisfaction), got {:?}",
                        u.decl_map.unmapped_reason(ok2)
                    );
                    assert!(
                        u.decl_map.get(ptr_only).is_some(),
                        "O1 negative control: S* ptr_only must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(ptr_only)
                    );
                },
            )
            .expect("O1 exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (2) O2: field reorder changes `offsetof` and `sizeof` -> `ReferentUnmapped { Layout }`,
    //     plus transitive chain `sz -> k2 -> k3` (`ConstantValue`) and negative controls
    //     (`S*`, `S&`, `decltype` of pointer member, `sizeof(S*)`, ptr-only fn body) stay MAPPED.
    {
        let dir = Scratch::new("s2-r6-med1-o2");
        let code = concat!(
            "struct S;\n",
            "struct S { char a; int b; char c; };\n",
            "constexpr unsigned long sz = sizeof(S);\n",
            "constexpr unsigned long off = __builtin_offsetof(S, b);\n",
            "constexpr unsigned long k2 = sz + 1;\n",
            "constexpr unsigned long k3 = k2 * 2;\n",
            "S *p_var = nullptr;\n",
            "S &ref_fn(S &r) { return r; }\n",
            "struct Holder { S *ptr; };\n",
            "using PtrMemberType = decltype(Holder{}.ptr);\n",
            "constexpr unsigned long ptr_sz = sizeof(S*);\n",
            "void ptr_body_only() { S *local_p = nullptr; (void)local_p; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let s_def = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    fe.ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && fe.ast.definition(d) == Some(d)
                        && fe
                            .ast
                            .names
                            .simple_spelling(fe.ast.decls.get(d).name(), fe.ast.symbols())
                            .as_deref()
                            == Some("S")
                })
                .expect("S definition");
            let sz = named(fe.ast, DeclKind::Var, "sz")[0];
            let off = named(fe.ast, DeclKind::Var, "off")[0];
            let k2 = named(fe.ast, DeclKind::Var, "k2")[0];
            let k3 = named(fe.ast, DeclKind::Var, "k3")[0];
            let p_var = named(fe.ast, DeclKind::Var, "p_var")[0];
            let ref_fn = named(fe.ast, DeclKind::Function, "ref_fn")[0];
            let ptr_member_ty = named(fe.ast, DeclKind::TypeAlias, "PtrMemberType")[0];
            let ptr_sz = named(fe.ast, DeclKind::Var, "ptr_sz")[0];
            let ptr_body_only = named(fe.ast, DeclKind::Function, "ptr_body_only")[0];
            let edit =
                replace_once(&main, code, "char a; int b; char c;", "char a; char c; int b;");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert_eq!(
                        u.decl_map.unmapped_reason(sz),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Decl(s_def),
                            read: ReferentReadKind::Layout,
                        }),
                        "O2: sizeof(S) must be ReferentUnmapped(Layout)"
                    );
                    assert_eq!(
                        u.decl_map.unmapped_reason(off),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Decl(s_def),
                            read: ReferentReadKind::Layout,
                        }),
                        "O2: offsetof(S, b) must be ReferentUnmapped(Layout)"
                    );
                    assert_eq!(
                        u.decl_map.unmapped_reason(k2),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Decl(sz),
                            read: ReferentReadKind::ConstantValue,
                        }),
                        "transitive k2 reading sz must be ReferentUnmapped(ConstantValue)"
                    );
                    assert_eq!(
                        u.decl_map.unmapped_reason(k3),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Decl(k2),
                            read: ReferentReadKind::ConstantValue,
                        }),
                        "transitive k3 reading k2 must be ReferentUnmapped(ConstantValue)"
                    );
                    assert!(
                        u.decl_map.get(p_var).is_some(),
                        "S* p_var must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(p_var)
                    );
                    assert!(
                        u.decl_map.get(ref_fn).is_some(),
                        "S& ref_fn must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(ref_fn)
                    );
                    assert!(
                        u.decl_map.get(ptr_member_ty).is_some(),
                        "decltype(Holder{{}}.ptr) must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(ptr_member_ty)
                    );
                    assert!(
                        u.decl_map.get(ptr_sz).is_some(),
                        "sizeof(S*) must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(ptr_sz)
                    );
                    assert!(
                        u.decl_map.get(ptr_body_only).is_some(),
                        "ptr_body_only must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(ptr_body_only)
                    );
                },
            )
            .expect("O2 exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (3) Constant value through a kept `constexpr` function -> `ConstantValue`,
    //     including multiple callers hitting already-compiled bytecode.
    {
        let dir = Scratch::new("s2-r6-med1-const-fn");
        let code = concat!(
            "struct Cfg { static constexpr int val = 10; };\n",
            "constexpr int get_val() { return Cfg::val + 1; }\n",
            "constexpr int c1 = get_val();\n",
            "constexpr int c2 = get_val();\n",
            "constexpr int unrelated = 42;\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let get_val = named(fe.ast, DeclKind::Function, "get_val")[0];
            let c1 = named(fe.ast, DeclKind::Var, "c1")[0];
            let c2 = named(fe.ast, DeclKind::Var, "c2")[0];
            let unrelated = named(fe.ast, DeclKind::Var, "unrelated")[0];
            let edit = replace_once(&main, code, "val = 10", "val = 99");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(get_val),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::ConstantValue,
                                ..
                            })
                        ),
                        "get_val must be ReferentUnmapped(ConstantValue), got {:?}",
                        u.decl_map.unmapped_reason(get_val)
                    );
                    assert_eq!(
                        u.decl_map.unmapped_reason(c1),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Decl(get_val),
                            read: ReferentReadKind::ConstantValue,
                        })
                    );
                    assert_eq!(
                        u.decl_map.unmapped_reason(c2),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Decl(get_val),
                            read: ReferentReadKind::ConstantValue,
                        })
                    );
                    assert!(u.decl_map.get(unrelated).is_some());
                },
            )
            .expect("const-fn exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (4) Overload outcome flipping because of access:
    //     - `constexpr int chosen = pick<S>(0);` flips value `2 -> 1` -> `ReferentUnmapped(ConstantValue)`.
    //     - Non-`constexpr` `int run_chosen()` reports the changed overload selection via
    //       written-reference projection (`pick(...)` -> `pick(int)`), replacing r6 `OverloadOutcome`.
    {
        let dir = Scratch::new("s2-r6-med1-overload-access");
        let code = concat!(
            "struct S;\n",
            "struct S { private: static int probe(int); };\n",
            "template<class T> constexpr auto pick(int) -> decltype(T::probe(0), 1) { return 1; }\n",
            "template<class T> constexpr int pick(...) { return 2; }\n",
            "constexpr int chosen = pick<S>(0);\n",
            "int run_chosen() { return pick<S>(0); }\n",
            "S *untouched_ptr = nullptr;\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let mut opts = opts_with_extents();
        opts.written_refs = true;
        let r = run_front_end("kiln++", &cl, opts.clone(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let chosen = named(fe.ast, DeclKind::Var, "chosen")[0];
            let run_chosen = named(fe.ast, DeclKind::Function, "run_chosen")[0];
            let untouched_ptr = named(fe.ast, DeclKind::Var, "untouched_ptr")[0];
            let before_pick_tmpl = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(_, wr)| {
                    if wr.enclosing != Some(run_chosen) {
                        return None;
                    }
                    let e = wr.entity?;
                    let tmpl = fe.ast.spec_info(e).map_or(e, |(_, sp)| sp.template);
                    let name = fe
                        .ast
                        .names
                        .simple_spelling(fe.ast.decls.get(tmpl).name(), fe.ast.symbols())?;
                    (name == "pick").then_some(tmpl)
                })
                .expect("written ref to `pick` in run_chosen (P)");
            let edit = replace_once(&main, code, "private:", "public:");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts.clone(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(chosen),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::ConstantValue,
                                ..
                            })
                        ),
                        "constexpr overload flipped by access must be ReferentUnmapped(ConstantValue), got {:?}",
                        u.decl_map.unmapped_reason(chosen)
                    );
                    let pp_run = u.decl_map.get(run_chosen).expect("run_chosen stays mapped");
                    let after_pick_tmpl = u
                        .front_end
                        .ast
                        .written_refs
                        .iter()
                        .find_map(|(_, wr)| {
                            if wr.enclosing != Some(pp_run) {
                                return None;
                            }
                            let e = wr.entity?;
                            let tmpl =
                                u.front_end.ast.spec_info(e).map_or(e, |(_, sp)| sp.template);
                            let name = u.front_end.ast.names.simple_spelling(
                                u.front_end.ast.decls.get(tmpl).name(),
                                u.front_end.ast.symbols(),
                            )?;
                            (name == "pick").then_some(tmpl)
                        })
                        .expect("written ref to `pick` in run_chosen (P')");
                    let projected = u.decl_map.pre_image(after_pick_tmpl);
                    assert_ne!(
                        projected,
                        Some(before_pick_tmpl),
                        "written-reference projection must report changed overload selection (P={before_pick_tmpl:?}, projected={projected:?})"
                    );
                    assert!(
                        u.decl_map.get(untouched_ptr).is_some(),
                        "S* untouched_ptr must stay MAPPED"
                    );
                },
            )
            .expect("overload-access exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (5) In-class lambda numbering after a member reorder:
    //     (a) Reordering NSDMI lambdas inside a class template unmaps the class,
    //         its members/closures, AND any layout-sensitive dependent (`offsetof`).
    {
        let dir = Scratch::new("s2-r6-med1-inclass-lambda");
        let code = concat!(
            "template<class T>\n",
            "struct Box {\n",
            "  int a = [] { return 1; }();\n",
            "  int b = [] { return 2; }();\n",
            "};\n",
            "constexpr unsigned long off_a = __builtin_offsetof(Box<int>, a);\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let off_a = named(fe.ast, DeclKind::Var, "off_a")[0];
            let edit = replace_once(
                &main,
                code,
                "  int a = [] { return 1; }();\n  int b = [] { return 2; }();",
                "  int b = [] { return 2; }();\n  int a = [] { return 1; }();",
            );
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(off_a),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::Layout,
                                ..
                            })
                        ),
                        "kept off_a depending on reordered NSDMI fields must be ReferentUnmapped(Layout), got {:?}",
                        u.decl_map.unmapped_reason(off_a)
                    );
                },
            )
            .expect("in-class lambda reorder exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    //     (b) Reordering instantiations (`a_inst` moved past `b_inst`) of two
    //         class templates with default-template-argument lambdas in the
    //         same namespace `N` swaps both closures' Itanium mangling numbers
    //         (1 <-> 2) even though neither template `A` nor `B` moved -> both
    //         closures fail I-sig with `SignatureChanged` instead of silently
    //         mapping, and kept `b_inst` is unmapped too.
    {
        let dir = Scratch::new("s2-r6-med1-ns-lambda-num");
        let code = concat!(
            "namespace N {\n",
            "template<class T = decltype([] { return 1; })> struct A { int x; };\n",
            "template<class T = decltype([] { return 2; })> struct B { int y; };\n",
            "}\n",
            "namespace Use {\n",
            "N::A<> a_inst;\n",
            "N::B<> b_inst;\n",
            "}\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let a_inst = named(fe.ast, DeclKind::Var, "a_inst")[0];
            let b_inst = named(fe.ast, DeclKind::Var, "b_inst")[0];
            let edit = move_into_ns_edit(fe.ast, fe.sm, &main, a_inst, "Use", 0);
            let closures: Vec<(DeclId, u32)> = fe
                .ast
                .decls
                .ids()
                .filter_map(|d| {
                    let l = fe.ast.closure_lambda(d)?;
                    let num = fe.ast.exprs.lambdas.get(l).mangling.number;
                    (num > 0).then_some((d, num))
                })
                .collect();
            assert_eq!(closures.len(), 2, "expected 2 numbered default-arg lambda closures");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for &(c, num) in &closures {
                        assert!(
                            u.decl_map.get(c).is_none(),
                            "renumbered lambda closure {c:?} (old num {num}) MUST NOT silently stay mapped"
                        );
                        assert_eq!(
                            u.decl_map.unmapped_reason(c),
                            Some(UnmappedReason::SignatureChanged),
                            "renumbered lambda closure {c:?} (old num {num}) must report SignatureChanged"
                        );
                    }
                    assert!(
                        u.decl_map.get(b_inst).is_none(),
                        "kept b_inst depending on renumbered closure must not silently stay mapped"
                    );
                },
            )
            .expect("namespace default-arg lambda move should succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r7 mechanism test: verifies that BOTH readers of the same cached
/// layout (`Ast::layouts` / `SealedLayoutCache`) AND BOTH readers of the same
/// cached satisfaction (`SealedSatCache`) receive the answer on cache hit, and
/// that turning a cache miss into a cache hit on an unchanged type/concept
/// produces ZERO false evictions.
#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r7_cache_hit_layout_and_sat_both_readers_receive_answer() {
    use kiln_driver::exact_path::ReferentReadKind;

    let replace_once = |path: &Path, src: &str, from: &str, to: &str| -> ExactPathEdit {
        let start = src.find(from).unwrap_or_else(|| panic!("missing `{from}` in:\n{src}")) as u32;
        let end = start + from.len() as u32;
        ExactPathEdit {
            file_edits: vec![FileEdit {
                path: path.to_path_buf(),
                replacements: vec![TextReplacement::new(start, end, to)],
            }],
            moves: Vec::new(),
            paste_floor: None,
        }
    };

    // (1) Two non-constexpr functions reading sizeof(S) (no `with_oven` — pure
    //     layout cache miss on `sz_fn1`, cache HIT on `sz_fn2`), plus two
    //     readers of `HasX<S>` (`sat_cache` miss on `sat1`, cache HIT on `sat2`).
    {
        let dir = Scratch::new("s2-r7-cache-hit-both");
        let code = concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "unsigned long sz_fn1() { return sizeof(S); }\n",
            "unsigned long sz_fn2() { return sizeof(S); }\n",
            "struct C;\n",
            "struct C { private: int x; };\n",
            "template<class T> concept HasX = requires(T t) { t.x; };\n",
            "bool sat_fn1() { return HasX<C>; }\n",
            "bool sat_fn2() { return HasX<C>; }\n",
            "struct Stable { int a; };\n",
            "unsigned long stable_sz() { return sizeof(Stable); }\n",
            "bool stable_sat() { return HasX<Stable>; }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let sz_fn1 = named(fe.ast, DeclKind::Function, "sz_fn1")[0];
            let sz_fn2 = named(fe.ast, DeclKind::Function, "sz_fn2")[0];
            let sat_fn1 = named(fe.ast, DeclKind::Function, "sat_fn1")[0];
            let sat_fn2 = named(fe.ast, DeclKind::Function, "sat_fn2")[0];
            let stable_sz = named(fe.ast, DeclKind::Function, "stable_sz")[0];
            let stable_sat = named(fe.ast, DeclKind::Function, "stable_sat")[0];

            // Verify both cache-miss and cache-hit readers recorded non-zero digests.
            assert_ne!(
                fe.answers.get(sz_fn1).map_or(0, |a| a.layout_digest),
                0,
                "first layout reader sz_fn1 must record layout_digest"
            );
            assert_ne!(
                fe.answers.get(sz_fn2).map_or(0, |a| a.layout_digest),
                0,
                "cache-hit layout reader sz_fn2 must ALSO record layout_digest"
            );
            assert_eq!(
                fe.answers.get(sz_fn1).map(|a| a.layout_digest),
                fe.answers.get(sz_fn2).map(|a| a.layout_digest),
                "cache-miss and cache-hit layout readers of S must record identical digests"
            );
            assert_ne!(
                fe.answers.get(sat_fn1).map_or(0, |a| a.sat_digest),
                0,
                "first sat reader sat_fn1 must record sat_digest"
            );
            assert_ne!(
                fe.answers.get(sat_fn2).map_or(0, |a| a.sat_digest),
                0,
                "cache-hit sat reader sat_fn2 must ALSO record sat_digest"
            );
            assert_eq!(
                fe.answers.get(sat_fn1).map(|a| a.sat_digest),
                fe.answers.get(sat_fn2).map(|a| a.sat_digest),
                "cache-miss and cache-hit sat readers of HasX<C> must record identical digests"
            );

            // Edit S's layout: BOTH sz_fn1 and sz_fn2 must become ReferentUnmapped(Layout).
            let edit_s =
                replace_once(&main, code, "char c; int i; char d;", "char c; char d; int i;");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_s,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for (label, d) in [("sz_fn1", sz_fn1), ("sz_fn2", sz_fn2)] {
                        assert!(
                            matches!(
                                u.decl_map.unmapped_reason(d),
                                Some(UnmappedReason::ReferentUnmapped {
                                    read: ReferentReadKind::Layout,
                                    ..
                                })
                            ),
                            "{label} must be ReferentUnmapped(Layout), got {:?}",
                            u.decl_map.unmapped_reason(d)
                        );
                    }
                    assert!(u.decl_map.get(stable_sz).is_some(), "stable_sz must stay MAPPED");
                    assert!(u.decl_map.get(stable_sat).is_some(), "stable_sat must stay MAPPED");
                },
            )
            .expect("layout cache hit exact_path must succeed");
            assert_eq!(rep.report.errors, 0);

            // Edit C's access: BOTH sat_fn1 and sat_fn2 must become ReferentUnmapped(AccessOrSatisfaction).
            let edit_c = replace_once(&main, code, "private:", "public:");
            let rep2 = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_c,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for (label, d) in [("sat_fn1", sat_fn1), ("sat_fn2", sat_fn2)] {
                        assert!(
                            matches!(
                                u.decl_map.unmapped_reason(d),
                                Some(UnmappedReason::ReferentUnmapped {
                                    read: ReferentReadKind::AccessOrSatisfaction,
                                    ..
                                })
                            ),
                            "{label} must be ReferentUnmapped(AccessOrSatisfaction), got {:?}",
                            u.decl_map.unmapped_reason(d)
                        );
                    }
                    assert!(u.decl_map.get(stable_sz).is_some(), "stable_sz must stay MAPPED");
                    assert!(u.decl_map.get(stable_sat).is_some(), "stable_sat must stay MAPPED");
                },
            )
            .expect("sat cache hit exact_path must succeed");
            assert_eq!(rep2.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (2) Memoization-invariance negative control: inserting earlier callers
    //     that prime `Ast::layouts`, `sat_cache`, and `Oven` memo BEFORE kept
    //     declarations turns misses in `P` into cache hits in `P'` — all kept
    //     declarations MUST stay MAPPED!
    {
        let dir = Scratch::new("s2-r7-cache-invariance");
        let code = concat!(
            "struct Stable { char a; int b; };\n",
            "template<class T> concept Big = (sizeof(T) >= 4);\n",
            "constexpr int helper() { return sizeof(Stable) + 1; }\n",
            "// INSERT_HERE\n",
            "constexpr bool keep_sat = Big<Stable>;\n",
            "constexpr int keep_val = helper();\n",
            "unsigned long keep_lay() { return sizeof(Stable); }\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let keep_sat = named(fe.ast, DeclKind::Var, "keep_sat")[0];
            let keep_val = named(fe.ast, DeclKind::Var, "keep_val")[0];
            let keep_lay = named(fe.ast, DeclKind::Function, "keep_lay")[0];
            let edit = replace_once(
                &main,
                code,
                "// INSERT_HERE",
                "constexpr bool prime_sat = Big<Stable>;\nconstexpr int prime_val = helper();\nunsigned long prime_lay() { return sizeof(Stable); }",
            );
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert!(
                        u.decl_map.get(keep_sat).is_some(),
                        "keep_sat must stay MAPPED when sat_cache miss becomes hit, got {:?}",
                        u.decl_map.unmapped_reason(keep_sat)
                    );
                    assert!(
                        u.decl_map.get(keep_val).is_some(),
                        "keep_val must stay MAPPED when Oven memo miss becomes hit, got {:?}",
                        u.decl_map.unmapped_reason(keep_val)
                    );
                    assert!(
                        u.decl_map.get(keep_lay).is_some(),
                        "keep_lay must stay MAPPED when layout cache miss becomes hit, got {:?}",
                        u.decl_map.unmapped_reason(keep_lay)
                    );
                },
            )
            .expect("cache invariance exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}

/// Stage-2 r7 regression suite covering all 4 round-6 HIGH escapes:
/// 1. Indirect calls (`Callee::Ind` fn ptr, `Callee::Virtual` override, `= g` / `&g`).
/// 2. Values carried in types (`using Arr = char[sizeof(S)]`, `typedef I<sizeof(S)> A; A::v`,
///    `char arr[sizeof(S)]; sizeof(arr)`, `struct K { char buf[sizeof(S)]; }`).
/// 3. Layout cache hit (two holders of `S` and two layout readers — second MUST also be unmapped).
/// 4. Reflection queries (`identifier_of`, `offset_of`, `size_of` over `members_of`).
#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r7_four_r6_high_escapes() {
    use kiln_driver::exact_path::{ReferentReadKind, UnmappedReferent};

    let replace_once = |path: &Path, src: &str, from: &str, to: &str| -> ExactPathEdit {
        let start = src.find(from).unwrap_or_else(|| panic!("missing `{from}` in:\n{src}")) as u32;
        let end = start + from.len() as u32;
        ExactPathEdit {
            file_edits: vec![FileEdit {
                path: path.to_path_buf(),
                replacements: vec![TextReplacement::new(start, end, to)],
            }],
            moves: Vec::new(),
            paste_floor: None,
        }
    };

    // (1) Indirect calls: `Callee::Ind` fn ptr, `Callee::Virtual` override, `= g` / `&g`.
    {
        let dir = Scratch::new("s2-r7-escape1-indirect");
        let code = concat!(
            "constexpr int g();\n",
            "constexpr int g() { return 11; }\n",
            "constexpr int (*fp)() = g;\n",
            "constexpr int (*fp_amp)() = &g;\n",
            "constexpr int r_ind = fp();\n",
            "constexpr int r_ind_amp = fp_amp();\n",
            "constexpr int apply(int (*fn)()) { return fn(); }\n",
            "constexpr int r_hof1 = apply(g);\n",
            "constexpr int r_hof2 = apply(&g);\n",
            "struct Base { virtual constexpr int v() const { return 1; } };\n",
            "struct Der : Base { constexpr int v() const override { return 2; } };\n",
            "constexpr int call_virt(const Base& b) { return b.v(); }\n",
            "constexpr int r_virt = call_virt(Der{});\n",
            "constexpr int untouched = 77;\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let r_ind = named(fe.ast, DeclKind::Var, "r_ind")[0];
            let r_ind_amp = named(fe.ast, DeclKind::Var, "r_ind_amp")[0];
            let r_hof1 = named(fe.ast, DeclKind::Var, "r_hof1")[0];
            let r_hof2 = named(fe.ast, DeclKind::Var, "r_hof2")[0];
            let r_virt = named(fe.ast, DeclKind::Var, "r_virt")[0];
            let untouched = named(fe.ast, DeclKind::Var, "untouched")[0];

            // Edit `g()` body: catches fn ptr (`Callee::Ind`) and `= g` / `&g` higher-order.
            let edit_g = replace_once(&main, code, "return 11;", "return 99;");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_g,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for (label, d) in [
                        ("r_ind", r_ind),
                        ("r_ind_amp", r_ind_amp),
                        ("r_hof1", r_hof1),
                        ("r_hof2", r_hof2),
                    ] {
                        assert!(
                            matches!(
                                u.decl_map.unmapped_reason(d),
                                Some(UnmappedReason::ReferentUnmapped {
                                    read: ReferentReadKind::ConstantValue,
                                    ..
                                })
                            ),
                            "Escape #1: {label} must be ReferentUnmapped(ConstantValue), got {:?}",
                            u.decl_map.unmapped_reason(d)
                        );
                    }
                    // `r_ind` calls through kept `fp` (since `constexpr int g();` forward decl
                    // stays mapped!), so `r_ind` is unmapped with `Unattributed` and counted
                    // in `unattributed_referent_count` (A2: Unattributed ALWAYS means NOT mapped).
                    assert_eq!(
                        u.decl_map.unmapped_reason(r_ind),
                        Some(UnmappedReason::ReferentUnmapped {
                            referent: UnmappedReferent::Unattributed,
                            read: ReferentReadKind::ConstantValue,
                        })
                    );
                    assert!(
                        u.unattributed_referent_count >= 2,
                        "expected unattributed_referent_count >= 2 for r_ind/r_ind_amp, got {}",
                        u.unattributed_referent_count
                    );
                    assert_eq!(
                        u.unattributed_referent_count,
                        u.decl_map.unattributed_referent_count()
                    );
                    assert!(u.decl_map.get(r_virt).is_some(), "unrelated r_virt must stay MAPPED");
                    assert!(u.decl_map.get(untouched).is_some(), "untouched must stay MAPPED");
                },
            )
            .expect("Escape #1a exact_path must succeed");
            assert_eq!(rep.report.errors, 0);

            // Edit `Der::v()` override: catches `Callee::Virtual` indirect dispatch!
            let edit_v = replace_once(&main, code, "override { return 2; }", "override { return 42; }");
            let rep2 = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit_v,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(r_virt),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::ConstantValue,
                                ..
                            })
                        ),
                        "Escape #1: virtual override r_virt must be ReferentUnmapped(ConstantValue), got {:?}",
                        u.decl_map.unmapped_reason(r_virt)
                    );
                    assert!(u.decl_map.get(untouched).is_some(), "untouched must stay MAPPED");
                },
            )
            .expect("Escape #1b exact_path must succeed");
            assert_eq!(rep2.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (2) Values carried in types (field reorder of `struct S { char c; int i; char d; }`).
    {
        let dir = Scratch::new("s2-r7-escape2-types");
        let code = concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "using Arr = char[sizeof(S)];\n",
            "unsigned long use_arr_alias() { return sizeof(Arr); }\n",
            "template<unsigned long N> struct I { static constexpr unsigned long v = N; };\n",
            "typedef I<sizeof(S)> A;\n",
            "constexpr unsigned long use_a = A::v;\n",
            "char arr[sizeof(S)];\n",
            "constexpr unsigned long use_arr_sz = sizeof(arr);\n",
            "unsigned long use_arr_fn() { return sizeof(arr); }\n",
            "struct K { char buf[sizeof(S)]; };\n",
            "struct K2 { K k; };\n",
            "constexpr unsigned long use_k2 = sizeof(K2);\n",
            "S *neg_ptr = nullptr;\n",
            "struct PtrHolder { S *p; };\n",
            "constexpr unsigned long neg_ptr_sz = sizeof(S*);\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let arr_alias = named(fe.ast, DeclKind::TypeAlias, "Arr")[0];
            let use_arr_alias = named(fe.ast, DeclKind::Function, "use_arr_alias")[0];
            let td_a = named(fe.ast, DeclKind::Typedef, "A")[0];
            let use_a = named(fe.ast, DeclKind::Var, "use_a")[0];
            let arr_var = named(fe.ast, DeclKind::Var, "arr")[0];
            let use_arr_sz = named(fe.ast, DeclKind::Var, "use_arr_sz")[0];
            let use_arr_fn = named(fe.ast, DeclKind::Function, "use_arr_fn")[0];
            let rec_k = named(fe.ast, DeclKind::CXXRecord, "K")[0];
            let rec_k2 = named(fe.ast, DeclKind::CXXRecord, "K2")[0];
            let use_k2 = named(fe.ast, DeclKind::Var, "use_k2")[0];
            let neg_ptr = named(fe.ast, DeclKind::Var, "neg_ptr")[0];
            let ptr_holder = named(fe.ast, DeclKind::CXXRecord, "PtrHolder")[0];
            let neg_ptr_sz = named(fe.ast, DeclKind::Var, "neg_ptr_sz")[0];

            let edit =
                replace_once(&main, code, "char c; int i; char d;", "char c; char d; int i;");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for (label, d) in [
                        ("Arr", arr_alias),
                        ("use_arr_alias", use_arr_alias),
                        ("A", td_a),
                        ("use_a", use_a),
                        ("arr", arr_var),
                        ("use_arr_sz", use_arr_sz),
                        ("use_arr_fn", use_arr_fn),
                        ("K", rec_k),
                        ("K2", rec_k2),
                        ("use_k2", use_k2),
                    ] {
                        assert!(
                            u.decl_map.get(d).is_none(),
                            "Escape #2: `{label}` MUST be unmapped after field reorder of S!"
                        );
                    }
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(rec_k),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::Layout,
                                ..
                            })
                        ),
                        "R-record: K must be ReferentUnmapped(Layout), got {:?}",
                        u.decl_map.unmapped_reason(rec_k)
                    );
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(rec_k2),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::Layout,
                                ..
                            })
                        ),
                        "R-record: K2 must be ReferentUnmapped(Layout), got {:?}",
                        u.decl_map.unmapped_reason(rec_k2)
                    );
                    assert!(u.decl_map.get(neg_ptr).is_some(), "S* neg_ptr must stay MAPPED");
                    assert!(
                        u.decl_map.get(ptr_holder).is_some(),
                        "PtrHolder {{ S *p; }} must stay MAPPED"
                    );
                    assert!(u.decl_map.get(neg_ptr_sz).is_some(), "sizeof(S*) must stay MAPPED");
                },
            )
            .expect("Escape #2 exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (3) Layout cache hit: two holders of `S`, second MUST also be unmapped!
    {
        let dir = Scratch::new("s2-r7-escape3-layout-hit");
        let code = concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "struct H1 { S s; };\n",
            "struct H2 { S s; };\n",
            "constexpr unsigned long h1_sz = sizeof(H1);\n",
            "constexpr unsigned long h2_sz = sizeof(H2);\n",
            "unsigned long s_sz_1() { return sizeof(S); }\n",
            "unsigned long s_sz_2() { return sizeof(S); }\n",
            "struct OnlyPtr1 { S *p; };\n",
            "struct OnlyPtr2 { S *p; };\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let h1 = named(fe.ast, DeclKind::CXXRecord, "H1")[0];
            let h2 = named(fe.ast, DeclKind::CXXRecord, "H2")[0];
            let h1_sz = named(fe.ast, DeclKind::Var, "h1_sz")[0];
            let h2_sz = named(fe.ast, DeclKind::Var, "h2_sz")[0];
            let s_sz_1 = named(fe.ast, DeclKind::Function, "s_sz_1")[0];
            let s_sz_2 = named(fe.ast, DeclKind::Function, "s_sz_2")[0];
            let p1 = named(fe.ast, DeclKind::CXXRecord, "OnlyPtr1")[0];
            let p2 = named(fe.ast, DeclKind::CXXRecord, "OnlyPtr2")[0];

            let edit =
                replace_once(&main, code, "char c; int i; char d;", "char c; char d; int i;");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for (label, d) in [
                        ("H1", h1),
                        ("H2", h2),
                        ("h1_sz", h1_sz),
                        ("h2_sz", h2_sz),
                        ("s_sz_1", s_sz_1),
                        ("s_sz_2", s_sz_2),
                    ] {
                        assert!(
                            matches!(
                                u.decl_map.unmapped_reason(d),
                                Some(UnmappedReason::ReferentUnmapped {
                                    read: ReferentReadKind::Layout,
                                    ..
                                })
                            ),
                            "Escape #3: `{label}` must be ReferentUnmapped(Layout), got {:?}",
                            u.decl_map.unmapped_reason(d)
                        );
                    }
                    assert!(u.decl_map.get(p1).is_some(), "OnlyPtr1 must stay MAPPED");
                    assert!(u.decl_map.get(p2).is_some(), "OnlyPtr2 must stay MAPPED");
                },
            )
            .expect("Escape #3 exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // (4) Reflection queries (`identifier_of`, `offset_of`, `size_of` over `members_of`).
    {
        let dir = Scratch::new("s2-r7-escape4-reflection");
        let support = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/support");
        let inc = format!("-I{}", support.display());
        let code = concat!(
            "#include \"kiln_meta.h\"\n",
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "consteval char second_member_first_char() {\n",
            "  auto ms = std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked());\n",
            "  return std::meta::identifier_of(ms[1])[0];\n",
            "}\n",
            "consteval long second_member_offset() {\n",
            "  auto ms = std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked());\n",
            "  return std::meta::offset_of(ms[1]).bytes;\n",
            "}\n",
            "consteval unsigned long reflected_s_size() {\n",
            "  return std::meta::size_of(^^S);\n",
            "}\n",
            "constexpr char q_ident = second_member_first_char();\n",
            "constexpr long q_offset = second_member_offset();\n",
            "constexpr unsigned long q_size = reflected_s_size();\n",
            "S *neg_ptr = nullptr;\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> =
            ["-fsyntax-only", "-std=c++26", "-freflection", &inc, main.to_str().unwrap()]
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let q_ident = named(fe.ast, DeclKind::Var, "q_ident")[0];
            let q_offset = named(fe.ast, DeclKind::Var, "q_offset")[0];
            let q_size = named(fe.ast, DeclKind::Var, "q_size")[0];
            let neg_ptr = named(fe.ast, DeclKind::Var, "neg_ptr")[0];

            let edit =
                replace_once(&main, code, "char c; int i; char d;", "char c; char d; int i;");
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                    for (label, d) in [
                        ("q_ident (identifier_of)", q_ident),
                        ("q_offset (offset_of)", q_offset),
                        ("q_size (size_of)", q_size),
                    ] {
                        assert!(
                            matches!(
                                u.decl_map.unmapped_reason(d),
                                Some(UnmappedReason::ReferentUnmapped {
                                    read: ReferentReadKind::ConstantValue,
                                    ..
                                })
                            ),
                            "Escape #4: {label} must be ReferentUnmapped(ConstantValue), got {:?}",
                            u.decl_map.unmapped_reason(d)
                        );
                    }
                    assert!(u.decl_map.get(neg_ptr).is_some(), "S* neg_ptr must stay MAPPED");
                },
            )
            .expect("Escape #4 reflection exact_path must succeed");
            assert_eq!(rep.report.errors, 0);
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}
