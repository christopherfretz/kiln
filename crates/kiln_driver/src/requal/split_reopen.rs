//! Reopen-chain validation and certified close/reopen rendering for in-place
//! namespace splits (WP-5178): inline namespaces (`[namespace.def.general]/3, /5`),
//! C++20 nested inline namespaces, allowlisted namespace attributes
//! (`visibility`, `type_visibility`, `abi_tag`, `deprecated`), and pure
//! opener/closer/attribute macros under `PpRecordScope::Full`.

use std::collections::{HashMap, HashSet};

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::NamespaceData;
use kiln_ast::decl_extents::NamespaceDef;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{AttrId, ExprId};
use kiln_ast::ns_lookup::{NsRef, SplitSide};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{LexOptions, Lexer, Punct, Std, TokFlags, TokKind, Token, token_end};
use kiln_pp::{Builtin, ExpFlags, ExpIx, PpRecord, PpRecordScope};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::{Interner, Symbol};
use kiln_source::{ExpansionKind, Loc, SourceManager, Span};

use super::member::check_macro;
use super::split::SplitSegmentRefusal;
use super::{RequalReason, RequalSession};

/// One namespace component inside a [`SplitReopenGroup`] reopened at a cut
/// boundary of an in-place namespace split (WP-5178).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitReopenComponent {
    /// Physical lexical namespace opening being reopened.
    pub opening: DeclId,
    /// Projected namespace on the reopened segment's side.
    pub namespace: NsRef,
    /// Component identifier (`None` for an anonymous namespace).
    pub name: Option<Symbol>,
    /// Whether `inline` must be emitted on this component.
    pub inline: bool,
    /// Certified attribute-specifier text to emit before the name (or before
    /// `{` for an anonymous namespace), if any.
    pub attrs_before_name: Option<String>,
    /// Certified attribute-specifier text to emit after the name, if any.
    pub attrs_after_name: Option<String>,
}

/// One physical `{ ... }` brace group closed and reopened at a split cut
/// boundary (1 component for an ordinary or anonymous namespace; >1 for a
/// C++17/20 nested-namespace-definition; WP-5178).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitReopenGroup {
    /// Outer-to-inner components sharing this brace group.
    pub components: Vec<SplitReopenComponent>,
    /// Written macro-invocation spelling that opens this brace group when
    /// proved pure under `PpRecordScope::Full`, or `None` for a file-spelled
    /// opening.
    pub opener_macro: Option<String>,
    /// Written macro-invocation spelling that closes this brace group when
    /// proved pure under `PpRecordScope::Full`, or `None` for a file-spelled
    /// `}`.
    pub closer_macro: Option<String>,
    /// Source span of `opener_macro` (prevents duplicating a single
    /// multi-group opener macro during rendering).
    pub(crate) opener_macro_span: Option<Span>,
    /// Source span of `closer_macro` (prevents duplicating a single
    /// multi-group closer macro during rendering).
    pub(crate) closer_macro_span: Option<Span>,
}

/// Exact certified close/reopen plan at one cut boundary of a split session
/// (WP-5178). Computed once during [`RequalSession::with_split_segments`]
/// validation and stored on the session; never recomputed on query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitReopenChain {
    /// Cut boundary location where the close/reopen edit is inserted.
    pub boundary: Loc,
    /// Side of the segment starting at `boundary`.
    pub side: SplitSide,
    /// Number of physical brace groups closed before reopening (equals
    /// `groups.len()`).
    pub close_braces: usize,
    /// Outer-to-inner brace groups to reopen at `boundary`.
    pub groups: Vec<SplitReopenGroup>,
}

impl SplitReopenChain {
    /// Renders the exact close/reopen C++ text to insert at `self.boundary`:
    /// inner-to-outer closers (emitting proved-pure closer macro invocations
    /// as written, or `}` for file-spelled groups) followed by a newline and
    /// outer-to-inner reopeners (emitting proved-pure opener macro invocations
    /// as written, or `[inline] namespace ... {` preserving `inline`, C++20
    /// `::inline`, and certified attributes).
    #[must_use]
    pub fn render(&self, symbols: &Interner) -> String {
        let mut out = String::new();
        let mut close_first = true;
        let mut prev_close_span: Option<Span> = None;
        for group in self.groups.iter().rev() {
            if let Some(macro_text) = &group.closer_macro {
                if prev_close_span.is_some() && prev_close_span == group.closer_macro_span {
                    continue;
                }
                if !close_first {
                    out.push(' ');
                }
                out.push_str(macro_text);
                close_first = false;
                prev_close_span = group.closer_macro_span;
            } else {
                if !close_first {
                    out.push(' ');
                }
                out.push('}');
                close_first = false;
                prev_close_span = None;
            }
        }
        out.push('\n');
        let mut open_first = true;
        let mut prev_open_span: Option<Span> = None;
        for group in &self.groups {
            if let Some(macro_text) = &group.opener_macro {
                if prev_open_span.is_some() && prev_open_span == group.opener_macro_span {
                    continue;
                }
                if !open_first {
                    out.push(' ');
                }
                out.push_str(macro_text);
                open_first = false;
                prev_open_span = group.opener_macro_span;
                continue;
            }
            prev_open_span = None;
            if !open_first {
                out.push(' ');
            }
            open_first = false;
            if group.components.len() == 1 {
                let c = &group.components[0];
                if c.inline {
                    out.push_str("inline ");
                }
                out.push_str("namespace");
                if let Some(attrs) = &c.attrs_before_name {
                    out.push(' ');
                    out.push_str(attrs);
                }
                if let Some(name) = c.name {
                    out.push(' ');
                    out.push_str(symbols.as_str(name));
                }
                if let Some(attrs) = &c.attrs_after_name {
                    out.push(' ');
                    out.push_str(attrs);
                }
                out.push_str(" {");
            } else {
                out.push_str("namespace ");
                for (ci, c) in group.components.iter().enumerate() {
                    if ci > 0 {
                        out.push_str("::");
                    }
                    if c.inline {
                        out.push_str("inline ");
                    }
                    if let Some(name) = c.name {
                        out.push_str(symbols.as_str(name));
                    }
                }
                out.push_str(" {");
            }
        }
        out
    }
}

/// File-space body bounds `(body_lo, body_hi)` of namespace opening `def`.
/// For macro-expanded `{` / `}` (opener/closer macros), uses the outer
/// invocation edges matching `kiln_ast::ns_placement`.
pub(super) fn opening_body_bounds(
    ast: &Ast,
    sm: &SourceManager,
    opts: LexOptions,
    def: NamespaceDef,
) -> Option<(Loc, Loc)> {
    let rbrace = def.rbrace?;
    let body_lo = if def.lbrace.is_macro() {
        sm.expansion_span(def.lbrace).hi
    } else {
        token_end(sm, ast.symbols(), def.lbrace, opts)?
    };
    let body_hi = if rbrace.is_macro() { sm.expansion_span(rbrace).lo } else { rbrace };
    (body_lo.is_file() && body_hi.is_file() && sm.same_entry_distance(body_lo, body_hi).is_some())
        .then_some((body_lo, body_hi))
}

