//! Per-site closure of user token pastes ([cpp.concat], [cpp.subst], WP-5315 / WP-5316).
//! Shape and body reachability depend only on the command. The receipt
//! depends on the interval examined, and admission on the caller's policy.
use std::cell::RefCell;
use std::sync::OnceLock;

use super::super::paste::{
    A7PasteProductPolicy, AssumedPasteName, AssumedPasteProducts, MacroNamePresence,
    MacroNamePresenceKind, MacroNameStatus, MacroNameStatusEvidence, PasteClosure, PasteNameRole,
    PasteProduct, PasteProductClass, PasteSite, PasteSiteKind, PasteUnclosed,
};
use super::derived_tests::{Atom, Definition, Inputs, arguments};
use super::{
    A6Deps, AssumedObservedArms, Ast, BTreeSet, CondKind, CondOutcome, ConfigScopeIndex, FxHashMap,
    FxHashSet, HazardCause, InstanceScan, Interner, LexOptions, Lexer, Loc, MacroA6Provenance,
    NameTable, PlacementAssumptions, PlacementIndex, PlacementOptions, PlacementReason, PpRecord,
    PpRecordScope, Punct, RawInstance, ScanEvent, SkippedChildEdge, SkippedHeaderCache,
    SkippedIncSiteResolution, SourceManager, Span, Step7Evidence, Symbol, TokKind,
    UnknownNeutralityReason, check_skipped_inclusions_for_neutrality, collect_entered_files,
    has_live_never_entered_header, is_fixed_builtin_macro, is_pp_cond_builtin_op, is_scope_keyword,
    is_type_head_keyword, lex_paste, macro_neutrality_record_complete,
};

const MAX_FORWARD_DEPTH: u8 = 8;
const MAX_VIRTUAL_CHAINS: usize = 256;
const MAX_PASTE_OPERANDS: usize = 32;

#[derive(Default)]
struct Caches {
    strict: OnceLock<ConfigScopeIndex>,
    paste: OnceLock<ConfigScopeIndex>,
}

pub(super) fn scope<'a>(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &'a PlacementIndex,
    enabled: bool,
) -> &'a ConfigScopeIndex {
    let cache = index.config_scope(Caches::default);
    let slot = if enabled { &cache.paste } else { &cache.strict };
    slot.get_or_init(|| ConfigScopeIndex::build(ast, sm, pp, index, enabled))
}

fn query<'a>(ast: &'a Ast, sm: &SourceManager, pp: &PpRecord) -> Option<&'a Index> {
    let index = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
        super::super::source_instances(sm, pp)
    })?;
    let cs = scope(ast, sm, pp, index, true);
    (!cs.has_bmi_image).then_some(&cs.a7)
}

type Entries = BTreeSet<AssumedPasteName>;

#[derive(Clone, PartialEq, Eq)]
enum VirtualOperand {
    Literal { atom: Atom, forwarded: bool },
    Param { index: usize, forwarded: bool },
}

#[derive(Clone, PartialEq, Eq)]
struct VirtualChain {
    operands: Vec<VirtualOperand>,
    root: Symbol,
    via: Vec<Symbol>,
    depth: u8,
}

type ChainGroup = (Symbol, Vec<String>, Vec<VirtualChain>);

enum NodeState {
    Visiting,
    Done(Result<Vec<VirtualChain>, PasteUnclosed>),
}

#[derive(Default)]
pub(super) struct Index {
    names: FxHashMap<String, MacroNamePresence>,
    taint: bool,
    closures: FxHashMap<String, PasteClosure>,
    receipts: FxHashMap<Loc, Vec<(Loc, Entries)>>,
}

struct Body {
    of: Symbol,
    live: bool,
    file: String,
    params: Vec<Symbol>,
    tokens: Vec<Atom>,
    ranges: Vec<(u32, u32)>,
}

#[derive(Default)]
pub(super) struct Proofs {
    pub(super) index: Index,
    pub(super) unread: bool,
    /// A forwarded numeric test would taint the older static rule. Keep
    /// that rule unchanged, including when the caller has opted into A7.
    pub(super) numeric_test: bool,
    invalid: FxHashSet<(bool, Loc)>,
    // Actual pass-two uses, excluding static Rule P and locally undefined
    // names. The scratch source manager has its own location space.
    used: RefCell<FxHashSet<(bool, Loc)>>,
    skipped: Vec<(Loc, Loc, Loc, Entries)>,
    bodies: Vec<Body>,
    products: FxHashMap<Symbol, Entries>,
    chain_groups: FxHashMap<Symbol, Vec<ChainGroup>>,
    node_errors: FxHashMap<Symbol, PasteUnclosed>,
}

fn builtin(name: &str) -> bool {
    is_fixed_builtin_macro(name)
        || is_pp_cond_builtin_op(name)
        || matches!(name, "defined" | "__VA_ARGS__" | "__VA_OPT__")
}

fn is_reserved(name: &str) -> bool {
    name.starts_with("__")
        || name
            .strip_prefix('_')
            .and_then(|s| s.as_bytes().first())
            .is_some_and(u8::is_ascii_uppercase)
}

fn forbidden(name: &str) -> bool {
    builtin(name) || is_scope_keyword(name) || is_type_head_keyword(name)
}

fn presence(
    sm: &SourceManager,
    kind: MacroNamePresenceKind,
    loc: Loc,
    live: bool,
) -> MacroNamePresence {
    let lc = loc.is_valid().then(|| sm.line_col(loc)).flatten();
    let file = lc.map_or_else(
        || {
            match kind {
                MacroNamePresenceKind::CommandLine => "<command line>",
                MacroNamePresenceKind::Builtin | MacroNamePresenceKind::Platform => "<built-in>",
                _ => "<unknown>",
            }
            .to_owned()
        },
        |l| sm.file_name(l.file).to_owned(),
    );
    MacroNamePresence { kind, file, line: lc.map_or(0, |l| l.line), loc, live }
}

const PASTE: Atom = Atom::Punct(Punct::HashHash);

fn operand(body: &[Atom], i: usize) -> bool {
    (i > 0 && body[i - 1] == PASTE) || body.get(i + 1) == Some(&PASTE)
}

fn regular(def: &Definition) -> bool {
    if !def.body.contains(&PASTE) {
        return true;
    }
    !def.irregular
        && def.body.iter().enumerate().all(|(i, &t)| {
            if t == PASTE {
                return i > 0 && i + 1 < def.body.len() && !operand(&def.body, i);
            }
            if !operand(&def.body, i) {
                return true;
            }
            matches!(t, Atom::Ident(_, true) | Atom::Number(_))
                && !(i > 0 && def.body[i - 1] == Atom::Punct(Punct::Hash))
        })
}

fn has_cc_ident(table: &NameTable, tokens: &[Atom]) -> bool {
    tokens.iter().any(|t| {
        matches!(t, Atom::Ident(s, _) if table.entries.get(s).is_some_and(|e| e.cc))
    })
}