fn collect_reopen_chain(
    ast: &Ast,
    inner: DeclId,
    root: DeclId,
) -> Result<(Vec<NamespaceDef>, DeclId), Option<DeclId>> {
    let mut chain = Vec::new();
    let mut root_decl = None;
    // Components above the root that share the root opening's brace group:
    // the cut closes that `}` and writes them again before the root name.
    let mut root_group_first = None;
    let mut cur = inner;
    while cur != ast.tu {
        let Some(def) = ast.namespace_def(cur) else {
            return Err(Some(cur));
        };
        if let Some(first) = root_group_first {
            if def.first_decl != first {
                break;
            }
            chain.push(def);
        } else {
            chain.push(def);
            if ast.primary_context(def.decl) == root {
                root_decl = Some(def.decl);
                if def.component_index == 0 {
                    break;
                }
                root_group_first = Some(def.first_decl);
            }
        }
        cur = def.parent;
    }
    chain.reverse();
    let root_decl = root_decl.ok_or(None)?;
    Ok((chain, root_decl))
}

pub(super) fn validate_reopen_chain(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    (op, inner): (DeclId, DeclId),
    (b, next_side): (Loc, SplitSide),
    (root, old_root, new_root): (DeclId, Symbol, Symbol),
    seg_idx: Option<usize>,
) -> Result<SplitReopenChain, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let refuse = |decl, reason| SplitSegmentRefusal::new(seg_idx, Some(op), Some(b), decl, reason);

    let (chain, root_decl) =
        collect_reopen_chain(ast, inner, root).map_err(|decl| refuse(decl, R::UnsupportedForm))?;

    let groups = group_by_brace(&chain).ok_or_else(|| refuse(Some(inner), R::UnsupportedForm))?;
    let macro_proof = reopen_macro_proof(session, opts, &chain, &groups, (b, next_side), seg_idx)?;

    let root_sym = match next_side {
        SplitSide::Moved => new_root,
        SplitSide::Retained => old_root,
    };

    let mut out_groups = Vec::with_capacity(groups.len());
    let mut words = vec![ast.symbols().intern("namespace")];
    words.extend(macro_proof.arg_idents);
    let mut any_inline = false;

    for (gi, group) in groups.iter().enumerate() {
        let group_macro = macro_proof.group_macros[gi].as_ref();
        let is_macro_opened = group_macro.is_some();
        let comps = if group.len() > 1 {
            validate_multi_group(
                ast,
                opts,
                group,
                &macro_proof.attr_counts,
                is_macro_opened,
                (root_decl, root_sym),
                (b, seg_idx),
                &mut words,
                &mut any_inline,
            )?
        } else {
            vec![validate_single_group(
                session,
                opts,
                group[0],
                macro_proof.attr_counts.get(&group[0].decl).copied(),
                (root_decl, root_sym),
                (b, seg_idx),
                &mut words,
                &mut any_inline,
            )?]
        };
        let (opener_macro, opener_macro_span, closer_macro, closer_macro_span) = match group_macro {
            Some(info) => (
                Some(info.opener_macro.clone()),
                Some(info.opener_span),
                Some(info.closer_macro.clone()),
                Some(info.closer_span),
            ),
            None => (None, None, None, None),
        };
        out_groups.push(SplitReopenGroup {
            components: comps,
            opener_macro,
            closer_macro,
            opener_macro_span,
            closer_macro_span,
        });
    }

    if any_inline {
        words.push(ast.symbols().intern("inline"));
    }
    let mut checked = HashSet::with_capacity(words.len());
    for word in words {
        if checked.insert(word) {
            check_macro(session, word, b).map_err(|reason| refuse(None, reason))?;
        }
    }

    let close_braces = out_groups.len();
    Ok(SplitReopenChain { boundary: b, side: next_side, close_braces, groups: out_groups })
}

fn reopen_macro_proof(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    chain: &[NamespaceDef],
    groups: &[Vec<NamespaceDef>],
    cut: (Loc, SplitSide),
    seg_idx: Option<usize>,
) -> Result<MacroChainProof, SplitSegmentRefusal> {
    let has_macro_tokens = chain.iter().any(|d| has_macro_structural_token(*d));
    if !has_macro_tokens && !chain.iter().any(|def| def.not_spelled) {
        return Ok(MacroChainProof::empty(groups.len()));
    }
    let proof = if has_macro_tokens {
        validate_macro_chain_purity(session, opts, chain, groups, cut, seg_idx)
    } else {
        Ok(MacroChainProof::empty(groups.len()))
    };
    if has_macro_tokens && proof.is_ok() {
        return proof;
    }
    let ast = session.ast;
    if chain.iter().all(|def| {
        !def.has_attrs
            && def.inline_kw.is_none()
            && kept_attrs(ast, def.decl).is_empty()
            && ast.decls.namespace(ast.primary_context(def.decl)).is_some_and(|ns| !ns.is_inline())
    }) {
        // These components can be spelled from their declarations. The
        // original invocations stay in place, including macros delivering no tokens.
        let mut proof = MacroChainProof::empty(groups.len());
        proof.attr_counts.extend(chain.iter().map(|def| (def.decl, 0)));
        return Ok(proof);
    }
    proof
}

#[allow(clippy::too_many_arguments, reason = "threaded validation context")]
fn validate_multi_group(
    ast: &Ast,
    opts: LexOptions,
    group: &[NamespaceDef],
    macro_attr_counts: &HashMap<DeclId, usize>,
    is_macro_opened: bool,
    (root_decl, root_sym): (DeclId, Symbol),
    (b, seg_idx): (Loc, Option<usize>),
    words: &mut Vec<Symbol>,
    any_inline: &mut bool,
) -> Result<Vec<SplitReopenComponent>, SplitSegmentRefusal> {
    use RequalReason as R;
    let mut comps = Vec::with_capacity(group.len());
    for &def in group {
        let err_here = |reason| {
            SplitSegmentRefusal::new(seg_idx, Some(def.decl), Some(b), Some(def.decl), reason)
        };
        if def.has_attrs
            || !kept_attrs(ast, def.decl).is_empty()
            || (def.not_spelled && !macro_attr_counts.contains_key(&def.decl))
        {
            return Err(err_here(R::UnsupportedForm));
        }
        let primary = ast.primary_context(def.decl);
        let is_inline = ast.decls.namespace(primary).is_some_and(NamespaceData::is_inline);
        if is_inline {
            if def.component_index == 0
                || opts.std < Std::Cxx20
                || !matches!(canonical_abi_tag(ast, primary), AbiTagCheck::None)
                || (is_macro_opened && def.inline_kw.is_none())
            {
                return Err(err_here(R::UnsupportedForm));
            }
            *any_inline = true;
        }
        let name = if def.decl == root_decl {
            Some(root_sym)
        } else {
            ast.decls.get(def.decl).name().as_ident()
        };
        if let Some(ident) = name {
            words.push(ident);
        }
        comps.push(SplitReopenComponent {
            opening: def.decl,
            namespace: NsRef::Real(primary),
            name,
            inline: is_inline,
            attrs_before_name: None,
            attrs_after_name: None,
        });
    }
    Ok(comps)
}

#[allow(clippy::too_many_arguments, reason = "threaded validation context")]
fn validate_single_group(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    def: NamespaceDef,
    macro_attr_count: Option<usize>,
    (root_decl, root_sym): (DeclId, Symbol),
    (b, seg_idx): (Loc, Option<usize>),
    words: &mut Vec<Symbol>,
    any_inline: &mut bool,
) -> Result<SplitReopenComponent, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let primary = ast.primary_context(def.decl);
    let is_inline = ast.decls.namespace(primary).is_some_and(NamespaceData::is_inline);
    if is_inline {
        if macro_attr_count.is_some() && def.inline_kw.is_none() {
            return Err(SplitSegmentRefusal::new(
                seg_idx,
                Some(def.decl),
                Some(b),
                Some(def.decl),
                R::UnsupportedForm,
            ));
        }
        *any_inline = true;
    }
    let certified = validate_single_opening_attrs(
        session,
        opts,
        def,
        primary,
        is_inline,
        macro_attr_count,
        b,
        seg_idx,
    )?;
    if certified.has_visibility {
        check_no_visibility_pragma_across_cut(session, opts, def, b, seg_idx)?;
    }
    words.extend(certified.idents);
    let name = if def.decl == root_decl {
        Some(root_sym)
    } else {
        ast.decls.get(def.decl).name().as_ident()
    };
    if let Some(ident) = name {
        words.push(ident);
    }
    Ok(SplitReopenComponent {
        opening: def.decl,
        namespace: NsRef::Real(primary),
        name,
        inline: is_inline,
        attrs_before_name: certified.before,
        attrs_after_name: certified.after,
    })
}

fn has_macro_structural_token(def: NamespaceDef) -> bool {
    def.namespace_kw.is_macro()
        || def.inline_kw.is_some_and(Loc::is_macro)
        || def.name.is_some_and(|s| s.lo.is_macro() || s.hi.is_macro())
        || def.lbrace.is_macro()
        || def.rbrace.is_some_and(Loc::is_macro)
}

fn group_by_brace(chain: &[NamespaceDef]) -> Option<Vec<Vec<NamespaceDef>>> {
    let mut groups: Vec<Vec<NamespaceDef>> = Vec::new();
    for &def in chain {
        if let Some(last) = groups.last_mut()
            && last[0].first_decl == def.first_decl
        {
            last.push(def);
        } else {
            groups.push(vec![def]);
        }
    }
    for group in &groups {
        let count = group[0].component_count as usize;
        if group.len() != count || count == 0 {
            return None;
        }
        for (i, def) in group.iter().enumerate() {
            if def.component_index as usize != i || def.component_count as usize != count {
                return None;
            }
        }
    }
    Some(groups)
}

fn kept_attrs(ast: &Ast, decl: DeclId) -> Vec<AttrNode> {
    ast.lists.iter::<AttrId>(ast.attrs.of_decl(decl)).map(|id| *ast.attrs.get(id)).collect()
}

fn is_allowlisted_attr(node: AttrNode) -> bool {
    node.flags & AttrNode::IMPLICIT == 0
        && matches!(
            node.kind,
            AttrKind::VISIBILITY
                | AttrKind::TYPE_VISIBILITY
                | AttrKind::ABI_TAG
                | AttrKind::DEPRECATED
        )
}

enum AbiTagCheck {
    None,
    One(Symbol),
    Conflict,
}

/// Canonical `abi_tag` tag list across all openings of an inline namespace
/// primary, returning [`AbiTagCheck::Conflict`] if distinct openings carry
/// conflicting tags.
fn canonical_abi_tag(ast: &Ast, primary: DeclId) -> AbiTagCheck {
    let mut found: Option<Symbol> = None;
    for op in ast.redecls_of(primary) {
        for node in kept_attrs(ast, op) {
            if node.kind == AttrKind::ABI_TAG {
                if node.flags & AttrNode::IMPLICIT != 0 || node.b != 0 {
                    return AbiTagCheck::Conflict;
                }
                let sym = Symbol::from_index(node.a);
                if let Some(prev) = found {
                    if prev != sym {
                        return AbiTagCheck::Conflict;
                    }
                } else {
                    found = Some(sym);
                }
            }
        }
    }
    match found {
        Some(sym) => AbiTagCheck::One(sym),
        None => AbiTagCheck::None,
    }
}

struct CertifiedAttrs {
    before: Option<String>,
    after: Option<String>,
    has_visibility: bool,
    idents: Vec<Symbol>,
}

#[allow(clippy::too_many_arguments, reason = "threaded validation context")]
fn validate_single_opening_attrs(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    def: NamespaceDef,
    primary: DeclId,
    is_inline: bool,
    macro_attr_count: Option<usize>,
    b: Loc,
    seg_idx: Option<usize>,
) -> Result<CertifiedAttrs, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let err =
        |reason| SplitSegmentRefusal::new(seg_idx, Some(def.decl), Some(b), Some(def.decl), reason);

    let kept = kept_attrs(ast, def.decl);
    if !kept.iter().copied().all(is_allowlisted_attr) {
        return Err(err(R::UnsupportedForm));
    }
    let inherited_tag = if is_inline {
        match canonical_abi_tag(ast, primary) {
            AbiTagCheck::None => None,
            AbiTagCheck::One(sym) => Some(sym),
            AbiTagCheck::Conflict => return Err(err(R::UnsupportedForm)),
        }
    } else {
        None
    };
    let has_own_abi_tag = kept.iter().any(|n| n.kind == AttrKind::ABI_TAG);
    let has_visibility = kept.iter().any(|n| n.kind == AttrKind::VISIBILITY);
    let extra_tag = (!has_own_abi_tag).then_some(inherited_tag).flatten();
    if macro_attr_count.is_some() && extra_tag.is_some() {
        return Err(err(R::UnsupportedForm));
    }

    if !def.has_attrs {
        if !kept.is_empty() || (def.not_spelled && macro_attr_count.is_none()) {
            return Err(err(R::UnsupportedForm));
        }
        let mut out =
            CertifiedAttrs { before: None, after: None, has_visibility: false, idents: Vec::new() };
        append_inherited_abi_tag(ast, extra_tag, &mut out);
        return Ok(out);
    }

    if kept.is_empty() {
        return Err(err(R::UnsupportedForm));
    }

    let mut out = if let Some(count) = macro_attr_count {
        if count != kept.len() {
            return Err(err(R::UnsupportedForm));
        }
        let (before, idents) =
            format_canonical_attrs(ast, &kept).ok_or_else(|| err(R::UnsupportedForm))?;
        CertifiedAttrs { before: Some(before), after: None, has_visibility, idents }
    } else {
        let (before_span, after_span) =
            header_attr_spans(ast, session.sm, opts, def).ok_or_else(|| err(R::UnsupportedForm))?;
        if def.not_spelled {
            validate_macro_spelled_attrs(
                session,
                opts,
                (before_span, after_span),
                &kept,
                has_visibility,
                b,
            )
            .ok_or_else(|| err(R::UnsupportedForm))?
        } else {
            validate_file_spelled_attrs(
                session,
                opts,
                def,
                (before_span, after_span),
                &kept,
                has_visibility,
            )
            .ok_or_else(|| err(R::UnsupportedForm))?
        }
    };
    append_inherited_abi_tag(ast, extra_tag, &mut out);
    Ok(out)
}