fn direct_chains(sym: Symbol, def: &Definition) -> Result<Vec<VirtualChain>, PasteUnclosed> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < def.body.len() {
        if def.body.get(i + 1) != Some(&PASTE) {
            i += 1;
            continue;
        }
        let mut operands = Vec::new();
        loop {
            let op = match def.body[i] {
                Atom::Ident(s, true) if def.params.contains(&s) => {
                    let index = def.params.iter().position(|&p| p == s).expect("parameter");
                    VirtualOperand::Param { index, forwarded: false }
                }
                other => VirtualOperand::Literal { atom: other, forwarded: false },
            };
            operands.push(op);
            i += 1;
            if def.body.get(i) != Some(&PASTE) {
                break;
            }
            i += 1;
        }
        if operands.len() > MAX_PASTE_OPERANDS {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        out.push(VirtualChain { operands, root: sym, via: Vec::new(), depth: 0 });
    }
    Ok(out)
}

fn group_chains(syms: &Interner, chains: &[VirtualChain]) -> Vec<ChainGroup> {
    let mut groups: Vec<ChainGroup> = Vec::new();
    for ch in chains {
        let via: Vec<String> = ch.via.iter().map(|&s| syms.as_str(s).to_owned()).collect();
        if let Some((_, _, list)) =
            groups.iter_mut().find(|(root, gvia, _)| *root == ch.root && *gvia == via)
        {
            list.push(ch.clone());
        } else {
            groups.push((ch.root, via, vec![ch.clone()]));
        }
    }
    groups
}

struct BodyLift {
    lifted: Vec<VirtualChain>,
    closed: Vec<VirtualChain>,
}

struct Context<'a> {
    table: &'a NameTable,
    inputs: &'a Inputs,
    syms: &'a Interner,
    opts: LexOptions,
}

impl<'a> Context<'a> {
    fn forward_regular_err(&self, sym: Symbol) -> Result<(), PasteUnclosed> {
        let e = &self.table.entries[&sym];
        if e.platform_def {
            return Err(PasteUnclosed::PlatformPaste);
        }
        if !e.user_def
            || e.defined_in_prefix
            || self.table.pragma_pushed_or_popped.contains(&sym)
        {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        let Some(defs) = self.inputs.definitions.get(&sym) else {
            return Err(PasteUnclosed::IrregularDefinition);
        };
        if defs.is_empty() {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        if defs.iter().any(|d| {
            d.variadic
                || d.body.iter().any(|t| {
                    matches!(
                        t,
                        Atom::Ident(s, _)
                            if matches!(self.syms.as_str(*s), "__VA_ARGS__" | "__VA_OPT__")
                    )
                })
        }) {
            return Err(PasteUnclosed::VariadicLink);
        }
        if e.has_paste && !defs.iter().any(|d| d.body.contains(&PASTE)) {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        if defs.iter().all(|d| {
            regular(d)
                && d.function == defs[0].function
                && d.params.len() == defs[0].params.len()
        }) {
            Ok(())
        } else {
            Err(PasteUnclosed::IrregularDefinition)
        }
    }

    fn leaf(&self, sym: Symbol) -> bool {
        let Some(e) = self.table.entries.get(&sym) else { return false };
        if !e.user_def
            || e.platform_def
            || e.is_open()
            || e.unstable_evidence
            || e.has_undef
            || e.defined_in_prefix
            || e.multiple_def_sites
            || e.any_func_like
            || e.breaks_b()
            || e.paren_unbalanced
            || e.bracket_unbalanced
            || self.table.all_unstable
            || self.table.pragma_pushed_or_popped.contains(&sym)
        {
            return false;
        }
        let Some([def]) = self.inputs.definitions.get(&sym).map(Vec::as_slice) else {
            return false;
        };
        let mut brackets = Vec::new();
        let mut parens = 0usize;
        for &t in &def.body {
            match t {
                Atom::Punct(Punct::Hash | Punct::HashHash | Punct::LBrace | Punct::RBrace) => {
                    return false;
                }
                Atom::Punct(Punct::Comma) if parens == 0 => return false,
                Atom::Punct(Punct::LParen) => {
                    parens += 1;
                    brackets.push(Punct::RParen);
                }
                Atom::Punct(Punct::LSquare) => brackets.push(Punct::RSquare),
                Atom::Punct(p @ (Punct::RParen | Punct::RSquare)) => {
                    if brackets.pop() != Some(p) {
                        return false;
                    }
                    if p == Punct::RParen {
                        parens -= 1;
                    }
                }
                Atom::Ident(s, _)
                    if forbidden(self.syms.as_str(s)) || self.table.entries.contains_key(&s) =>
                {
                    return false;
                }
                _ => {}
            }
        }
        brackets.is_empty()
    }

    fn classify(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
    ) -> Result<PasteProductClass, PasteUnclosed> {
        let spelling = self.syms.as_str(sym);
        if forbidden(spelling) {
            return Err(PasteUnclosed::ProductScopeToken);
        }
        if let Some(p) = names.get(spelling) {
            return if self.leaf(sym) {
                Ok(PasteProductClass::Leaf)
            } else {
                Err(PasteUnclosed::ProductHasEntry(p.clone()))
            };
        }
        if is_reserved(spelling) {
            return Err(PasteUnclosed::ProductReserved);
        }
        if self.table.derived_test_taint {
            return Err(PasteUnclosed::DerivedTestTaint);
        }
        Ok(PasteProductClass::Plain)
    }

    fn check_direct_token(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        atom: Atom,
    ) -> Result<&'a str, PasteUnclosed> {
        match atom {
            Atom::Ident(a, true) => {
                let n = self.syms.as_str(a);
                if builtin(n) || names.contains_key(n) {
                    return Err(PasteUnclosed::ArgumentIsMacro);
                }
                Ok(n)
            }
            Atom::Number(a) => Ok(self.syms.as_str(a)),
            _ => Err(PasteUnclosed::ArgumentNotOneToken),
        }
    }

    fn check_silent_token(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        atom: Atom,
    ) -> Result<(&'a str, Option<&'a str>), PasteUnclosed> {
        match atom {
            Atom::Ident(a, true) => {
                let n = self.syms.as_str(a);
                if builtin(n) || names.contains_key(n) || is_reserved(n) {
                    return Err(PasteUnclosed::ForwardedEntry);
                }
                if self.table.derived_test_taint {
                    return Err(PasteUnclosed::DerivedTestTaint);
                }
                Ok((n, Some(n)))
            }
            Atom::Number(a) => Ok((self.syms.as_str(a), None)),
            _ => Err(PasteUnclosed::ForwardedShape),
        }
    }

    fn call_args<'t>(
        &self,
        callee: Symbol,
        after: &'t [Atom],
        check_cc: bool,
    ) -> Result<Vec<&'t [Atom]>, PasteUnclosed> {
        let defs = &self.inputs.definitions[&callee];
        let args = if defs[0].function {
            arguments(after, defs[0].params.len()).ok_or(PasteUnclosed::IrregularSite)?
        } else if after.first() == Some(&Atom::Punct(Punct::LParen)) {
            return Err(PasteUnclosed::IrregularSite);
        } else {
            Vec::new()
        };
        if check_cc && args.iter().any(|arg| has_cc_ident(self.table, arg)) {
            return Err(PasteUnclosed::ForwardedShape);
        }
        Ok(args)
    }