fn append_inherited_abi_tag(ast: &Ast, tag: Option<Symbol>, out: &mut CertifiedAttrs) {
    let Some(tag) = tag else { return };
    let synth = format_abi_tag_attr(ast.symbols().as_str(tag));
    out.before = Some(match out.before.take() {
        Some(prev) => format!("{prev} {synth}"),
        None => synth,
    });
    out.idents.push(ast.symbols().intern("__attribute__"));
    out.idents.push(ast.symbols().intern("abi_tag"));
}

fn validate_file_spelled_attrs(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    def: NamespaceDef,
    (before_span, after_span): (Option<Span>, Option<Span>),
    kept: &[AttrNode],
    has_visibility: bool,
) -> Option<CertifiedAttrs> {
    let ast = session.ast;
    let sm = session.sm;
    let mut total_items = 0usize;
    let mut idents = Vec::new();
    let mut before = None;
    let mut after = None;
    if let Some(span) = before_span {
        let (count, text, syms) = parse_file_attr_region(sm, ast.symbols(), opts, span, true)?;
        total_items += count;
        idents.extend(syms);
        before = Some(text);
    }
    if let Some(span) = after_span {
        let (count, text, syms) = parse_file_attr_region(sm, ast.symbols(), opts, span, false)?;
        total_items += count;
        idents.extend(syms);
        after = Some(text);
    }
    let all_in_header = kept.iter().all(|n| {
        n.loc.is_file()
            && sm.same_entry_distance(def.namespace_kw, n.loc).is_some()
            && sm.same_entry_distance(n.loc, def.lbrace).is_some()
    });
    (total_items == kept.len() && all_in_header).then_some(CertifiedAttrs {
        before,
        after,
        has_visibility,
        idents,
    })
}

fn validate_macro_spelled_attrs(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    (before_span, after_span): (Option<Span>, Option<Span>),
    kept: &[AttrNode],
    has_visibility: bool,
    b: Loc,
) -> Option<CertifiedAttrs> {
    if session.pp.scope() != PpRecordScope::Full {
        return None;
    }
    let mut total_items = 0usize;
    let mut idents = Vec::new();
    let mut before = None;
    let mut after = None;
    if let Some(span) = before_span {
        let (count, text, syms) = parse_macro_attr_region(session, opts, span, true, b)?;
        total_items += count;
        idents.extend(syms);
        before = Some(text);
    }
    if let Some(span) = after_span {
        let (count, text, syms) = parse_macro_attr_region(session, opts, span, false, b)?;
        total_items += count;
        idents.extend(syms);
        after = Some(text);
    }
    (total_items == kept.len()).then_some(CertifiedAttrs { before, after, has_visibility, idents })
}

fn header_attr_spans(
    ast: &Ast,
    sm: &SourceManager,
    opts: LexOptions,
    def: NamespaceDef,
) -> Option<(Option<Span>, Option<Span>)> {
    let ns_end = token_end(sm, ast.symbols(), def.namespace_kw, opts)?;
    let before = if def.attrs_before_name {
        let hi = def.name.map_or(def.lbrace, |n| n.lo);
        sm.same_entry_distance(ns_end, hi)?;
        Some(Span::new(ns_end, hi))
    } else {
        None
    };
    let after = if def.attrs_after_name {
        let lo = def.name?.hi;
        sm.same_entry_distance(lo, def.lbrace)?;
        Some(Span::new(lo, def.lbrace))
    } else {
        None
    };
    Some((before, after))
}

fn lex_file_span(
    sm: &SourceManager,
    symbols: &Interner,
    opts: LexOptions,
    span: Span,
) -> Option<Vec<Token>> {
    if !span.lo.is_file() || !span.hi.is_file() {
        return None;
    }
    let (file, lo) = sm.offset_of(span.lo)?;
    let (file_hi, hi) = sm.offset_of(span.hi)?;
    if file != file_hi || lo > hi {
        return None;
    }
    let base = Loc::from_raw(span.lo.to_raw() - lo);
    let mut lex = Lexer::new_in_range(sm, symbols, file, lo..hi, base, opts);
    lex.set_keep_comments(false);
    let mut out = Vec::new();
    loop {
        let tok = lex.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        out.push(tok);
    }
    Some(out)
}

fn parse_file_attr_region(
    sm: &SourceManager,
    symbols: &Interner,
    opts: LexOptions,
    span: Span,
    allow_cxx11: bool,
) -> Option<(usize, String, Vec<Symbol>)> {
    let toks = lex_file_span(sm, symbols, opts, span)?;
    if toks.is_empty() {
        return None;
    }
    let mut idents = Vec::new();
    let count = parse_attr_specifier_seq(&toks, symbols, allow_cxx11, &mut idents)?;
    let text_span = Span::new(toks.first()?.span.lo, toks.last()?.span.hi);
    let text = sm.span_text(text_span)?.to_owned();
    Some((count, text, idents))
}

/// Strictly parses a complete token slice as one or more C++11 `[[...]]`
/// (when `allow_cxx11`) and/or GNU `__attribute__((...))` attribute specifiers,
/// returning the total count of individual written attribute items.
fn parse_attr_specifier_seq(
    toks: &[Token],
    symbols: &Interner,
    allow_cxx11: bool,
    idents: &mut Vec<Symbol>,
) -> Option<usize> {
    let (count, next) = parse_attr_specifier_prefix(toks, 0, symbols, allow_cxx11, idents)?;
    (next == toks.len() && count > 0).then_some(count)
}

/// Parses zero or more C++11 / GNU attribute specifiers starting at `start`,
/// returning `(item_count, next_index)`.
fn parse_attr_specifier_prefix(
    toks: &[Token],
    mut i: usize,
    symbols: &Interner,
    allow_cxx11: bool,
    idents: &mut Vec<Symbol>,
) -> Option<(usize, usize)> {
    let mut total = 0usize;
    while i < toks.len() {
        if toks.get(i).is_some_and(|t| t.kind == TokKind::Punct(Punct::LSquare))
            && toks.get(i + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::LSquare))
        {
            if !allow_cxx11 {
                return None;
            }
            i += 2;
            // Reject C++26 `[[=expr]]` annotations and empty `[[]]`.
            if toks.get(i).is_some_and(|t| t.kind == TokKind::Punct(Punct::Equal)) {
                return None;
            }
            // Optional C++17 `using <scope> :` prefix.
            if let (
                Some(Token { kind: TokKind::Identifier(u), .. }),
                Some(Token { kind: TokKind::Identifier(sc), .. }),
                Some(Token { kind: TokKind::Punct(Punct::Colon), .. }),
            ) = (toks.get(i), toks.get(i + 1), toks.get(i + 2))
                && symbols.as_str(*u) == "using"
            {
                idents.push(*u);
                idents.push(*sc);
                i += 3;
            }
            let (n, next) = parse_attr_items(toks, i, Punct::RSquare, idents)?;
            if n == 0
                || !toks.get(next).is_some_and(|t| t.kind == TokKind::Punct(Punct::RSquare))
                || !toks.get(next + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::RSquare))
            {
                return None;
            }
            total += n;
            i = next + 2;
            continue;
        }
        if let Some(Token { kind: TokKind::Identifier(attr_kw), .. }) = toks.get(i)
            && matches!(symbols.as_str(*attr_kw), "__attribute__" | "__attribute")
            && toks.get(i + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
            && toks.get(i + 2).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
        {
            idents.push(*attr_kw);
            let (n, next) = parse_attr_items(toks, i + 3, Punct::RParen, idents)?;
            if n == 0
                || !toks.get(next).is_some_and(|t| t.kind == TokKind::Punct(Punct::RParen))
                || !toks.get(next + 1).is_some_and(|t| t.kind == TokKind::Punct(Punct::RParen))
            {
                return None;
            }
            total += n;
            i = next + 2;
            continue;
        }
        break;
    }
    Some((total, i))
}

fn parse_attr_items(
    toks: &[Token],
    mut i: usize,
    close: Punct,
    idents: &mut Vec<Symbol>,
) -> Option<(usize, usize)> {
    let mut count = 0usize;
    loop {
        let TokKind::Identifier(first) = toks.get(i)?.kind else {
            return None;
        };
        idents.push(first);
        i += 1;
        if close == Punct::RSquare
            && toks.get(i).is_some_and(|t| t.kind == TokKind::Punct(Punct::ColonColon))
        {
            i += 1;
            let TokKind::Identifier(second) = toks.get(i)?.kind else {
                return None;
            };
            idents.push(second);
            i += 1;
        }
        if toks.get(i).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen)) {
            let mut depth = 0u32;
            while i < toks.len() {
                match toks[i].kind {
                    TokKind::Punct(Punct::LParen) => depth += 1,
                    TokKind::Punct(Punct::RParen) => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    TokKind::Identifier(sym) => idents.push(sym),
                    _ => {}
                }
                i += 1;
            }
            if depth != 0 {
                return None;
            }
        }
        count += 1;
        if toks.get(i).is_some_and(|t| t.kind == TokKind::Punct(Punct::Comma)) {
            i += 1;
            continue;
        }
        if toks.get(i).is_some_and(|t| t.kind == TokKind::Punct(close)) {
            return Some((count, i));
        }
        return None;
    }
}

fn format_abi_tag_attr(tags_csv: &str) -> String {
    let mut out = String::from("__attribute__((abi_tag(");
    for (i, tag) in tags_csv.split(',').enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('"');
        escape_cxx_string(tag.as_bytes(), &mut out);
        out.push('"');
    }
    out.push_str(")))");
    out
}

fn format_canonical_attrs(ast: &Ast, kept: &[AttrNode]) -> Option<(String, Vec<Symbol>)> {
    let mut parts = Vec::with_capacity(kept.len());
    let mut idents = Vec::new();
    let symbols = ast.symbols();
    for &node in kept {
        match node.kind {
            AttrKind::VISIBILITY => {
                let vis = match node.visibility() {
                    0 => "default",
                    1 => "hidden",
                    2 => "protected",
                    _ => return None,
                };
                parts.push(format!("__attribute__((visibility(\"{vis}\")))"));
                idents.push(symbols.intern("__attribute__"));
                idents.push(symbols.intern("visibility"));
            }
            AttrKind::TYPE_VISIBILITY => {
                let vis = match node.visibility() {
                    0 => "default",
                    1 => "hidden",
                    2 => "protected",
                    _ => return None,
                };
                parts.push(format!("__attribute__((type_visibility(\"{vis}\")))"));
                idents.push(symbols.intern("__attribute__"));
                idents.push(symbols.intern("type_visibility"));
            }
            AttrKind::ABI_TAG => {
                if node.b != 0 {
                    return None;
                }
                let tags = symbols.as_str(Symbol::from_index(node.a));
                parts.push(format_abi_tag_attr(tags));
                idents.push(symbols.intern("__attribute__"));
                idents.push(symbols.intern("abi_tag"));
            }
            AttrKind::DEPRECATED => {
                if let Some(expr) = ExprId::try_new(node.a) {
                    if ast.exprs.get(expr).kind() != ExprKind::StringLiteral {
                        return None;
                    }
                    let bytes = ast.strings.bytes(ast.exprs.string_lit(expr));
                    let mut s = String::from("[[deprecated(\"");
                    escape_cxx_string(bytes, &mut s);
                    s.push_str("\")]]");
                    parts.push(s);
                } else {
                    parts.push(String::from("[[deprecated]]"));
                }
                idents.push(symbols.intern("deprecated"));
            }
            _ => return None,
        }
    }
    Some((parts.join(" "), idents))
}

fn escape_cxx_string(bytes: &[u8], out: &mut String) {
    use std::fmt::Write as _;
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
}