    fn lift_body_site(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        caller: Symbol,
        caller_params: &[Symbol],
        callee: Symbol,
        callee_chains: &[VirtualChain],
        after: &[Atom],
    ) -> Result<BodyLift, PasteUnclosed> {
        let args = self.call_args(callee, after, true)?;
        let mut lifted = Vec::new();
        let mut closed = Vec::new();
        for ch in callee_chains {
            let mut operands = Vec::with_capacity(ch.operands.len());
            let mut has_caller_param = false;
            for op in &ch.operands {
                match *op {
                    VirtualOperand::Literal { atom, forwarded } => {
                        operands.push(VirtualOperand::Literal { atom, forwarded });
                    }
                    VirtualOperand::Param { index, forwarded } => {
                        let arg_slice = args[index];
                        if let [arg] = arg_slice {
                            if let Atom::Ident(p, true) = *arg
                                && let Some(caller_idx) =
                                    caller_params.iter().position(|&cp| cp == p)
                            {
                                has_caller_param = true;
                                operands.push(VirtualOperand::Param {
                                    index: caller_idx,
                                    forwarded: true,
                                });
                            } else if matches!(
                                arg,
                                Atom::Ident(p, false) if caller_params.contains(p)
                            ) {
                                return Err(PasteUnclosed::ForwardedShape);
                            } else if forwarded {
                                self.check_silent_token(names, *arg)?;
                                operands.push(VirtualOperand::Literal {
                                    atom: *arg,
                                    forwarded: true,
                                });
                            } else {
                                self.check_direct_token(names, *arg)?;
                                operands.push(VirtualOperand::Literal {
                                    atom: *arg,
                                    forwarded: false,
                                });
                            }
                        } else {
                            let mentions_param = arg_slice.iter().any(|t| {
                                matches!(t, Atom::Ident(p, _) if caller_params.contains(p))
                            });
                            return Err(if forwarded || mentions_param {
                                PasteUnclosed::ForwardedShape
                            } else {
                                PasteUnclosed::ArgumentNotOneToken
                            });
                        }
                    }
                }
            }
            if has_caller_param {
                if ch.depth >= MAX_FORWARD_DEPTH {
                    return Err(PasteUnclosed::ForwardBound);
                }
                let mut via = Vec::with_capacity(ch.via.len() + 1);
                via.push(caller);
                via.extend_from_slice(&ch.via);
                lifted.push(VirtualChain {
                    operands,
                    root: ch.root,
                    via,
                    depth: ch.depth + 1,
                });
            } else {
                closed.push(VirtualChain {
                    operands,
                    root: ch.root,
                    via: ch.via.clone(),
                    depth: ch.depth,
                });
            }
        }
        Ok(BodyLift { lifted, closed })
    }

    fn eval_closed_chains(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        chains: &[VirtualChain],
    ) -> Result<Vec<PasteProduct>, PasteUnclosed> {
        let mut products = Vec::new();
        for ch in chains {
            let mut pieces = Vec::with_capacity(ch.operands.len());
            let mut forwarded_toks = BTreeSet::new();
            for op in &ch.operands {
                let VirtualOperand::Literal { atom, forwarded } = *op else {
                    return Err(PasteUnclosed::ArgumentForwarded);
                };
                if forwarded {
                    let (spelling, ident) = self.check_silent_token(names, atom)?;
                    pieces.push(spelling);
                    if let Some(id) = ident {
                        forwarded_toks.insert(id.to_owned());
                    }
                } else {
                    let (Atom::Ident(s, true) | Atom::Number(s)) = atom else {
                        return Err(PasteUnclosed::ArgumentNotOneToken);
                    };
                    pieces.push(self.syms.as_str(s));
                }
            }
            let prod = self.eval_pieces(names, &pieces, forwarded_toks)?;
            if !products.contains(&prod) {
                products.push(prod);
            }
        }
        Ok(products)
    }

    fn eval_site(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        sym: Symbol,
        chains: &[VirtualChain],
        after: &[Atom],
        outer: &[Symbol],
    ) -> Result<Vec<PasteProduct>, PasteUnclosed> {
        let check_cc = chains.iter().any(|ch| ch.depth > 0);
        let args = self.call_args(sym, after, check_cc)?;
        let mut products = Vec::new();
        for ch in chains {
            let mut pieces = Vec::with_capacity(ch.operands.len());
            let mut forwarded_toks = BTreeSet::new();
            for op in &ch.operands {
                match *op {
                    VirtualOperand::Literal { atom, forwarded } => {
                        if forwarded {
                            let (spelling, ident) = self.check_silent_token(names, atom)?;
                            pieces.push(spelling);
                            if let Some(id) = ident {
                                forwarded_toks.insert(id.to_owned());
                            }
                        } else {
                            let (Atom::Ident(s, true) | Atom::Number(s)) = atom else {
                                return Err(PasteUnclosed::ArgumentNotOneToken);
                            };
                            pieces.push(self.syms.as_str(s));
                        }
                    }
                    VirtualOperand::Param { index, forwarded } => {
                        let [arg] = args[index] else {
                            return Err(if forwarded {
                                PasteUnclosed::ForwardedShape
                            } else {
                                PasteUnclosed::ArgumentNotOneToken
                            });
                        };
                        if matches!(arg, Atom::Ident(a, _) if outer.contains(a)) {
                            return Err(PasteUnclosed::ArgumentForwarded);
                        }
                        if forwarded {
                            let (spelling, ident) = self.check_silent_token(names, *arg)?;
                            pieces.push(spelling);
                            if let Some(id) = ident {
                                forwarded_toks.insert(id.to_owned());
                            }
                        } else {
                            pieces.push(self.check_direct_token(names, *arg)?);
                        }
                    }
                }
            }
            let prod = self.eval_pieces(names, &pieces, forwarded_toks)?;
            if !products.contains(&prod) {
                products.push(prod);
            }
        }
        Ok(products)
    }