/// Refuses a cut inside a `visibility`-attributed namespace when a `#pragma GCC
/// visibility push`, `_Pragma`, or `#include` appears in the opening before `b`
/// (closing `}` across an active push is a Clang hard error).
fn check_no_visibility_pragma_across_cut(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    def: NamespaceDef,
    b: Loc,
    seg_idx: Option<usize>,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let err = || {
        SplitSegmentRefusal::new(
            seg_idx,
            Some(def.decl),
            Some(b),
            Some(def.decl),
            R::UnsupportedForm,
        )
    };
    let (body_lo, body_hi) = opening_body_bounds(ast, sm, opts, def).ok_or_else(err)?;
    if sm.same_entry_distance(body_lo, b).is_none() {
        return Err(err());
    }

    // Any `#include` inside the opening could push `#pragma GCC visibility`.
    for inc in pp.incs() {
        let at = sm.expansion_loc(inc.directive().lo);
        if at.is_file()
            && sm.same_entry_distance(body_lo, at).is_some()
            && sm.same_entry_distance(at, body_hi).is_some()
        {
            return Err(err());
        }
    }

    // Check `_Pragma` expansions in `[body_lo, b)`.
    if pp.scope() == PpRecordScope::Full {
        for exp in pp.exps() {
            if pp.def(exp.def).def.builtin() != Some(Builtin::Pragma) {
                continue;
            }
            let at = sm.expansion_loc(exp.name);
            if at.is_file()
                && sm.same_entry_distance(body_lo, at).is_some()
                && sm.same_entry_distance(at, b).is_some()
            {
                return Err(err());
            }
        }
    } else {
        for entry in sm.expansion_entries(0) {
            if let ExpansionKind::Macro { name } = entry.info.kind {
                let at = sm.expansion_loc(entry.info.expansion.lo);
                if at.is_file()
                    && sm.same_entry_distance(body_lo, at).is_some()
                    && sm.same_entry_distance(at, b).is_some()
                    && sm.span_text(name) == Some("_Pragma")
                {
                    return Err(err());
                }
            }
        }
    }

    // Scan file tokens in `[body_lo, b)` for `#pragma ... visibility` or `_Pragma`.
    let toks = lex_file_span(sm, ast.symbols(), opts, Span::new(body_lo, b)).ok_or_else(err)?;
    let mut i = 0;
    while i < toks.len() {
        if let TokKind::Identifier(sym) = toks[i].kind
            && ast.symbols().as_str(sym) == "_Pragma"
        {
            return Err(err());
        }
        if toks[i].kind == TokKind::Punct(Punct::Hash) && toks[i].has(TokFlags::START_OF_LINE) {
            i += 1;
            if let Some(Token { kind: TokKind::Identifier(kw), .. }) = toks.get(i)
                && !toks[i].has(TokFlags::START_OF_LINE)
                && ast.symbols().as_str(*kw) == "pragma"
            {
                i += 1;
                while i < toks.len() && !toks[i].has(TokFlags::START_OF_LINE) {
                    if let TokKind::Identifier(word) = toks[i].kind
                        && ast.symbols().as_str(word) == "visibility"
                    {
                        return Err(err());
                    }
                    i += 1;
                }
                continue;
            }
        }
        i += 1;
    }
    Ok(())
}

// -- Pure opener/closer/attribute macro proof (`PpRecordScope::Full` only) ----

struct MacroGroupInfo {
    opener_macro: String,
    opener_span: Span,
    closer_macro: String,
    closer_span: Span,
}

struct MacroChainProof {
    attr_counts: HashMap<DeclId, usize>,
    group_macros: Vec<Option<MacroGroupInfo>>,
    arg_idents: Vec<Symbol>,
}

impl MacroChainProof {
    fn empty(group_count: usize) -> Self {
        Self {
            attr_counts: HashMap::new(),
            group_macros: (0..group_count).map(|_| None).collect(),
            arg_idents: Vec::new(),
        }
    }
}

struct ExpandedMacro {
    toks: Vec<Token>,
    used_macros: Vec<Symbol>,
    arg_idents: Vec<Symbol>,
}

fn macro_state_stable(ast: &Ast, name: Symbol, at_inv: Loc, at_cut: Loc) -> bool {
    let Ok(Some(inv_state)) = ast.macro_state_at_checked(name, at_inv) else { return false };
    let Ok(Some(cut_state)) = ast.macro_state_at_checked(name, at_cut) else { return false };
    matches!(inv_state, MacroState::Defined(_)) && inv_state == cut_state
}

fn all_macros_stable(ast: &Ast, names: &[Symbol], at_inv: Loc, at_cut: Loc) -> bool {
    names.iter().all(|&sym| macro_state_stable(ast, sym, at_inv, at_cut))
}

fn is_contiguous_group_run(indices: &[usize]) -> bool {
    indices.windows(2).all(|w| w[1] == w[0] + 1)
}

struct CollectedMacroInvs<'a> {
    opener_inv_order: Vec<Span>,
    opener_invs: HashMap<Span, Vec<(usize, &'a [NamespaceDef])>>,
    closer_inv_order: Vec<Span>,
    closer_invs: HashMap<Span, (Vec<usize>, DeclId)>,
    group_spans: Vec<Option<(Span, Span)>>,
}

fn collect_macro_invocations<'a>(
    sm: &SourceManager,
    groups: &'a [Vec<NamespaceDef>],
    b: Loc,
    seg_idx: Option<usize>,
) -> Result<CollectedMacroInvs<'a>, SplitSegmentRefusal> {
    use RequalReason as R;
    let refuse =
        |decl, reason| SplitSegmentRefusal::new(seg_idx, Some(decl), Some(b), Some(decl), reason);
    let mut opener_inv_order: Vec<Span> = Vec::new();
    let mut opener_invs: HashMap<Span, Vec<(usize, &'a [NamespaceDef])>> = HashMap::new();
    let mut closer_inv_order: Vec<Span> = Vec::new();
    let mut closer_invs: HashMap<Span, (Vec<usize>, DeclId)> = HashMap::new();
    let mut group_spans: Vec<Option<(Span, Span)>> = vec![None; groups.len()];

    for (gi, group) in groups.iter().enumerate() {
        let opener_macro = group.iter().any(|d| {
            d.namespace_kw.is_macro()
                || d.inline_kw.is_some_and(Loc::is_macro)
                || d.name.is_some_and(|s| s.lo.is_macro() || s.hi.is_macro())
                || d.lbrace.is_macro()
        });
        let rb = group[0].rbrace.ok_or_else(|| refuse(group[0].decl, R::UnsupportedForm))?;
        let closer_macro = rb.is_macro();
        if opener_macro != closer_macro {
            return Err(refuse(group[0].decl, R::UnsupportedForm));
        }
        if !opener_macro {
            continue;
        }
        let open_inv = sm.expansion_span(group[0].lbrace);
        let close_inv = sm.expansion_span(rb);
        if !open_inv.lo.is_file()
            || !open_inv.hi.is_file()
            || !close_inv.lo.is_file()
            || !close_inv.hi.is_file()
        {
            return Err(refuse(group[0].decl, R::InsideMacroInvocation));
        }
        for &d in group {
            let all_in_inv =
                [Some(d.namespace_kw), d.inline_kw, d.name.map(|s| s.lo), Some(d.lbrace)]
                    .into_iter()
                    .flatten()
                    .all(|loc| loc.is_macro() && sm.expansion_span(loc) == open_inv);
            if !all_in_inv {
                return Err(refuse(d.decl, R::InsideMacroInvocation));
            }
        }
        opener_invs
            .entry(open_inv)
            .or_insert_with(|| {
                opener_inv_order.push(open_inv);
                Vec::new()
            })
            .push((gi, group.as_slice()));
        closer_invs.entry(close_inv).and_modify(|(idxs, _)| idxs.push(gi)).or_insert_with(|| {
            closer_inv_order.push(close_inv);
            (vec![gi], group[0].decl)
        });
        group_spans[gi] = Some((open_inv, close_inv));
    }

    Ok(CollectedMacroInvs {
        opener_inv_order,
        opener_invs,
        closer_inv_order,
        closer_invs,
        group_spans,
    })
}