    fn eval_pieces(
        &self,
        names: &FxHashMap<String, MacroNamePresence>,
        pieces: &[&str],
        forwarded_toks: BTreeSet<String>,
    ) -> Result<PasteProduct, PasteUnclosed> {
        if pieces.len() < 2 || pieces.len() > MAX_PASTE_OPERANDS {
            return Err(PasteUnclosed::IrregularDefinition);
        }
        let mut text = String::new();
        let mut result = None;
        for start in 0..pieces.len() - 1 {
            text.clear();
            text.push_str(pieces[start]);
            for end in start + 2..=pieces.len() {
                text.push_str(pieces[end - 1]);
                let final_token = start == 0 && end == pieces.len();
                let class = match lex_paste(self.syms, self.opts, &text) {
                    Some(TokKind::Identifier(s)) if final_token => self.classify(names, s)?,
                    Some(TokKind::Identifier(_)) => continue,
                    Some(TokKind::PpNumber) => PasteProductClass::Number,
                    _ => return Err(PasteUnclosed::ProductNotOneToken),
                };
                if final_token {
                    result = Some(PasteProduct {
                        spelling: text.clone(),
                        class,
                        forwarded: forwarded_toks.iter().cloned().collect(),
                    });
                }
            }
        }
        result.ok_or(PasteUnclosed::ProductNotOneToken)
    }
}

fn resolve_node(
    ctx: &Context<'_>,
    names: &FxHashMap<String, MacroNamePresence>,
    states: &mut FxHashMap<Symbol, NodeState>,
    sym: Symbol,
) -> Result<Vec<VirtualChain>, PasteUnclosed> {
    if let Some(state) = states.get(&sym) {
        return match state {
            NodeState::Visiting => Err(PasteUnclosed::ForwardCycle),
            NodeState::Done(res) => res.clone(),
        };
    }
    if let Err(err) = ctx.forward_regular_err(sym) {
        states.insert(sym, NodeState::Done(Err(err.clone())));
        return Err(err);
    }
    states.insert(sym, NodeState::Visiting);
    let defs = &ctx.inputs.definitions[&sym];
    let mut chains = Vec::new();
    let result = (|| -> Result<Vec<VirtualChain>, PasteUnclosed> {
        for d in defs {
            if d.body.contains(&PASTE) {
                for ch in direct_chains(sym, d)? {
                    if chains.len() >= MAX_VIRTUAL_CHAINS {
                        return Err(PasteUnclosed::ForwardBound);
                    }
                    chains.push(ch);
                }
            }
            for (i, &atom) in d.body.iter().enumerate() {
                let Atom::Ident(q, _) = atom else { continue };
                if d.params.contains(&q)
                    || operand(&d.body, i)
                    || !ctx.table.entries.get(&q).is_some_and(|qe| qe.paste_star)
                {
                    continue;
                }
                let q_chains = resolve_node(ctx, names, states, q)?;
                if q_chains.is_empty() {
                    continue;
                }
                let lift =
                    ctx.lift_body_site(names, sym, &d.params, q, &q_chains, &d.body[i + 1..])?;
                for ch in lift.lifted {
                    if chains.len() >= MAX_VIRTUAL_CHAINS {
                        return Err(PasteUnclosed::ForwardBound);
                    }
                    chains.push(ch);
                }
            }
        }
        Ok(chains)
    })();
    states.insert(sym, NodeState::Done(result.clone()));
    result
}

fn add_entries(entries: &mut Entries, products: &[PasteProduct]) {
    for p in products {
        if p.class == PasteProductClass::Plain {
            entries.insert(AssumedPasteName {
                name: p.spelling.clone(),
                role: PasteNameRole::Product,
            });
        }
        for tok in &p.forwarded {
            entries.insert(AssumedPasteName {
                name: tok.clone(),
                role: PasteNameRole::Forwarded { product: p.spelling.clone() },
            });
        }
    }
}

fn group_len(tokens: &[Atom]) -> usize {
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate() {
        match t {
            Atom::Punct(Punct::LParen) => depth += 1,
            Atom::Punct(Punct::RParen) if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ if depth == 0 => break,
            _ => {}
        }
    }
    0
}

impl Proofs {
    pub(super) fn use_site(&self, scratch: bool, loc: Loc) -> bool {
        if self.invalid.contains(&(scratch, loc)) {
            return false;
        }
        self.used.borrow_mut().insert((scratch, loc));
        true
    }

    pub(super) fn finish(mut self, instances: &FxHashMap<Loc, InstanceScan>) -> Index {
        let used = self.used.into_inner();
        for events in self.index.receipts.values_mut() {
            events.retain(|(at, _)| used.contains(&(false, *at)));
        }
        self.index.receipts.retain(|_, events| !events.is_empty());
        for (base, hash, at, entries) in self.skipped {
            if used.contains(&(true, at)) {
                self.index.receipts.entry(base).or_default().push((hash, entries));
            }
        }
        self.index.propagate(instances);
        self.index
    }

    pub(super) fn note_body(
        &mut self,
        sm: &SourceManager,
        of: Symbol,
        params: &[Symbol],
        tokens: &[Atom],
        spans: &[Span],
        prov: &MacroA6Provenance<'_>,
    ) {
        if !tokens.iter().any(|t| matches!(t, Atom::Ident(s, _) if !params.contains(s))) {
            return;
        }
        let Some((file, _)) = sm.offset_of(spans[0].lo) else { return };
        let ranges = spans
            .iter()
            .map(|s| {
                (sm.offset_of(s.lo).map_or(0, |(_, x)| x), sm.offset_of(s.hi).map_or(0, |(_, x)| x))
            })
            .collect();
        let live = matches!(
            prov,
            MacroA6Provenance::Live { .. } | MacroA6Provenance::Unmapped { is_live: true }
        );
        self.bodies.push(Body {
            of,
            file: sm.file_name(file).to_owned(),
            params: params.to_vec(),
            tokens: tokens.to_vec(),
            ranges,
            live,
        });
    }

    fn inventory(&mut self, table: &NameTable, syms: &Interner, sm: &SourceManager, pp: &PpRecord) {
        use MacroNamePresenceKind as K;
        self.index.taint = table.derived_test_taint;
        for (&s, e) in &table.entries {
            let (kind, loc, live) = if table.pragma_pushed_or_popped.contains(&s) {
                (K::PushPop, Loc::INVALID, true)
            } else if e.cmdline {
                (K::CommandLine, Loc::INVALID, true)
            } else if e.user_def {
                let loc = e
                    .single_def_site
                    .and_then(|(f, off)| sm.unique_file_loc(f, off))
                    .unwrap_or(Loc::INVALID);
                (K::Defined, loc, e.live_user_def)
            } else if e.platform_def {
                (K::Platform, Loc::INVALID, true)
            } else if e.has_undef {
                (K::Undefined, Loc::INVALID, e.live_unstable_evidence)
            } else {
                let arm = e.tested_witness.map(|(_, c)| pp.cond(c));
                (
                    K::Tested,
                    arm.map_or(Loc::INVALID, |r| r.hash),
                    arm.is_some_and(|r| {
                        matches!(r.outcome(), CondOutcome::Taken | CondOutcome::NotTaken)
                    }),
                )
            };
            self.index.names.insert(syms.as_str(s).to_owned(), presence(sm, kind, loc, live));
        }
        for s in &table.pragma_pushed_or_popped {
            self.index
                .names
                .entry(syms.as_str(*s).to_owned())
                .or_insert_with(|| presence(sm, K::PushPop, Loc::INVALID, true));
        }
    }

    // Full records supply exact locations even when several live instances
    // share a physical definition. Keep read-text test/pragma precedence.
    pub(super) fn locations(&mut self, ast: &Ast, sm: &SourceManager, pp: &PpRecord) {
        use MacroNamePresenceKind as K;
        let mut locate = |name: &str, loc: Loc, kind: K, live: bool| {
            if let Some(p) = self.index.names.get_mut(name)
                && p.kind == kind
                && !p.loc.is_valid()
                && p.live == live
            {
                *p = presence(sm, kind, loc, live);
            }
        };
        for d in pp.defs() {
            let name = ast.symbols().as_str(d.def.name());
            for k in [K::Defined, K::Platform, K::CommandLine] {
                locate(name, d.hash, k, true);
            }
        }
        for u in pp.undefs() {
            locate(ast.symbols().as_str(u.name), u.hash, K::Undefined, true);
        }
        for e in pp.stack_events() {
            locate(ast.symbols().as_str(e.name), e.at, K::PushPop, true);
        }
        for d in pp.skipped_macros() {
            if let Some(name) = d.name() {
                locate(name, d.hash, if d.is_define() { K::Defined } else { K::Undefined }, false);
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn close_bodies(
        &mut self,
        table: &mut NameTable,
        inputs: &Inputs,
        syms: &Interner,
        opts: LexOptions,
        sm: &SourceManager,
        pp: &PpRecord,
    ) {
        self.inventory(table, syms, sm, pp);
        let ctx = Context { table, inputs, syms, opts };
        let mut failed = FxHashSet::default();
        let mut parents: FxHashMap<Symbol, Vec<Symbol>> = FxHashMap::default();
        let mut paste_nodes = Vec::new();
        let mut user = Vec::new();
        for (&s, e) in &table.entries {
            if !e.paste_star {
                continue;
            }
            paste_nodes.push(s);
            if e.has_paste && e.user_def {
                let regular = ctx.forward_regular_err(s).is_ok();
                self.index.closures.insert(
                    syms.as_str(s).to_owned(),
                    PasteClosure {
                        regular,
                        sites: Vec::new(),
                        products: regular.then(Entries::new),
                    },
                );
                user.push(s);
                if !regular {
                    failed.insert(s);
                }
            }
            if e.platform_def {
                failed.insert(s);
            }
            for &r in &e.body_refs {
                if table.entries.get(&r).is_some_and(|re| re.paste_star) {
                    parents.entry(r).or_default().push(s);
                }
            }
        }

        // Phase 1: resolve virtual paste chains across all `paste*` macros.
        let mut states: FxHashMap<Symbol, NodeState> = FxHashMap::default();
        for &s in &paste_nodes {
            match resolve_node(&ctx, &self.index.names, &mut states, s) {
                Ok(chains) => {
                    if !chains.is_empty() {
                        self.chain_groups.insert(s, group_chains(syms, &chains));
                    }
                }
                Err(err) => {
                    failed.insert(s);
                    self.node_errors.insert(s, err);
                }
            }
        }

        // Phase 2: evaluate closed body sites and record any failed body sites
        // against the pasting root closures.
        for body in self.bodies.drain(..) {
            let caller_err = self.node_errors.get(&body.of).cloned();
            for (i, &atom) in body.tokens.iter().enumerate() {
                let Atom::Ident(q, _) = atom else { continue };
                if body.params.contains(&q)
                    || operand(&body.tokens, i)
                    || !table.entries.get(&q).is_some_and(|qe| qe.paste_star)
                {
                    continue;
                }
                let after = &body.tokens[i + 1..];
                let byte_range = (body.ranges[i].0, body.ranges[i + group_len(after)].1);
                let of = syms.as_str(body.of).to_owned();
                if let Some(NodeState::Done(Ok(q_chains))) = states.get(&q) {
                    if q_chains.is_empty() {
                        continue;
                    }
                    let q_groups = group_chains(syms, q_chains);
                    match ctx.lift_body_site(
                        &self.index.names,
                        body.of,
                        &body.params,
                        q,
                        q_chains,
                        after,
                    ) {
                        Ok(lift) => {
                            if let Some(err) = &caller_err {
                                for (root, via, _) in &q_groups {
                                    self.index.site(
                                        syms.as_str(*root),
                                        PasteSite {
                                            file: body.file.clone(),
                                            byte_range,
                                            kind: PasteSiteKind::Body { of: of.clone() },
                                            live: body.live,
                                            via: via.clone(),
                                            outcome: Err(err.clone()),
                                        },
                                    );
                                }
                            } else {
                                for (root, via, closed_chains) in group_chains(syms, &lift.closed) {
                                    let outcome =
                                        ctx.eval_closed_chains(&self.index.names, &closed_chains);
                                    match &outcome {
                                        Ok(p) => {
                                            add_entries(
                                                self.products.entry(body.of).or_default(),
                                                p,
                                            );
                                        }
                                        Err(_) => {
                                            failed.insert(body.of);
                                        }
                                    }
                                    self.index.site(
                                        syms.as_str(root),
                                        PasteSite {
                                            file: body.file.clone(),
                                            byte_range,
                                            kind: PasteSiteKind::Body { of: of.clone() },
                                            live: body.live,
                                            via,
                                            outcome,
                                        },
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            failed.insert(body.of);
                            for (root, via, _) in &q_groups {
                                self.index.site(
                                    syms.as_str(*root),
                                    PasteSite {
                                        file: body.file.clone(),
                                        byte_range,
                                        kind: PasteSiteKind::Body { of: of.clone() },
                                        live: body.live,
                                        via: via.clone(),
                                        outcome: Err(err.clone()),
                                    },
                                );
                            }
                        }
                    }
                } else if self.index.closures.contains_key(syms.as_str(q)) {
                    let err = self
                        .node_errors
                        .get(&q)
                        .cloned()
                        .unwrap_or(PasteUnclosed::IrregularDefinition);
                    failed.insert(body.of);
                    self.index.site(
                        syms.as_str(q),
                        PasteSite {
                            file: body.file.clone(),
                            byte_range,
                            kind: PasteSiteKind::Body { of },
                            live: body.live,
                            via: Vec::new(),
                            outcome: Err(err),
                        },
                    );
                }
            }
        }

        // Phase 3: propagate failures and exact local-product unions over
        // reverse edges. Cycles terminate because only a new entry or failure
        // schedules a revisit.
        let mut pending = paste_nodes;
        while let Some(s) = pending.pop() {
            let Some(next) = parents.get(&s) else { continue };
            for &parent in next {
                if failed.contains(&s) {
                    if failed.insert(parent) {
                        pending.push(parent);
                    }
                } else if let Some(from) = self.products.get(&s).cloned() {
                    let to = self.products.entry(parent).or_default();
                    let old = to.len();
                    to.extend(from);
                    if to.len() != old {
                        pending.push(parent);
                    }
                }
            }
        }
        if self.unread {
            return;
        }
        let mut seen = FxHashSet::default();
        while let Some(s) = user.pop() {
            if !seen.insert(s) {
                continue;
            }
            let e = table.entries.get_mut(&s).expect("body graph node");
            if failed.contains(&s) {
                // A closed callee must never make an unclosed caller appear cold.
                e.unclosable_paste = true;
                e.unstable_evidence = true;
                self.chain_groups.remove(&s);
            } else {
                e.a7_closed = true;
            }
            if let Some(next) = parents.get(&s) {
                user.extend(next);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn scan(
        &mut self,
        table: &NameTable,
        syms: &Interner,
        opts: LexOptions,
        sm: &SourceManager,
        pp: &PpRecord,
        raw: &[RawInstance],
        skipped: &SkippedHeaderCache,
    ) {
        let ctx = Context { table, inputs: &table.derived_tests, syms, opts };
        let mut summaries = FxHashMap::default();
        for (key, file) in &skipped.files {
            let sites = self.file(&ctx, &skipped.scratch_sm, None, &file.events);
            if !sites.is_empty() {
                summaries.insert(key, sites);
            }
        }
        for r in raw {
            let receipts = self.file(&ctx, sm, Some(pp), &r.events);
            for ev in &r.events {
                let ScanEvent::Include { hash, .. } = ev else { continue };
                let Some(SkippedIncSiteResolution::UserHeader { root }) = skipped.sites.get(hash)
                else {
                    continue;
                };
                let mut pending = vec![root];
                let mut seen = FxHashSet::default();
                while let Some(key) = pending.pop() {
                    if !seen.insert(key) {
                        continue;
                    }
                    if let Some(sites) = summaries.get(key) {
                        for (at, entries) in sites {
                            self.skipped.push((r.base, *hash, *at, entries.clone()));
                        }
                    }
                    if let Some(file) = skipped.files.get(key) {
                        for edge in &file.child_edges {
                            if let SkippedChildEdge::UserHeader(child) = edge {
                                pending.push(child);
                            }
                        }
                    }
                }
            }
            if !receipts.is_empty() {
                self.index.receipts.insert(r.base, receipts);
            }
        }
        for cl in self.index.closures.values_mut() {
            cl.sites.sort_by(|a, b| {
                (&a.file, a.byte_range, &a.via).cmp(&(&b.file, b.byte_range, &b.via))
            });
            if self.unread {
                cl.products = None;
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn file(
        &mut self,
        ctx: &Context<'_>,
        sm: &SourceManager,
        pp: Option<&PpRecord>,
        events: &[ScanEvent],
    ) -> Vec<(Loc, Entries)> {
        let mut receipts = Vec::new();
        let mut stack = Vec::new();
        let mut live = pp.is_some();
        let atoms = OnceLock::new();
        for (i, ev) in events.iter().enumerate() {
            if let ScanEvent::Cond { cond_ix, .. } = ev
                && let Some(pp) = pp
            {
                let row = pp.cond(*cond_ix);
                match row.kind() {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        stack.push(live);
                        live &= row.outcome() == CondOutcome::Taken;
                    }
                    CondKind::Endif => live = stack.pop().unwrap_or(false),
                    _ => {
                        live = stack.last().copied().unwrap_or(false)
                            && row.outcome() == CondOutcome::Taken;
                    }
                }
            }
            match ev {
                ScanEvent::Cond { hash, .. }
                | ScanEvent::Include { hash, is_header_name: false, .. }
                | ScanEvent::NonInertDir { hash } => self.directive(ctx, sm, *hash, live),
                _ => {}
            }
            let &ScanEvent::Ident { span, sym } = ev else { continue };
            let Some(e) = ctx.table.entries.get(&sym) else { continue };
            let has_chains = self.chain_groups.contains_key(&sym);
            if !(e.a7_closed || (e.user_def && e.has_paste) || has_chains) {
                continue;
            }
            let mut entries = self.products.get(&sym).cloned().unwrap_or_default();
            if has_chains {
                let tokens = atoms.get_or_init(|| event_atoms(sm, ctx.syms, events));
                let after = &tokens[i + 1..];
                let hi = match &events[i + group_len(after)] {
                    ScanEvent::Punct { hi, .. } => *hi,
                    _ => span.hi,
                };
                let groups = self.chain_groups[&sym].clone();
                for (root, via, group_chains) in groups {
                    let outcome = ctx.eval_site(&self.index.names, sym, &group_chains, after, &[]);
                    if let Ok(p) = &outcome {
                        add_entries(&mut entries, p);
                    } else {
                        self.invalid.insert((pp.is_none(), span.lo));
                    }
                    self.index.located_site(
                        sm,
                        ctx.syms.as_str(root),
                        span.lo,
                        hi,
                        PasteSiteKind::Text,
                        live,
                        via,
                        outcome,
                    );
                }
                if self.invalid.contains(&(pp.is_none(), span.lo)) {
                    continue;
                }
            } else if e.user_def && e.has_paste {
                let tokens = atoms.get_or_init(|| event_atoms(sm, ctx.syms, events));
                let after = &tokens[i + 1..];
                let hi = match &events[i + group_len(after)] {
                    ScanEvent::Punct { hi, .. } => *hi,
                    _ => span.hi,
                };
                let err = self
                    .node_errors
                    .get(&sym)
                    .cloned()
                    .unwrap_or(PasteUnclosed::IrregularDefinition);
                self.invalid.insert((pp.is_none(), span.lo));
                self.index.located_site(
                    sm,
                    ctx.syms.as_str(sym),
                    span.lo,
                    hi,
                    PasteSiteKind::Text,
                    live,
                    Vec::new(),
                    Err(err),
                );
                continue;
            }
            if e.a7_closed {
                receipts.push((span.lo, entries));
            }
        }
        receipts
    }

    fn directive(&mut self, ctx: &Context<'_>, sm: &SourceManager, hash: Loc, live: bool) {
        let (Some((file, off)), Some((base, _))) = (sm.offset_of(hash), sm.entry_bounds(hash))
        else {
            return;
        };
        let Some(len) = sm.file_len(file) else { return };
        let mut lex = Lexer::new_in_range(sm, ctx.syms, file, off..len, base, ctx.opts);
        lex.set_in_directive(true);
        lex.next();
        let directive = lex.next();
        let TokKind::Identifier(kw) = directive.kind else { return };
        // Explicit tests of the macro name itself do not rescan that
        // operand. The same is true of the name in a definition.
        if matches!(
            ctx.syms.as_str(kw),
            "ifdef" | "ifndef" | "elifdef" | "elifndef" | "undef" | "define"
        ) {
            return;
        }
        let mut defined_operand = false;
        loop {
            let t = lex.next();
            if defined_operand {
                if t.kind == TokKind::Punct(Punct::LParen) {
                    continue;
                }
                defined_operand = false;
                if matches!(t.kind, TokKind::Identifier(_)) {
                    continue;
                }
            }
            match t.kind {
                TokKind::Eod | TokKind::Eof => break,
                TokKind::Identifier(s)
                    if ctx.syms.as_str(s) == "defined"
                        && matches!(ctx.syms.as_str(kw), "if" | "elif") =>
                {
                    defined_operand = true;
                }
                TokKind::Identifier(s) => {
                    if let Some(groups) = self.chain_groups.get(&s).cloned() {
                        for (root, via, _) in groups {
                            self.index.located_site(
                                sm,
                                ctx.syms.as_str(root),
                                t.span.lo,
                                t.span.hi,
                                PasteSiteKind::Directive,
                                live,
                                via,
                                Err(PasteUnclosed::IrregularSite),
                            );
                        }
                    } else if self.index.closures.contains_key(ctx.syms.as_str(s)) {
                        self.index.located_site(
                            sm,
                            ctx.syms.as_str(s),
                            t.span.lo,
                            t.span.hi,
                            PasteSiteKind::Directive,
                            live,
                            Vec::new(),
                            Err(PasteUnclosed::IrregularSite),
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn event_atoms(sm: &SourceManager, syms: &Interner, events: &[ScanEvent]) -> Vec<Atom> {
    events
        .iter()
        .map(|e| match *e {
            ScanEvent::Ident { span, sym } => {
                Atom::Ident(sym, sm.span_text(span).is_some_and(|s| !s.contains('\\')))
            }
            ScanEvent::PpNumber(span) => sm
                .span_text(span)
                .filter(|s| !s.contains('\\'))
                .map_or(Atom::Other, |s| Atom::Number(syms.intern(s))),
            ScanEvent::Punct { punct, .. } => Atom::Punct(punct),
            _ => Atom::Other,
        })
        .collect()
}

impl Index {
    fn site(&mut self, name: &str, site: PasteSite) {
        let Some(summary) = self.closures.get_mut(name) else { return };
        match &site.outcome {
            Ok(p) => {
                if let Some(entries) = summary.products.as_mut() {
                    add_entries(entries, p);
                }
            }
            Err(_) => summary.products = None,
        }
        summary.sites.push(site);
    }

    #[allow(clippy::too_many_arguments)]
    fn located_site(
        &mut self,
        sm: &SourceManager,
        name: &str,
        lo: Loc,
        hi: Loc,
        kind: PasteSiteKind,
        live: bool,
        via: Vec<String>,
        outcome: Result<Vec<PasteProduct>, PasteUnclosed>,
    ) {
        let Some((file, start)) = sm.offset_of(lo) else { return };
        let end = sm.offset_of(hi).map_or(start, |(_, x)| x);
        self.site(
            name,
            PasteSite {
                file: sm.file_name(file).to_owned(),
                byte_range: (start, end),
                kind,
                live,
                via,
                outcome,
            },
        );
    }

    fn propagate(&mut self, instances: &FxHashMap<Loc, InstanceScan>) {
        if self.receipts.is_empty() {
            return;
        }
        let mut bases: Vec<_> = instances.keys().copied().collect();
        bases.sort_unstable_by(|a, b| b.cmp(a));
        for base in bases {
            for child in &instances[&base].entered_children {
                if let Some(events) = self.receipts.get(&child.child_base) {
                    let entries = events.iter().flat_map(|(_, s)| s.iter().cloned()).collect();
                    self.receipts.entry(base).or_default().push((child.hash, entries));
                }
            }
            if let Some(events) = self.receipts.get_mut(&base) {
                events.sort_by_key(|x| x.0);
            }
        }
    }

    pub(super) fn record(
        &self,
        base: Loc,
        lo: Loc,
        hi: Loc,
        options: &PlacementOptions,
        evidence: &mut Step7Evidence,
    ) -> Result<(), (PlacementReason, HazardCause)> {
        if let Some(events) = self.receipts.get(&base) {
            let first = events.partition_point(|x| x.0 < lo);
            for (_, entries) in events[first..].iter().take_while(|x| x.0 < hi) {
                if !admits(&options.a7, entries) {
                    return Err((PlacementReason::UnknownText, HazardCause::UserPaste));
                }
                evidence.assumptions.insert(PlacementAssumptions::A7_PASTE_PRODUCTS);
                if !entries.is_empty() {
                    evidence
                        .assumed_paste_products
                        .merge(&AssumedPasteProducts::Known(entries.clone()));
                }
            }
        }
        Ok(())
    }

    /// H4 relies on the boundary summaries of every entered instance
    /// of the guard-skipped file, just like the assumption-bit union.
    pub(super) fn record_file(
        &self,
        sm: &SourceManager,
        file: super::FileId,
        options: &PlacementOptions,
        evidence: &mut Step7Evidence,
    ) -> Result<(), (PlacementReason, HazardCause)> {
        for (&base, events) in &self.receipts {
            if sm.offset_of(base).is_some_and(|(f, _)| f == file)
                && let Some((at, _)) = events.last()
            {
                self.record(base, base, at.with_offset(1), options, evidence)?;
            }
        }
        Ok(())
    }

    pub(super) fn admit_command(
        &self,
        name: &str,
        policy: &A7PasteProductPolicy,
    ) -> Option<&Entries> {
        self.closures.get(name)?.products.as_ref().filter(|entries| admits(policy, entries))
    }
}

fn admits(policy: &A7PasteProductPolicy, entries: &Entries) -> bool {
    match policy {
        A7PasteProductPolicy::DiscoverAll => true,
        A7PasteProductPolicy::Allowlist(allowed) => {
            entries.iter().all(|e| allowed.contains(&e.name))
        }
        A7PasteProductPolicy::Off => false,
    }
}

pub(super) fn enabled<'a>(
    ast: &'a Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    options: &PlacementOptions,
) -> Option<&'a Index> {
    if matches!(options.a7, A7PasteProductPolicy::Off) { None } else { query(ast, sm, pp) }
}

/// Return the direct and forwarded paste sites and assumed names for this
/// command. Missing or incomplete Full records never return a closed set.
#[must_use]
pub fn paste_closure(ast: &Ast, sm: &SourceManager, pp: &PpRecord, name: &str) -> PasteClosure {
    if pp.scope() != PpRecordScope::Full || !macro_neutrality_record_complete(pp) {
        return PasteClosure::default();
    }
    query(ast, sm, pp).and_then(|q| q.closures.get(name).cloned()).unwrap_or_default()
}

/// Check each spelling against the command's complete read-text inventory.
/// Results are returned in input order, including repeated names.
#[must_use]
pub fn macro_name_status(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    names: &[&str],
    options: &PlacementOptions,
) -> Vec<MacroNameStatusEvidence> {
    let plain = |verdict| MacroNameStatusEvidence {
        verdict,
        assumptions: PlacementAssumptions::NONE,
        assumed_observed_arms: AssumedObservedArms::None,
    };
    let index = (pp.scope() == PpRecordScope::Full && macro_neutrality_record_complete(pp))
        .then(|| query(ast, sm, pp))
        .flatten();
    let Some(index) = index else {
        return vec![
            plain(MacroNameStatus::Unknown(UnknownNeutralityReason::IncompleteRecord));
            names.len()
        ];
    };
    let entered = collect_entered_files(pp);
    let absent = if index.taint {
        plain(MacroNameStatus::Unknown(UnknownNeutralityReason::DerivedTest))
    } else if has_live_never_entered_header(pp, &entered) {
        plain(MacroNameStatus::Unknown(UnknownNeutralityReason::NeverEnteredHeader))
    } else {
        match check_skipped_inclusions_for_neutrality(sm, pp, &entered, options) {
            Err(()) => plain(MacroNameStatus::Unknown(UnknownNeutralityReason::NeverEnteredHeader)),
            Ok(A6Deps::None) => plain(MacroNameStatus::Absent),
            Ok(deps) => MacroNameStatusEvidence {
                verdict: MacroNameStatus::Absent,
                assumptions: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                assumed_observed_arms: deps.to_public(),
            },
        }
    };
    names
        .iter()
        .map(|&name| {
            if builtin(name) {
                plain(MacroNameStatus::Present(presence(
                    sm,
                    MacroNamePresenceKind::Builtin,
                    Loc::INVALID,
                    true,
                )))
            } else if let Some(p) = index.names.get(name) {
                plain(MacroNameStatus::Present(p.clone()))
            } else {
                absent.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::NameEntry;
    use super::*;

    fn prod(name: &str) -> AssumedPasteName {
        AssumedPasteName { name: name.to_owned(), role: PasteNameRole::Product }
    }

    #[test]
    fn ascii_product_classifier_matches_the_unit_lexer() {
        let syms = Interner::new();
        for std in [kiln_lex::Std::Cxx11, kiln_lex::Std::Cxx20] {
            let opts = LexOptions::new(std);
            for spelling in [
                "GTEST_FATAL",
                "inline",
                "_X",
                "and",
                "x001",
                "0u",
                "1.a.5",
                ".4f",
                "3e",
                "1e-3",
                "a.5",
                "3'000",
            ] {
                assert_eq!(
                    lex_paste(&syms, opts, spelling),
                    super::super::lex_paste_fallback(&syms, opts, spelling.to_owned()),
                    "{spelling}"
                );
            }
        }
    }

    #[test]
    fn closure_checks_intermediate_tokens_in_both_orders() {
        let syms = Interner::new();
        let mk = syms.intern("MK");
        let x = syms.intern("x");
        let mut table = NameTable::new();
        table.entries.insert(
            mk,
            NameEntry {
                user_def: true,
                has_paste: true,
                any_func_like: true,
                ..NameEntry::default()
            },
        );
        let mut inputs = Inputs::default();
        let def = Definition {
            function: true,
            variadic: false,
            irregular: false,
            params: vec![x],
            body: vec![
                Atom::Number(syms.intern("1.")),
                PASTE,
                Atom::Ident(x, true),
                PASTE,
                Atom::Number(syms.intern(".5")),
            ],
        };
        let chains = direct_chains(mk, &def).unwrap();
        inputs.definitions.insert(mk, vec![def]);
        let opts = LexOptions::new(kiln_lex::Std::Cxx20);
        let ctx = Context { table: &table, inputs: &inputs, syms: &syms, opts };
        let site = [
            Atom::Punct(Punct::LParen),
            Atom::Ident(syms.intern("a"), true),
            Atom::Punct(Punct::RParen),
        ];
        // 1.a.5 is a preprocessing number but a.5 is two tokens.
        assert!(matches!(lex_paste(&syms, opts, "1.a.5"), Some(TokKind::PpNumber)));
        assert_eq!(
            ctx.eval_site(&FxHashMap::default(), mk, &chains, &site, &[]),
            Err(PasteUnclosed::ProductNotOneToken)
        );
    }

    #[test]
    fn nested_argument_does_not_bind_a_forwarded_parameter_as_a_literal() {
        let syms = Interner::new();
        let mk = syms.intern("LOG");
        let x = syms.intern("level");
        let arg = syms.intern("FATAL");
        let mut table = NameTable::new();
        table.entries.insert(
            mk,
            NameEntry {
                user_def: true,
                has_paste: true,
                any_func_like: true,
                ..NameEntry::default()
            },
        );
        let mut inputs = Inputs::default();
        let def = Definition {
            function: true,
            variadic: false,
            irregular: false,
            params: vec![x],
            body: vec![Atom::Ident(syms.intern("P_"), true), PASTE, Atom::Ident(x, true)],
        };
        let chains = direct_chains(mk, &def).unwrap();
        inputs.definitions.insert(mk, vec![def]);
        let opts = LexOptions::new(kiln_lex::Std::Cxx20);
        let ctx = Context { table: &table, inputs: &inputs, syms: &syms, opts };
        let site = [Atom::Punct(Punct::LParen), Atom::Ident(arg, true), Atom::Punct(Punct::RParen)];
        let names = FxHashMap::default();
        assert_eq!(
            ctx.eval_site(&names, mk, &chains, &site, &[arg]),
            Err(PasteUnclosed::ArgumentForwarded)
        );
        assert_eq!(
            ctx.eval_site(&names, mk, &chains, &site, &[]),
            Ok(vec![PasteProduct {
                spelling: "P_FATAL".to_owned(),
                class: PasteProductClass::Plain,
                forwarded: Vec::new(),
            }])
        );
    }

    #[test]
    fn static_closure_and_skipped_header_use_distinct_location_spaces() {
        let mut a7 = Proofs::default();
        let sm = SourceManager::new();
        let file = sm.add_virtual("test.cpp", "abc".to_owned()).unwrap();
        let base = sm.loc(file, 0);
        let at = sm.loc(file, 1);
        let hi = sm.loc(file, 2);
        a7.index.receipts.insert(base, vec![(at, Entries::from([prod("STATIC")]))]);
        a7.skipped.push((base, at, at, Entries::from([prod("FROM_HEADER")])));
        assert!(a7.use_site(true, at));
        let index = a7.finish(&FxHashMap::default());
        let mut ev = Step7Evidence::default();
        let opts = PlacementOptions::off().with_a7_allowlist(["FROM_HEADER"]);
        index.record(base, base, hi, &opts, &mut ev).unwrap();
        assert_eq!(
            ev.assumed_paste_products,
            AssumedPasteProducts::Known(Entries::from([prod("FROM_HEADER")]))
        );
    }
}