fn validate_macro_chain_purity(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    chain: &[NamespaceDef],
    groups: &[Vec<NamespaceDef>],
    (b, next_side): (Loc, SplitSide),
    seg_idx: Option<usize>,
) -> Result<MacroChainProof, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let first_macro_decl =
        chain.iter().find(|&&d| has_macro_structural_token(d)).map_or(chain[0].decl, |d| d.decl);
    let refuse =
        |decl, reason| SplitSegmentRefusal::new(seg_idx, Some(decl), Some(b), Some(decl), reason);
    if pp.scope() != PpRecordScope::Full {
        return Err(refuse(first_macro_decl, R::InsideMacroInvocation));
    }

    let collected = collect_macro_invocations(sm, groups, b, seg_idx)?;
    let mut attr_counts = HashMap::new();
    let mut arg_idents = Vec::new();
    let mut opener_texts: HashMap<Span, String> = HashMap::new();
    let mut closer_texts: HashMap<Span, String> = HashMap::new();

    for inv in collected.opener_inv_order {
        let entries = &collected.opener_invs[&inv];
        let offending = entries[0].1[0].decl;
        let idxs: Vec<usize> = entries.iter().map(|&(gi, _)| gi).collect();
        if !is_contiguous_group_run(&idxs) {
            return Err(refuse(offending, R::UnsupportedForm));
        }
        let inv_groups: Vec<&[NamespaceDef]> = entries.iter().map(|&(_, g)| g).collect();
        let exp = expand_macro_invocation(pp, sm, ast.symbols(), opts, inv)
            .ok_or_else(|| refuse(offending, R::InsideMacroInvocation))?;
        match_macro_opener_tokens(ast, &exp.toks, &inv_groups, &mut attr_counts)
            .ok_or_else(|| refuse(offending, R::InsideMacroInvocation))?;
        if !all_macros_stable(ast, &exp.used_macros, inv.lo, b) {
            return Err(refuse(offending, R::UnsupportedForm));
        }
        let text = sm.span_text(inv).ok_or_else(|| refuse(offending, R::UnsupportedForm))?;
        opener_texts.insert(inv, text.to_owned());
        arg_idents.extend(exp.arg_idents);
    }
    for inv in collected.closer_inv_order {
        let (idxs, offending) = &collected.closer_invs[&inv];
        if !is_contiguous_group_run(idxs) {
            return Err(refuse(*offending, R::UnsupportedForm));
        }
        let exp = expand_macro_invocation(pp, sm, ast.symbols(), opts, inv)
            .ok_or_else(|| refuse(*offending, R::InsideMacroInvocation))?;
        if exp.toks.len() != idxs.len()
            || !exp.toks.iter().all(|t| t.kind == TokKind::Punct(Punct::RBrace))
        {
            return Err(refuse(*offending, R::InsideMacroInvocation));
        }
        if !all_macros_stable(ast, &exp.used_macros, inv.lo, b) {
            return Err(refuse(*offending, R::UnsupportedForm));
        }
        let text = sm.span_text(inv).ok_or_else(|| refuse(*offending, R::UnsupportedForm))?;
        closer_texts.insert(inv, text.to_owned());
        arg_idents.extend(exp.arg_idents);
    }

    if collected.group_spans[0].is_some() {
        let root = groups[0][0].decl;
        if next_side == SplitSide::Moved {
            return Err(refuse(root, R::UnsupportedForm));
        }
        if session.header_plan.as_ref().is_some_and(|plan| plan.renames(root)) {
            // Replaying the edited opener could give this retained segment the moved name.
            return Err(refuse(root, R::InsideMacroInvocation));
        }
    }

    let group_macros = collected
        .group_spans
        .into_iter()
        .map(|entry| {
            entry.map(|(open_inv, close_inv)| MacroGroupInfo {
                opener_macro: opener_texts[&open_inv].clone(),
                opener_span: open_inv,
                closer_macro: closer_texts[&close_inv].clone(),
                closer_span: close_inv,
            })
        })
        .collect();
    Ok(MacroChainProof { attr_counts, group_macros, arg_idents })
}

fn match_macro_opener_tokens(
    ast: &Ast,
    toks: &[Token],
    inv_groups: &[&[NamespaceDef]],
    attr_counts: &mut HashMap<DeclId, usize>,
) -> Option<()> {
    let symbols = ast.symbols();
    let mut i = 0usize;
    let mut idents = Vec::new();
    for &group in inv_groups {
        if group.len() == 1 {
            let def = group[0];
            if def.inline_kw.is_some() {
                let TokKind::Identifier(kw) = toks.get(i)?.kind else { return None };
                if symbols.as_str(kw) != "inline" {
                    return None;
                }
                i += 1;
            }
            let TokKind::Identifier(ns_kw) = toks.get(i)?.kind else { return None };
            if symbols.as_str(ns_kw) != "namespace" {
                return None;
            }
            i += 1;
            let (pre_count, next) =
                parse_attr_specifier_prefix(toks, i, symbols, true, &mut idents)?;
            i = next;
            if let Some(expected) = ast.decls.get(def.decl).name().as_ident() {
                let TokKind::Identifier(actual) = toks.get(i)?.kind else { return None };
                if actual != expected {
                    return None;
                }
                i += 1;
            }
            let (post_count, next) =
                parse_attr_specifier_prefix(toks, i, symbols, false, &mut idents)?;
            i = next;
            if toks.get(i)?.kind != TokKind::Punct(Punct::LBrace) {
                return None;
            }
            i += 1;
            attr_counts.insert(def.decl, pre_count + post_count);
        } else {
            let TokKind::Identifier(ns_kw) = toks.get(i)?.kind else { return None };
            if symbols.as_str(ns_kw) != "namespace" {
                return None;
            }
            i += 1;
            for (ci, &def) in group.iter().enumerate() {
                if ci > 0 {
                    if toks.get(i)?.kind != TokKind::Punct(Punct::ColonColon) {
                        return None;
                    }
                    i += 1;
                }
                if def.inline_kw.is_some() {
                    let TokKind::Identifier(kw) = toks.get(i)?.kind else { return None };
                    if symbols.as_str(kw) != "inline" {
                        return None;
                    }
                    i += 1;
                }
                let expected = ast.decls.get(def.decl).name().as_ident()?;
                let TokKind::Identifier(actual) = toks.get(i)?.kind else { return None };
                if actual != expected {
                    return None;
                }
                i += 1;
                attr_counts.insert(def.decl, 0);
            }
            if toks.get(i)?.kind != TokKind::Punct(Punct::LBrace) {
                return None;
            }
            i += 1;
        }
    }
    (i == toks.len()).then_some(())
}

fn parse_macro_attr_region(
    session: &RequalSession<'_, '_>,
    opts: LexOptions,
    span: Span,
    allow_cxx11: bool,
    b: Loc,
) -> Option<(usize, String, Vec<Symbol>)> {
    let ast = session.ast;
    let symbols = ast.symbols();
    let raw = lex_file_span(session.sm, symbols, opts, span)?;
    if raw.is_empty() {
        return None;
    }
    let mut expanded = Vec::new();
    let mut idents = Vec::new();
    let mut i = 0usize;
    while i < raw.len() {
        let tok = raw[i];
        if let Some((exp, inv_hi)) =
            try_expand_at(session.pp, session.sm, symbols, opts, tok.span.lo)
        {
            if exp.toks.is_empty() || !all_macros_stable(ast, &exp.used_macros, tok.span.lo, b) {
                return None;
            }
            expanded.extend(exp.toks);
            idents.extend(exp.arg_idents);
            while i < raw.len() && raw[i].span.hi <= inv_hi {
                i += 1;
            }
            continue;
        }
        if matches!(tok.kind, TokKind::Punct(Punct::Hash | Punct::HashHash)) {
            return None;
        }
        expanded.push(tok);
        i += 1;
    }
    let count = parse_attr_specifier_seq(&expanded, symbols, allow_cxx11, &mut idents)?;
    let text_span = Span::new(raw.first()?.span.lo, raw.last()?.span.hi);
    let text = session.sm.span_text(text_span)?.to_owned();
    Some((count, text, idents))
}

fn try_expand_at(
    pp: &PpRecord,
    sm: &SourceManager,
    symbols: &Interner,
    opts: LexOptions,
    loc: Loc,
) -> Option<(ExpandedMacro, Loc)> {
    let root_ix = pp.exps().iter().enumerate().find_map(|(idx, exp)| {
        let ix = ExpIx::from_index(idx);
        (pp.parent(ix).is_none() && exp.name == loc).then_some(ix)
    })?;
    let exp = pp.exp(root_ix);
    let end_hi = token_end(sm, symbols, exp.end, opts)?;
    let expanded = expand_macro_tree(pp, sm, symbols, opts, root_ix)?;
    Some((expanded, end_hi))
}

fn expand_macro_invocation(
    pp: &PpRecord,
    sm: &SourceManager,
    symbols: &Interner,
    opts: LexOptions,
    inv_span: Span,
) -> Option<ExpandedMacro> {
    let root_ix = pp.exps().iter().enumerate().find_map(|(idx, exp)| {
        let ix = ExpIx::from_index(idx);
        if pp.parent(ix).is_some() || exp.name != inv_span.lo {
            return None;
        }
        let end_hi = token_end(sm, symbols, exp.end, opts)?;
        (end_hi == inv_span.hi).then_some(ix)
    })?;
    expand_macro_tree(pp, sm, symbols, opts, root_ix)
}

fn expand_macro_tree(
    pp: &PpRecord,
    sm: &SourceManager,
    symbols: &Interner,
    opts: LexOptions,
    root_ix: ExpIx,
) -> Option<ExpandedMacro> {
    let mut children_by_parent: HashMap<(ExpIx, Loc), ExpIx> = HashMap::new();
    let mut total_children = 0usize;
    let mut used_macros = Vec::new();

    for (idx, exp) in pp.exps().iter().enumerate() {
        let ix = ExpIx::from_index(idx);
        let in_tree = ix == root_ix || is_descendant_of(pp, ix, root_ix);
        if !in_tree {
            continue;
        }
        let flags = pp.flags(ix);
        if flags.contains(ExpFlags::IN_DIRECTIVE) || flags.contains(ExpFlags::REGROUPED) {
            return None;
        }
        let def = &pp.def(exp.def).def;
        if def.is_builtin() || def.is_variadic() {
            return None;
        }
        if def.body().any(|t| matches!(t.kind, TokKind::Punct(Punct::Hash | Punct::HashHash))) {
            return None;
        }
        used_macros.push(def.name());
        if let Some(parent) = pp.parent(ix) {
            let key = (parent, sm.spelling_loc(exp.name));
            if children_by_parent.insert(key, ix).is_some() {
                return None;
            }
            total_children += 1;
        }
    }

    let mut out = Vec::new();
    let mut arg_idents = Vec::new();
    let mut consumed = 0usize;
    collect_exp_tokens(
        pp,
        sm,
        symbols,
        opts,
        root_ix,
        &children_by_parent,
        &mut consumed,
        &mut out,
        &mut arg_idents,
        0,
    )?;
    (consumed == total_children && !out.is_empty()).then_some(ExpandedMacro {
        toks: out,
        used_macros,
        arg_idents,
    })
}

fn is_descendant_of(pp: &PpRecord, mut ix: ExpIx, ancestor: ExpIx) -> bool {
    for _ in 0..32 {
        let Some(parent) = pp.parent(ix) else { return false };
        if parent == ancestor {
            return true;
        }
        ix = parent;
    }
    false
}

#[allow(clippy::too_many_arguments, reason = "recursive macro token collection")]
fn collect_exp_tokens(
    pp: &PpRecord,
    sm: &SourceManager,
    symbols: &Interner,
    opts: LexOptions,
    exp_ix: ExpIx,
    children: &HashMap<(ExpIx, Loc), ExpIx>,
    consumed: &mut usize,
    out: &mut Vec<Token>,
    arg_idents: &mut Vec<Symbol>,
    depth: usize,
) -> Option<()> {
    if depth > 16 {
        return None;
    }
    let exp = pp.exp(exp_ix);
    let def = &pp.def(exp.def).def;
    let arg_tokens: Vec<Vec<Token>> = if def.is_function_like() {
        let mut args = Vec::new();
        for arg in pp.args(exp_ix) {
            if !arg.toks.iter().all(|loc| loc.is_file()) {
                return None;
            }
            let toks = if arg.toks.is_empty() {
                Vec::new()
            } else {
                lex_file_span(sm, symbols, opts, arg.span)?
            };
            for tok in &toks {
                if let TokKind::Identifier(sym) = tok.kind {
                    arg_idents.push(sym);
                }
            }
            args.push(toks);
        }
        args
    } else {
        Vec::new()
    };

    let body: Vec<Token> = def.body().collect();
    let mut i = 0usize;
    while i < body.len() {
        if let Some(&child_ix) = children.get(&(exp_ix, body[i].span.lo)) {
            *consumed += 1;
            collect_exp_tokens(
                pp,
                sm,
                symbols,
                opts,
                child_ix,
                children,
                consumed,
                out,
                arg_idents,
                depth + 1,
            )?;
            i += 1;
            if pp.def(pp.exp(child_ix).def).def.is_function_like() {
                if body.get(i)?.kind != TokKind::Punct(Punct::LParen) {
                    return None;
                }
                let mut pdepth = 0u32;
                while i < body.len() {
                    match body[i].kind {
                        TokKind::Punct(Punct::LParen) => pdepth += 1,
                        TokKind::Punct(Punct::RParen) => {
                            pdepth -= 1;
                            if pdepth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if pdepth != 0 {
                    return None;
                }
            }
            continue;
        }
        if def.is_function_like()
            && let TokKind::Identifier(sym) = body[i].kind
            && let Some(p_idx) = def.params().iter().position(|&p| p == sym)
        {
            out.extend_from_slice(arg_tokens.get(p_idx)?);
            i += 1;
            continue;
        }
        out.push(body[i]);
        i += 1;
    }
    Some(())
}
