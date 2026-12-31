//! Declaration identities for independently parsed translation units.

use kiln_ast::consts::{ConstValue, MemberKind, PtrBase, Scalar};
use kiln_ast::decl::{DeclFlags, DeclKind, ParamData, PayloadClass};
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{
    ArgListId, ListId, NnsId, RawId, StringLitId, TemplateNameId, TemplateParamListId, TypeId,
};
use kiln_ast::linkage::{LanguageLinkage, Linkage};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::reflect::Reflectee;
use kiln_ast::types::{ArgView, ExcSpec, Nns, TemplateName, TypeView};
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType};
use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::super::{
    TAG_AGGREGATE_EX, TAG_MEMBER_NULL, TAG_MEMBER_POINTER, TAG_POINTER, TAG_REFLECTION,
    carried_value, put_bytes, put_u32, put_value, put_var,
};
use super::{
    ARG_PACK, ARG_TEMPLATE, ARG_TYPE, ARG_VALUE, BASE_CONST, BASE_DECL, BASE_FUNCTION,
    BASE_PARAM_OBJECT, BASE_TEMPORARY, BASE_TYPE_INFO, ENT_MEMBER, ENT_PATTERN, ENT_SPEC, ENT_TU,
    REFL_ALIAS, REFL_ALIAS_SPEC, REFL_TYPE, TY_ARRAY, TY_ATOMIC, TY_BITINT, TY_BUILTIN, TY_COMPLEX,
    TY_ENUM, TY_FUNCTION, TY_INCOMPLETE_ARRAY, TY_LREF, TY_MEMBER_POINTER, TY_POINTER, TY_RECORD,
    TY_RREF, TY_VECTOR,
};

#[cfg(test)]
mod cycle_tests;
mod expressions;
mod movement;
mod qualifier;
mod target;
mod unit;
mod written;
pub use movement::{
    DeclIdentityMove, DeclIdentityMoveError, DestinationCollisionKind, MergedEntity,
};
pub use target::{IdentityTarget, NoIdentityTarget, decl_identity_target};

const ENT_IDENTITY: u8 = b'I';
const ENT_NAMESPACE: u8 = b'N';
const TY_DEPENDENT_ARRAY: u8 = 21;
const TY_PARAMETER: u8 = 14;
const TY_SPECIALIZATION: u8 = 15;
const TY_PACK_EXPANSION: u8 = 16;
const TY_DECLTYPE: u8 = 17;
const TY_DEPENDENT_NAME: u8 = 18;
const TY_DEPENDENT_TEMPLATE: u8 = 19;
const TY_PLACEHOLDER: u8 = 20;
const NNS_NAMESPACE: u8 = 1;
const NNS_ALIAS: u8 = 2;
const ARG_EXPRESSION: u8 = b'E';
const ARG_TEMPLATE_EXPANSION: u8 = b'X';
/// Linkage tag for a non-`static`, non-`[[clang::internal_linkage]]` `const`
/// variable at named-namespace or global scope whose internal linkage comes
/// solely from `[basic.link]/3.2`. Distinct from external C++ (`2`), C (`1`),
/// and no language linkage (`0`), matching Itanium ABI `L` discrimination.
const LINKAGE_INTERNAL_CONST_VAR: u8 = 3;
/// Internal linkage outside the cross-unit const exception, in unit keys only.
const LINKAGE_INTERNAL: u8 = 4;

/// Fail-closed output byte cap for cross-parse client identity keys (32 KiB).
/// Sized to ~2-4x the heaviest real-world template/libstdc++ identities
/// while preserving byte-exact output and failing closed on exponential DAGs.
const MAX_CLIENT_KEY_BYTES: usize = 1 << 15;
/// Fail-closed work-item cap for the iterative client identity encoder.
const MAX_CLIENT_WORK_STEPS: usize = 1 << 14;
/// Fail-closed peak work-queue cap for the iterative client identity encoder.
const MAX_CLIENT_WORK_QUEUE: usize = 1 << 11;

#[derive(Clone, Copy)]
struct MemoSpan {
    start: usize,
    len: usize,
    steps: usize,
}

/// Replace one semantic namespace-path prefix while encoding declaration
/// identities. Paths start in the global namespace, omit the leading
/// `::`, and include any inline namespace components.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamespaceRename<'a> {
    /// Original namespace components.
    pub from: &'a [&'a str],
    /// Replacement namespace components.
    pub to: &'a [&'a str],
}

/// Why [`decl_identity_key`] has no key for a declaration
/// ([`decl_identity_key_or_reason`], spec/ast.md §18.12.10, WP-5445). The
/// reason is the first one the encoder met. It can concern a declaration
/// the key needs rather than the declaration asked about: a member of a
/// local class is `Local`, a function taking a class of an unnamed
/// namespace by value is `UnnamedNamespace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum UnkeyableReason {
    /// A block-scope entity or a function parameter, or a member of a
    /// local class ([basic.scope.block]).
    Local,
    /// An internal-linkage declaration outside an unnamed namespace
    /// ([basic.link]/3): a `static` function, a non-`const` `static`
    /// variable, a variable template with internal linkage. Also a
    /// pointer, reference or reflection argument naming an internal
    /// object, including one in an unnamed namespace.
    InternalLinkage,
    /// A declaration of an unnamed namespace, or of a class or function
    /// declared in one ([namespace.unnamed]).
    UnnamedNamespace,
    /// A closure type without an ABI lambda number (Itanium §5.1.8): a
    /// lambda in a non-inline function body.
    UnnumberedLambda,
    /// An unnamed class or enumeration with no name for linkage
    /// ([dcl.typedef]/9, [dcl.enum]).
    UnnamedClass,
    /// A template parameter: a name of its template's scope, with no
    /// identity apart from its position.
    TemplateParameter,
    /// A splice specifier in a qualifier ([basic.splice]).
    Splice,
    /// The encoding passed the encoder's step, byte or work-queue budget.
    OverBudget,
    /// The declaration's namespace is under the rename's destination
    /// prefix in the parse the rule is applied to (spec/ast.md §18.12.9).
    RenameCollision,
    /// The rename has an empty path or component, or a component that
    /// contains `::`.
    InvalidRename,
    /// Another declaration kind, type, template argument, value or
    /// expression form the encoder does not key (spec/ast.md §18.12.9
    /// lists them), or a cyclic reference.
    Unsupported,
    /// Under a namespace map only: `ns::name` finds declarations the map
    /// does not place in one namespace, so it decides neither the mapped nor
    /// the original path for the qualifier (spec/ast.md §18.12.9, WP-6908).
    UndecidedQualifier {
        /// The namespace the qualifier names.
        ns: DeclId,
        /// The name looked up in it.
        name: DeclName,
    },
}

/// Active recursion node on the explicit work stack, guarding against cyclic
/// AST links without imposing an arbitrary nesting depth cap.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum ActiveNode {
    Decl(DeclId, Option<bool>),
    Type(TypeId),
    Args(ArgListId),
    Nns(NnsId),
    Expr(ExprId),
    Value(ConstValueId),
    Head(TemplateParamListId),
}

/// One deferred unit of work for the iterative identity encoder.
pub(super) enum Work {
    Byte(u8),
    U32(u32),
    U64(u64),
    Var(u64),
    Sym(Symbol),
    StringLit(StringLitId),
    Ent {
        d: DeclId,
        moved: Option<bool>,
    },
    Args(ArgListId),
    Ty(QualType),
    Value(ConstValueId),
    Expr(ExprId),
    OptExpr(Option<ExprId>),
    Nns(NnsId),
    /// The written qualifier of using-declaration or using-shadow `of`.
    UsingScope {
        nns: NnsId,
        of: DeclId,
    },
    Head(TemplateParamListId),
    TemplateName(TemplateNameId),
    WrittenName(DeclId),
    Shadow {
        d: DeclId,
        using: DeclId,
        moved: Option<bool>,
    },
    Function {
        pattern: DeclId,
        templated: bool,
        moved: Option<bool>,
    },
    FnSig {
        pattern: DeclId,
        templated: bool,
        overload_only: bool,
    },
    PtrBase(PtrBase),
    Reflectee(Reflectee),
    PopActive(ActiveNode),
    FinishMemoDecl {
        key: (DeclId, Option<bool>),
        start: usize,
        start_steps: usize,
        start_unmemo: u32,
    },
    FinishMemoType {
        key: QualType,
        start: usize,
        start_steps: usize,
        start_unmemo: u32,
    },
    PushInstAncestor(DeclId),
    PopInstAncestor,
    PopRequirement,
}

/// Iterative, cycle-safe, budgeted client encoder for cross-parse declaration
/// identities. Replay positions have no meaning across edits, so declaration
/// leaves carry semantic paths and overload signatures instead of source
/// locations.
pub(super) struct IdentityCx<'a> {
    pub(super) ast: &'a Ast,
    /// Accept identities whose uniqueness only holds within one translation unit.
    unit_scope: Option<&'a crate::outcome::Ordinals>,
    rename: Option<NamespaceRename<'a>>,
    movement: Option<&'a DeclIdentityMove<'a>>,
    /// The entity whose placement prevents a signature comparison.
    unknown_placement: Option<DeclId>,
    /// Local requires-expression binders, from outermost to innermost.
    pub(super) requirements: Vec<ListId>,
    pub(super) out: Vec<u8>,
    pub(super) work: Vec<Work>,
    active: FxHashSet<ActiveNode>,
    /// Exact previously emitted byte spans for completed context-independent
    /// declarations and types, copied verbatim (no format change) to avoid
    /// redundant DAG re-walks and fail closed immediately on budget overflow.
    memo_decl: FxHashMap<(DeclId, Option<bool>), MemoSpan>,
    memo_type: FxHashMap<QualType, MemoSpan>,
    /// Monotonic counter incremented when context-dependent features
    /// (`requires`-expression parameters or `DeclKind::BuiltinTemplate`) are
    /// encoded so enclosing frames skip memoization.
    pub(super) unmemoizable_hits: u32,
    /// Enclosing instantiated member declarations whose uninstantiated primary
    /// pattern is currently being encoded.
    inst_ancestors: Vec<DeclId>,
    /// Instantiated member declarations whose own substituted signature has
    /// been verified free of `DeclKind::BuiltinTemplate`.
    verified_inst_decls: FxHashSet<DeclId>,
    /// Disabled during substituted-signature verification probes so
    /// `DeclKind::BuiltinTemplate` is rejected unconditionally there.
    allow_inst_builtin: bool,
    /// The first reason a step failed for, when it has one.
    why: Option<UnkeyableReason>,
    pub(super) steps: usize,
    #[cfg(test)]
    pub(super) peak_work: usize,
    #[cfg(test)]
    pub(super) loop_iters: usize,
}

/// Encode the identity of a declaration for comparison across parses of
/// C++ source with the same language and target configuration.
///
/// Apply `rename` to every occurrence of the source namespace prefix,
/// including those in signatures and template arguments. The opposite
/// parse can omit the rule. The bytes are opaque and intended for
/// comparison with keys from the same compiler version.
///
/// Returns `None` when there is insufficient identity evidence, such as
/// for local declarations, unsupported type or expression forms, or an
/// unchanged namespace under the replacement prefix.
pub fn decl_identity_key(
    ast: &Ast,
    sm: &SourceManager,
    d: DeclId,
    rename: Option<NamespaceRename<'_>>,
) -> Option<Box<[u8]>> {
    decl_identity_key_or_reason(ast, sm, d, rename).ok()
}

/// [`decl_identity_key`], with the reason when there is no key: the same
/// bytes whenever that returns `Some`, and `Err` exactly when it returns
/// `None` (spec/ast.md §18.12.10, WP-5445).
pub fn decl_identity_key_or_reason(
    ast: &Ast,
    _sm: &SourceManager,
    d: DeclId,
    rename: Option<NamespaceRename<'_>>,
) -> Result<Box<[u8]>, UnkeyableReason> {
    encode(ast, d, checked_rename(rename)?, None)
}

fn valid_rename(r: NamespaceRename<'_>) -> bool {
    [r.from, r.to]
        .into_iter()
        .all(|path| !path.is_empty() && path.iter().all(|c| !c.is_empty() && !c.contains("::")))
}

fn encode<'a>(
    ast: &'a Ast,
    d: DeclId,
    rename: Option<NamespaceRename<'a>>,
    movement: Option<&'a DeclIdentityMove<'a>>,
) -> Result<Box<[u8]>, UnkeyableReason> {
    if d.index() as usize > ast.decls.len() {
        return Err(UnkeyableReason::Unsupported);
    }
    let mut cx = IdentityCx::new(ast, rename, movement);
    cx.work.push(Work::Ent { d, moved: None });
    if cx.run().is_none() {
        return Err(cx.why.unwrap_or(UnkeyableReason::Unsupported));
    }
    Ok(cx.out.into_boxed_slice())
}

pub(crate) use unit::{encode_args_mapped, encode_decl_mapped, encode_type_mapped};

/// `rename` when it changes something, or the refusal of an invalid one.
fn checked_rename(
    rename: Option<NamespaceRename<'_>>,
) -> Result<Option<NamespaceRename<'_>>, UnkeyableReason> {
    let rename = rename.filter(|r| r.from != r.to);
    if rename.is_some_and(|r| !valid_rename(r)) {
        return Err(UnkeyableReason::InvalidRename);
    }
    Ok(rename)
}

/// `None` when a part of the signature has no encoding. An error when its
/// placement cannot be decided.
fn encode_overload_signature<'a>(
    ast: &'a Ast,
    d: DeclId,
    movement: &'a DeclIdentityMove<'a>,
) -> Result<Option<Box<[u8]>>, DeclIdentityMoveError> {
    let mut cx = IdentityCx::new(ast, None, Some(movement));
    let d = ast.pattern_friend_declared(d).unwrap_or(d);
    let template = ast.template_info(d);
    let pattern = template.and_then(|t| t.pattern).unwrap_or(d);
    cx.out.push(u8::from(template.is_some()));
    let mark = cx.work.len();
    if let Some(t) = template {
        cx.work.push(Work::Head(t.params));
    }
    cx.work.push(Work::FnSig { pattern, templated: template.is_some(), overload_only: true });
    cx.reverse_from(mark);
    if cx.run().is_none() {
        return match (cx.unknown_placement, cx.why) {
            (Some(d), _) => Err(DeclIdentityMoveError::Unkeyable(d)),
            (None, Some(UnkeyableReason::UndecidedQualifier { ns, name })) => {
                Err(DeclIdentityMoveError::UndecidedQualifier { ns, name })
            }
            (None, _) => Ok(None),
        };
    }
    Ok(Some(cx.out.into_boxed_slice()))
}

/// The class template or partial specialization that defines the friend
/// `pattern`. Its parameters can be in the signature even when the friend
/// has no head of its own, so the key names it.
fn template_friend_owner(ast: &Ast, pattern: DeclId) -> Option<DeclId> {
    let definition = ast.definition(pattern).unwrap_or(pattern);
    ast.decls
        .function(definition)
        .filter(|f| f.body.is_some())
        .and_then(|_| ast.decls.lexical_ctx(definition))
        .filter(|&owner| {
            ast.semantic_parent(pattern) != Some(owner)
                && ast.decls.get(owner).kind().payload() == PayloadClass::Record
                && (ast.described_template(owner).is_some()
                    || ast.partial_spec_info(owner).is_some())
        })
}

/// A block-scope function or extern variable targets the innermost
/// namespace ([basic.link]/6, [dcl.meaning.general]). Keep lookup in its
/// original block while giving the entity its ABI owner.
fn identity_parent(ast: &Ast, d: DeclId) -> Option<DeclId> {
    kiln_abi::mangle::local_extern_ns(ast, d).or_else(|| ast.semantic_parent(d))
}

impl<'a> IdentityCx<'a> {
    pub(super) fn new(
        ast: &'a Ast,
        rename: Option<NamespaceRename<'a>>,
        movement: Option<&'a DeclIdentityMove<'a>>,
    ) -> Self {
        Self {
            ast,
            unit_scope: None,
            rename,
            movement,
            unknown_placement: None,
            requirements: Vec::new(),
            out: Vec::new(),
            work: Vec::with_capacity(32),
            active: FxHashSet::default(),
            memo_decl: FxHashMap::default(),
            memo_type: FxHashMap::default(),
            unmemoizable_hits: 0,
            inst_ancestors: Vec::new(),
            verified_inst_decls: FxHashSet::default(),
            allow_inst_builtin: true,
            why: None,
            steps: 0,
            #[cfg(test)]
            peak_work: 0,
            #[cfg(test)]
            loop_iters: 0,
        }
    }

    /// Fail with `why` unless an earlier step already gave a reason.
    #[cold]
    pub(super) fn fail<T>(&mut self, why: UnkeyableReason) -> Option<T> {
        self.why.get_or_insert(why);
        None
    }

    #[inline]
    pub(super) fn reverse_from(&mut self, mark: usize) {
        self.work[mark..].reverse();
    }

    pub(super) fn run(&mut self) -> Option<()> {
        while let Some(item) = self.work.pop() {
            #[cfg(test)]
            {
                self.loop_iters += 1;
                if self.work.len() > self.peak_work {
                    self.peak_work = self.work.len();
                }
            }
            match item {
                Work::FinishMemoDecl { key, start, start_steps, start_unmemo } => {
                    if self.unmemoizable_hits == start_unmemo {
                        let len = self.out.len() - start;
                        let sub_steps = self.steps.saturating_sub(start_steps);
                        self.memo_decl.insert(key, MemoSpan { start, len, steps: sub_steps });
                    }
                }
                Work::FinishMemoType { key, start, start_steps, start_unmemo } => {
                    if self.unmemoizable_hits == start_unmemo {
                        let len = self.out.len() - start;
                        let sub_steps = self.steps.saturating_sub(start_steps);
                        self.memo_type.insert(key, MemoSpan { start, len, steps: sub_steps });
                    }
                }
                other => {
                    self.steps = self.steps.saturating_add(1);
                    if self.steps > MAX_CLIENT_WORK_STEPS || self.out.len() > MAX_CLIENT_KEY_BYTES {
                        return self.fail(UnkeyableReason::OverBudget);
                    }
                    match other {
                        Work::Byte(b) => self.out.push(b),
                        Work::U32(v) => put_u32(&mut self.out, v),
                        Work::U64(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                        Work::Var(v) => put_var(&mut self.out, v),
                        Work::Sym(s) => self.identity_symbol(s)?,
                        Work::StringLit(id) => {
                            let (_, bytes) = self.ast.strings.get(id);
                            put_bytes(&mut self.out, bytes);
                        }
                        Work::Ent { d, moved } => self.step_ent(d, moved)?,
                        Work::Args(l) => self.step_args(l)?,
                        Work::Ty(q) => self.step_ty(q)?,
                        Work::Value(v) => self.step_value(v)?,
                        Work::Expr(e) => self.step_expr(e)?,
                        Work::OptExpr(e) => {
                            self.out.push(u8::from(e.is_some()));
                            if let Some(expr) = e {
                                self.work.push(Work::Expr(expr));
                            }
                        }
                        Work::Nns(nns) => self.step_nns(nns)?,
                        Work::UsingScope { nns, of } => self.step_using_scope(nns, of)?,
                        Work::Head(head) => self.step_head(head)?,
                        Work::TemplateName(name) => self.step_template_name(name)?,
                        Work::WrittenName(d) => self.step_written_name(d)?,
                        Work::Shadow { d, using, moved } => self.step_shadow(d, using, moved)?,
                        Work::Function { pattern, templated, moved } => {
                            self.step_function(pattern, templated, moved);
                        }
                        Work::FnSig { pattern, templated, overload_only } => {
                            self.step_function_signature(pattern, templated, overload_only)?;
                        }
                        Work::PtrBase(base) => self.step_ptr_base(base)?,
                        Work::Reflectee(r) => self.step_reflectee(r)?,
                        Work::PopActive(node) => {
                            self.active.remove(&node);
                        }
                        Work::PushInstAncestor(d) => {
                            self.inst_ancestors.push(d);
                        }
                        Work::PopInstAncestor => {
                            self.inst_ancestors.pop();
                        }
                        Work::PopRequirement => {
                            self.requirements.pop();
                        }
                        Work::FinishMemoDecl { .. } | Work::FinishMemoType { .. } => unreachable!(),
                    }
                    #[cfg(test)]
                    {
                        if self.work.len() > self.peak_work {
                            self.peak_work = self.work.len();
                        }
                    }
                    if self.out.len() > MAX_CLIENT_KEY_BYTES
                        || self.work.len() > MAX_CLIENT_WORK_QUEUE
                    {
                        return self.fail(UnkeyableReason::OverBudget);
                    }
                }
            }
        }
        if self.out.len() > MAX_CLIENT_KEY_BYTES {
            return self.fail(UnkeyableReason::OverBudget);
        }
        Some(())
    }

    /// Keep inherited placement, or resolve a new entity's placement when
    /// encoding a selective move. An absent selective rule carries no flag.
    #[allow(clippy::option_option, reason = "unknown placement vs. no selective move")]
    fn identity_placement(&mut self, d: DeclId, inherited: Option<bool>) -> Option<Option<bool>> {
        if inherited.is_some() {
            return Some(inherited);
        }
        let Some(movement) = self.movement else { return Some(None) };
        let moved = movement.is_moved(d);
        if moved.is_none() {
            self.unknown_placement = Some(d);
        }
        moved.map(Some)
    }

    #[inline]
    fn replay_memo(&mut self, span: MemoSpan) -> Option<()> {
        self.steps = self.steps.saturating_add(span.steps);
        if self.steps > MAX_CLIENT_WORK_STEPS
            || self.out.len().saturating_add(span.len) > MAX_CLIENT_KEY_BYTES
        {
            return self.fail(UnkeyableReason::OverBudget);
        }
        self.out.extend_from_within(span.start..span.start + span.len);
        Some(())
    }

    fn step_ent(&mut self, d: DeclId, moved: Option<bool>) -> Option<()> {
        let ast = self.ast;
        let is_shadow = ast.shadow_using(d).is_some();
        let canonical = if is_shadow { d } else { ast.entity_key(d) };
        let moved = self.identity_placement(canonical, moved)?;
        if !is_shadow && canonical == ast.tu {
            self.out.push(ENT_TU);
            return Some(());
        }
        let memo_key = (canonical, moved);
        if let Some(&span) = self.memo_decl.get(&memo_key) {
            return self.replay_memo(span);
        }
        let active_node = ActiveNode::Decl(canonical, moved);
        if !self.active.insert(active_node) {
            return None;
        }
        let start = self.out.len();
        let start_steps = self.steps;
        let start_unmemo = self.unmemoizable_hits;
        let mark = self.work.len();
        if let Some(ordinals) = self.unit_scope
            && let Some(local) = ordinals.get(ast, canonical)
        {
            // The owner remains work on this stack: a member's body can
            // itself contain a local class or a closure.
            let (owner, slot, ordinal) = match local {
                Ok(id) => id,
                Err(why) => return self.fail(why),
            };
            self.out.extend_from_slice(&[b'B', ast.decls.get(canonical).kind() as u8]);
            self.work.push(Work::Ent { d: owner, moved: None });
            self.work.push(Work::U32(slot));
            self.work.push(Work::U32(ordinal));
        } else if let Some((class, ordinal)) =
            self.unit_scope.and_then(|index| index.unnamed_member(ast, canonical))
        {
            self.out.extend_from_slice(&[b'R', ast.decls.get(canonical).kind() as u8]);
            self.work.push(Work::Ent { d: class, moved });
            self.work.push(Work::U32(ordinal));
        } else if self.unit_scope.is_some()
            && let Some(variable) = unit::first_variable(ast, canonical)
        {
            // A stay or a member-list move selects the variable. Resolve
            // its placement afresh, even when reached through a member.
            self.out.extend_from_slice(&[b'V', ast.decls.get(canonical).kind() as u8]);
            // A C-linkage variable's key omits its namespace. The type
            // still belongs to that namespace, placed with the variable.
            if ast.language_linkage(variable) == LanguageLinkage::C {
                let parent = ast.semantic_parent(variable)?;
                let placed = self.identity_placement(variable, None)?;
                self.work.push(Work::Ent { d: parent, moved: placed });
            }
            self.work.push(Work::Ent { d: variable, moved: None });
        } else if is_shadow {
            self.push_identity_decl(canonical, moved)?;
        } else if let Some(lambda) = ast.closure_lambda(canonical) {
            self.push_identity_closure(canonical, lambda)?;
        } else if ast.partial_spec_info(canonical).is_some() {
            self.push_identity_partial(canonical, moved)?;
        } else if let Some((_, s)) = ast.spec_info(canonical) {
            let (template, args) = (s.template, s.args);
            self.out.push(ENT_SPEC);
            self.out.push(ast.decls.get(canonical).kind() as u8);
            self.work.push(Work::Ent { d: template, moved });
            self.work.push(Work::Args(ast.types.canonical_args(args)));
        } else {
            let inst = ast
                .member_spec_info(canonical)
                .map(|(_, m)| (ENT_MEMBER, m.instantiated_from))
                .or_else(|| {
                    ast.templates.instantiated_from_map(canonical).map(|p| (ENT_PATTERN, p))
                });
            if let Some((tag, pattern)) = inst {
                self.push_identity_inst_decl(canonical, pattern, tag, moved)?;
            } else {
                self.push_identity_decl(canonical, moved)?;
            }
        }
        self.work.push(Work::PopActive(active_node));
        self.work.push(Work::FinishMemoDecl { key: memo_key, start, start_steps, start_unmemo });
        self.reverse_from(mark);
        Some(())
    }

    fn push_identity_decl(&mut self, d: DeclId, moved: Option<bool>) -> Option<()> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let kind = node.kind();
        if kind == DeclKind::Namespace {
            return self.write_identity_namespace(d, moved);
        }
        if matches!(
            kind,
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) {
            return self.fail(UnkeyableReason::TemplateParameter);
        }
        // A pattern friend can anchor a later namespace declaration.
        // Use the ordinary declaration's signature, parameter depths
        // and linkage when that chain exists.
        let signature_decl = ast.pattern_friend_declared(d).unwrap_or(d);
        let template = ast.template_info(signature_decl);
        let pattern = template.and_then(|t| t.pattern).unwrap_or(signature_decl);
        let function = ast.decls.get(pattern).kind().is_function();
        let Some((linkage, linkage_tag)) =
            identity_decl_linkage(ast, kind, d, pattern, self.unit_scope.is_some())
        else {
            return self.fail(if ast.in_anonymous_namespace(ast.first(d)) {
                UnkeyableReason::UnnamedNamespace
            } else {
                UnkeyableReason::InternalLinkage
            });
        };
        let parent = identity_parent(ast, d)?;
        let parent_kind = ast.decls.get(parent).kind();
        if !(matches!(
            parent_kind,
            DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::Enum
        ) || parent_kind.payload() == PayloadClass::Record)
        {
            return self.fail(UnkeyableReason::Local);
        }

        if kind == DeclKind::BuiltinTemplate {
            self.unmemoizable_hits = self.unmemoizable_hits.saturating_add(1);
            let &inst = self.inst_ancestors.first()?;
            if !self.allow_inst_builtin || !self.inst_signature_free_of_builtin_template(inst) {
                return None;
            }
        }

        let shadow = ast.shadow_using(d);
        if !function
            && shadow.is_none()
            && template.is_none()
            && !matches!(
                kind,
                DeclKind::CXXRecord
                    | DeclKind::Enum
                    | DeclKind::EnumConstant
                    | DeclKind::Field
                    | DeclKind::Var
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::NamespaceAlias
                    | DeclKind::Using
                    | DeclKind::BuiltinTemplate
            )
        {
            return None;
        }

        self.out.extend_from_slice(&[ENT_IDENTITY, kind as u8, linkage_tag]);
        put_bytes(&mut self.out, ast.module_attachment(pattern).unwrap_or("").as_bytes());
        if linkage != LanguageLinkage::C {
            self.work.push(Work::Ent { d: parent, moved });
        }
        self.work.push(Work::WrittenName(d));

        if let Some(using) = shadow {
            self.work.push(Work::Shadow { d, using, moved });
            return Some(());
        }
        if kind == DeclKind::Using {
            self.work.push(Work::UsingScope { nns: ast.using_qualifier(d)?, of: d });
            return Some(());
        }
        if linkage == LanguageLinkage::C {
            return Some(());
        }
        let head =
            template.or_else(|| ast.described_template(pattern).and_then(|t| ast.template_info(t)));
        self.work.push(Work::Byte(u8::from(head.is_some())));
        if let Some(template) = head {
            self.work.push(Work::Head(template.params));
        }
        if function {
            self.work.push(Work::Function { pattern, templated: head.is_some(), moved });
        }
        Some(())
    }

    fn step_function(&mut self, pattern: DeclId, templated: bool, moved: Option<bool>) {
        let ast = self.ast;
        let friend_owner = template_friend_owner(ast, pattern);
        self.out.push(u8::from(friend_owner.is_some()));
        let mark = self.work.len();
        if let Some(owner) = friend_owner {
            self.work.push(Work::Ent { d: owner, moved });
        }
        self.work.push(Work::FnSig { pattern, templated, overload_only: false });
        self.reverse_from(mark);
    }

    fn step_function_signature(
        &mut self,
        pattern: DeclId,
        templated: bool,
        overload_only: bool,
    ) -> Option<()> {
        let ast = self.ast;
        let declaration = ast.decls.get(pattern);
        let function = ast.decls.function(pattern)?;
        let types = &ast.types;
        let ty = types.canonical(declaration.ty()?);
        let TypeView::Function(proto) = types.view(ty.ty()) else { return None };
        let info = proto.info();
        if overload_only {
            // Destination checks concern namespace-level functions.
            // Exception specifications and ABI details cannot overload them.
            self.out.push(u8::from(info.variadic()));
        } else {
            if info.param_abis() != 0 {
                return None;
            }
            self.out.extend_from_slice(&info.bits().to_le_bytes());
            self.out.push(u8::from(function.spec.has_explicit_object()));
        }
        let mark = self.work.len();
        if templated || declaration.kind() == DeclKind::CXXConversion {
            self.work.push(Work::Ty(proto.ret()));
        }
        let params = types.params(&proto);
        self.work.push(Work::U32(u32::try_from(params.len()).ok()?));
        for &param in params {
            self.work.push(Work::Ty(param));
        }
        self.work.push(Work::OptExpr(ast.templates.trailing_requires.get(pattern).copied()));
        self.reverse_from(mark);
        Some(())
    }

    fn step_shadow(&mut self, d: DeclId, using: DeclId, moved: Option<bool>) -> Option<()> {
        let ast = self.ast;
        let target = ast.strip_shadow(d);
        let using_kind = ast.decls.get(using).kind();
        let parent = ast.semantic_parent(using)?;
        if target == d {
            return None;
        }
        self.out.push(using_kind as u8);
        let mark = self.work.len();
        self.work.push(Work::Ent { d: parent, moved });
        match using_kind {
            DeclKind::Using => {
                self.work.push(Work::UsingScope { nns: ast.using_qualifier(using)?, of: d });
            }
            DeclKind::UsingEnum => {}
            _ => return None,
        }
        self.work.push(Work::Ent { d: target, moved: None });
        let named = ast.shadow_named(d);
        self.work.push(Work::Byte(u8::from(named.is_some())));
        if let Some(named) = named {
            self.work.push(Work::Ent { d: named, moved: None });
        }
        self.reverse_from(mark);
        Some(())
    }

    fn step_using_scope(&mut self, nns: NnsId, of: DeclId) -> Option<()> {
        let ast = self.ast;
        // Keep lookup through alias and non-enclosing namespace
        // components. An ordinary namespace ancestor is already in
        // the terminal component's semantic path.
        let mut extra = Vec::new();
        let mut seen = FxHashSet::default();
        let mut inner = nns;
        let last = self.using_qualifier_part(nns, of)?;
        let mut outer = last;
        seen.insert(inner);
        while let Some(prefix) = ast.types.nns_prefix(inner) {
            if !seen.insert(prefix) {
                return None;
            }
            let written = match ast.types.nns_view(prefix) {
                Nns::Global => false,
                Nns::Namespace { ns, .. } => self.identity_nns_parent(inner) != Some(ast.first(ns)),
                _ => true,
            };
            outer = self.outer_qualifier_part(prefix, inner, outer, written)?;
            if written {
                extra.push((prefix, outer));
            }
            inner = prefix;
        }
        let mark = self.work.len();
        self.push_qualifier_part(nns, last);
        self.work.push(Work::U32(u32::try_from(extra.len()).ok()?));
        for (part, moved) in extra.into_iter().rev() {
            self.push_qualifier_part(part, moved);
        }
        self.reverse_from(mark);
        Some(())
    }

    fn identity_nns_parent(&self, nns: NnsId) -> Option<DeclId> {
        let ast = self.ast;
        let decl = match ast.types.nns_view(nns) {
            Nns::Namespace { ns, .. } => ns,
            Nns::NamespaceAlias { alias, .. } => alias,
            Nns::Type { ty, .. } => ast.types.as_record(ty)?,
            _ => return None,
        };
        ast.semantic_parent(decl).map(|p| ast.first(p))
    }

    fn step_nns(&mut self, nns: NnsId) -> Option<()> {
        let active_node = ActiveNode::Nns(nns);
        if !self.active.insert(active_node) {
            return None;
        }
        let mark = self.work.len();
        match self.ast.types.nns_view(nns) {
            Nns::Global => self.out.push(0),
            Nns::Namespace { ns, .. } => {
                self.out.push(NNS_NAMESPACE);
                self.work.push(Work::Ent { d: ns, moved: None });
            }
            Nns::NamespaceAlias { alias, ns, .. } => {
                self.out.push(NNS_ALIAS);
                self.work.push(Work::Ent { d: alias, moved: None });
                self.work.push(Work::Ent { d: ns, moved: None });
            }
            Nns::Type { ty, .. } => {
                self.out.push(3);
                self.work.push(Work::Ty(ty));
            }
            Nns::Identifier { prefix, name } => {
                self.out.push(4);
                self.work.push(Work::Nns(prefix?));
                self.work.push(Work::Sym(name));
            }
            Nns::Splice(_) => {
                self.active.remove(&active_node);
                return self.fail(UnkeyableReason::Splice);
            }
        }
        self.work.push(Work::PopActive(active_node));
        self.reverse_from(mark);
        Some(())
    }

    // Numbering is per context and lambda signature. The number alone
    // conflates overloads, and the spelling location changes across edits.
    // Recurse through the semantic owner and parameter types so a namespace
    // move can project each of them independently.
    fn push_identity_closure(&mut self, d: DeclId, lambda: kiln_ast::ids::LambdaId) -> Option<()> {
        let ast = self.ast;
        let data = ast.exprs.lambdas.get(lambda);
        if data.mangling.number == 0 {
            return self.fail(UnkeyableReason::UnnumberedLambda);
        }
        let call = data.call_op?;
        let template = ast.described_template(call).and_then(|t| ast.template_info(t));
        if let Some(param) = data.mangling.context
            && ast.decls.get(param).kind() == DeclKind::ParmVar
        {
            // Numbering restarts in each default argument (Itanium §5.1.8).
            // Parameter names can change or be absent on a redeclaration.
            let owner = ast.decls.get(param).ctx()?;
            let params = ast.decls.function(owner)?.params;
            let slot = ast.lists.iter::<DeclId>(params).position(|p| p == param)?;
            self.out.push(b'A');
            self.work.push(Work::Ent { d: owner, moved: None });
            self.work.push(Work::U32(u32::try_from(slot).ok()?));
            self.work.push(Work::U32(data.mangling.number));
        } else {
            let owner = ast.closure_owner(d)?;
            // The numbering stream: the context declaration sema recorded,
            // else the closure's semantic context (spec/sema-lambda.md
            // §3.5). One owner can hold closures of several streams (a
            // return type and a body, an alias template's uses).
            let context = data.mangling.context;
            let stream = match context {
                // A function template specialization's signature is
                // numbered in its pattern, in substitution order. The owner's
                // own reason comes first (spec/ast.md §18.12.10, K3).
                Some(c)
                    if ast.decls.get(c).kind().is_function()
                        && ast.decls.get(c).ctx().and_then(|r| ast.closure_lambda(r)).is_none() =>
                {
                    let why = self.owner_reason(owner).unwrap_or(UnkeyableReason::Unsupported);
                    return self.fail(why);
                }
                Some(c) => c,
                None => {
                    let mut c = ast.decls.get(d).ctx()?;
                    while matches!(
                        ast.decls.get(c).kind(),
                        DeclKind::LinkageSpec | DeclKind::Export
                    ) {
                        c = ast.decls.get(c).ctx()?;
                    }
                    c
                }
            };
            let differs = ast.entity_key(stream) != ast.entity_key(owner);
            self.out.push(b'L');
            self.work.push(Work::Ent { d: owner, moved: None });
            self.work.push(Work::U32(data.mangling.number));
            self.work.push(Work::Byte(u8::from(context.is_some()) | (u8::from(differs) << 1)));
            if differs {
                self.work.push(Work::Ent { d: stream, moved: None });
                // Sema splits a namespace's stream by module attachment.
                if matches!(
                    ast.decls.get(stream).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                    let module = ast.module_attachment(d).unwrap_or("").as_bytes();
                    self.work.push(Work::U32(u32::try_from(module.len()).ok()?));
                    self.work.extend(module.iter().map(|&b| Work::Byte(b)));
                }
            }
        }
        self.work.push(Work::Byte(u8::from(template.is_some())));
        if let Some(t) = template {
            self.work.push(Work::Head(t.params));
            // Itanium §5.1.8 numbers by <lambda-sig>. Only written template
            // parameters appear in that signature, so the same canonical
            // head and ordinal can describe both [](auto) and []<class T>(T).
            // The head above already encodes the length of this sequence.
            let list = ast.templates.param_list(t.params);
            for param in ast.lists.iter::<DeclId>(list.params) {
                self.work.push(Work::Byte(u8::from(ast.decls.get(param).has(DeclFlags::IMPLICIT))));
            }
        }
        // A lambda's ABI signature omits the result type deduced from the body.
        self.work.push(Work::FnSig { pattern: call, templated: false, overload_only: false });
        Some(())
    }

    /// The reason `owner` has no key when encoded from here (with the
    /// declarations being encoded still active, so a cycle back to them
    /// fails as it would in place), or `None` when it has a key.
    fn owner_reason(&self, owner: DeclId) -> Option<UnkeyableReason> {
        let mut probe = IdentityCx::new(self.ast, self.rename, self.movement);
        probe.active.clone_from(&self.active);
        probe.requirements.clone_from(&self.requirements);
        probe.inst_ancestors.clone_from(&self.inst_ancestors);
        probe.unit_scope = self.unit_scope;
        probe.allow_inst_builtin = self.allow_inst_builtin;
        probe.work.push(Work::Ent { d: owner, moved: None });
        match probe.run() {
            Some(()) => None,
            None => Some(probe.why.unwrap_or(UnkeyableReason::Unsupported)),
        }
    }

    fn push_identity_inst_decl(
        &mut self,
        d: DeclId,
        pattern: DeclId,
        tag: u8,
        moved: Option<bool>,
    ) -> Option<()> {
        let ast = self.ast;
        // An instantiated block declaration names the namespace entity
        // with this substituted signature, independently of its pattern.
        if ast.is_block_scope_extern(d) {
            return self.push_identity_decl(d, moved);
        }
        let semantic = ast.semantic_parent(d)?;
        let kind = ast.decls.get(d).kind();
        let owner = if matches!(
            ast.decls.get(semantic).kind(),
            DeclKind::Namespace | DeclKind::TranslationUnit
        ) && matches!(kind, DeclKind::Function | DeclKind::FunctionTemplate)
        {
            // An instantiated namespace friend can also be declared
            // normally in its namespace. Use its instantiated signature
            // regardless of which declaration came first.
            if !self.identity_constrained_friend(pattern) {
                return self.push_identity_decl(d, moved);
            }
            // A constrained friend can instead be a distinct declaration
            // of each specialization, even with the same signature.
            let function = ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
            ast.decls
                .lexical_ctx(function)
                .filter(|&owner| ast.decls.get(owner).kind().payload() == PayloadClass::Record)?
        } else {
            semantic
        };
        self.out.push(tag);
        self.work.push(Work::Ent { d: owner, moved });
        self.work.push(Work::PushInstAncestor(d));
        self.work.push(Work::Ent { d: pattern, moved });
        self.work.push(Work::PopInstAncestor);
        Some(())
    }

    /// Verify that an instantiated member's own substituted signature (the
    /// signature emitted by the ABI mangler) does not reference any
    /// `DeclKind::BuiltinTemplate`. Only when the builtin template resolved
    /// away during enclosing-class instantiation (for example a member
    /// template whose return alias expanded through `std::index_sequence_for`
    /// of the enclosing class pack) may the uninstantiated pattern's
    /// `BuiltinTemplate` be admitted into the cross-parse key.
    fn inst_signature_free_of_builtin_template(&mut self, inst: DeclId) -> bool {
        if self.verified_inst_decls.contains(&inst) {
            return true;
        }
        let ast = self.ast;
        let signature_decl = ast.pattern_friend_declared(inst).unwrap_or(inst);
        let template = ast.template_info(signature_decl);
        let pattern = template.and_then(|t| t.pattern).unwrap_or(signature_decl);
        let pattern_kind = ast.decls.get(pattern).kind();
        let mut probe = IdentityCx::new(ast, None, None);
        probe.unit_scope = self.unit_scope;
        probe.allow_inst_builtin = false;
        let head =
            template.or_else(|| ast.described_template(pattern).and_then(|t| ast.template_info(t)));
        if let Some(t) = head {
            probe.work.push(Work::Head(t.params));
        }
        if pattern_kind.is_function() {
            probe.work.push(Work::FnSig {
                pattern,
                templated: head.is_some(),
                overload_only: false,
            });
        } else if matches!(
            pattern_kind,
            DeclKind::Var | DeclKind::Field | DeclKind::Typedef | DeclKind::TypeAlias
        ) {
            let Some(ty) = ast.decls.get(pattern).ty() else { return false };
            probe.work.push(Work::Ty(ty));
        } else if !matches!(
            pattern_kind,
            DeclKind::CXXRecord | DeclKind::Enum | DeclKind::EnumConstant
        ) {
            return false;
        }
        probe.reverse_from(0);
        if probe.run().is_some() {
            self.verified_inst_decls.insert(inst);
            true
        } else {
            false
        }
    }

    fn identity_constrained_friend(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let template = ast
            .template_info(d)
            .or_else(|| ast.described_template(d).and_then(|t| ast.template_info(t)));
        let function = template.and_then(|t| t.pattern).unwrap_or(d);
        ast.templates.trailing_requires.contains(function)
            || template.is_some_and(|template| {
                let head = ast.templates.param_list(template.params);
                head.requires.is_some()
                    || ast.lists.iter::<DeclId>(head.params).any(|param| {
                        ast.template_parm(param).is_none_or(|param| {
                            param.constraint.is_some() || param.params.is_some()
                        })
                    })
            })
    }

    fn push_identity_partial(&mut self, d: DeclId, moved: Option<bool>) -> Option<()> {
        let ast = self.ast;
        let (_, p) = ast.partial_spec_info(d)?;
        self.out.extend_from_slice(&[b'Q', ast.decls.get(d).kind() as u8]);
        self.work.push(Work::Ent { d: p.template, moved });
        self.work.push(Work::Head(p.params));
        self.work.push(Work::Args(p.canonical));
        Some(())
    }

    fn write_identity_namespace(&mut self, ns: DeclId, moved: Option<bool>) -> Option<()> {
        let ast = self.ast;
        let Some(path) = namespace_path_in(ast, ns, self.unit_scope.is_some()) else {
            return self.fail(
                if ast.is_anonymous_namespace(ns) || ast.in_anonymous_namespace(ns) {
                    UnkeyableReason::UnnamedNamespace
                } else {
                    UnkeyableReason::Unsupported
                },
            );
        };
        let (prefix, suffix) = match (self.rename, self.movement, moved) {
            (_, Some(movement), Some(true)) => {
                let rename = movement.rename;
                (rename.to, path.strip_prefix(rename.from)?)
            }
            (Some(r), _, _) if path.starts_with(r.from) => (r.to, &path[r.from.len()..]),
            (Some(r), _, _) if path.starts_with(r.to) => {
                return self.fail(UnkeyableReason::RenameCollision);
            }
            _ => (&[][..], path.as_slice()),
        };
        self.out.push(ENT_NAMESPACE);
        put_u32(&mut self.out, u32::try_from(prefix.len() + suffix.len()).ok()?);
        for component in prefix.iter().chain(suffix) {
            // No identifier or validated rename component has length zero.
            if self.unit_scope.is_some() && component.is_empty() {
                put_bytes(&mut self.out, b"");
            } else {
                self.identity_symbol_text(component)?;
            }
        }
        Some(())
    }

    fn identity_symbol_text(&mut self, text: &str) -> Option<()> {
        if text.is_empty() {
            return None;
        }
        put_bytes(&mut self.out, text.as_bytes());
        Some(())
    }

    pub(super) fn identity_symbol(&mut self, s: Symbol) -> Option<()> {
        self.identity_symbol_text(self.ast.symbols().as_str(s))
    }

    pub(super) fn identity_name(&mut self, name: DeclName) -> Option<()> {
        self.out.push(name.kind() as u8);
        match name.kind() {
            DeclNameKind::Identifier => self.identity_symbol(name.as_ident()?)?,
            DeclNameKind::LiteralOperator => self.identity_symbol(name.as_literal_operator()?)?,
            DeclNameKind::Operator => self.out.push(name.payload() as u8),
            // The owner identifies the class. The function type below
            // includes the target type for conversion functions.
            DeclNameKind::Constructor | DeclNameKind::Destructor | DeclNameKind::Conversion => {}
            DeclNameKind::DeductionGuide => return None,
        }
        Some(())
    }

    fn step_head(&mut self, head: TemplateParamListId) -> Option<()> {
        let active_node = ActiveNode::Head(head);
        if !self.active.insert(active_node) {
            return None;
        }
        let ast = self.ast;
        let list = ast.templates.param_list(head);
        let params = ast.lists.iter::<DeclId>(list.params);
        put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
        let mark = self.work.len();
        for param in params {
            let Some(p) = ast.template_parm(param) else {
                self.active.remove(&active_node);
                return None;
            };
            let n = ast.decls.get(param);
            self.work.push(Work::Byte(n.kind() as u8));
            self.work.push(Work::Byte(u8::from(p.pack)));
            match n.kind() {
                DeclKind::TemplateTypeParm => {}
                DeclKind::NonTypeTemplateParm => self.work.push(Work::Ty(n.ty()?)),
                DeclKind::TemplateTemplateParm => {
                    self.work.push(Work::Byte(p.ttp_kind as u8));
                    self.work.push(Work::Head(p.params?));
                }
                _ => {
                    self.active.remove(&active_node);
                    return None;
                }
            }
            self.work.push(Work::OptExpr(p.constraint));
        }
        self.work.push(Work::OptExpr(list.requires));
        self.work.push(Work::PopActive(active_node));
        self.reverse_from(mark);
        Some(())
    }

    pub(super) fn identity_parameter(&mut self, depth: u32, index: u32, pack: bool) {
        put_u32(&mut self.out, depth);
        put_u32(&mut self.out, index);
        self.out.push(u8::from(pack));
    }

    fn step_args(&mut self, l: ArgListId) -> Option<()> {
        let active_node = ActiveNode::Args(l);
        if !self.active.insert(active_node) {
            return None;
        }
        let ast = self.ast;
        let args = ast.types.args(l);
        put_u32(&mut self.out, u32::try_from(args.len()).ok()?);
        let mark = self.work.len();
        for a in args {
            match a.view() {
                ArgView::Type(q) => {
                    self.work.push(Work::Byte(ARG_TYPE));
                    self.work.push(Work::Ty(q));
                }
                ArgView::Value { ty, value } => {
                    self.work.push(Work::Byte(ARG_VALUE));
                    self.work.push(Work::Ty(ty));
                    self.work.push(Work::Value(value));
                }
                ArgView::Template(n) => {
                    self.work.push(Work::Byte(ARG_TEMPLATE));
                    self.work.push(Work::TemplateName(n));
                }
                ArgView::Pack(p) => {
                    self.work.push(Work::Byte(ARG_PACK));
                    self.work.push(Work::Args(p));
                }
                ArgView::Expr { expr, .. } => {
                    self.work.push(Work::Byte(ARG_EXPRESSION));
                    self.work.push(Work::Expr(expr));
                }
                ArgView::Profile(p) => {
                    let e = ast.types.profile_expr(p)?;
                    self.work.push(Work::Byte(ARG_EXPRESSION));
                    self.work.push(Work::Expr(e));
                }
                ArgView::TemplateExpansion { name, num_expansions } => {
                    self.work.push(Work::Byte(ARG_TEMPLATE_EXPANSION));
                    self.push_expansion_count(num_expansions);
                    self.work.push(Work::TemplateName(name));
                }
                ArgView::Null => {
                    self.active.remove(&active_node);
                    return None;
                }
            }
        }
        self.work.push(Work::PopActive(active_node));
        self.reverse_from(mark);
        Some(())
    }

    fn step_ty(&mut self, q: QualType) -> Option<()> {
        let ast = self.ast;
        let types = &ast.types;
        let c = types.canonical(q);
        let view = types.view(c.ty());
        match view {
            TypeView::Builtin(b) => {
                self.out.extend_from_slice(&[c.quals_bits(), TY_BUILTIN, b as u8]);
                return Some(());
            }
            TypeView::BitInt { signed, width, .. } => {
                self.out.extend_from_slice(&[c.quals_bits(), TY_BITINT, u8::from(signed)]);
                put_u32(&mut self.out, width);
                return Some(());
            }
            _ => {}
        }
        if let Some(&span) = self.memo_type.get(&c) {
            return self.replay_memo(span);
        }
        let active_node = ActiveNode::Type(c.ty());
        if !self.active.insert(active_node) {
            return None;
        }
        let start = self.out.len();
        let start_steps = self.steps;
        let start_unmemo = self.unmemoizable_hits;
        self.out.push(c.quals_bits());
        let mark = self.work.len();
        match view {
            TypeView::Builtin(_) | TypeView::BitInt { .. } => unreachable!(),
            TypeView::Pointer(p) => {
                self.out.push(TY_POINTER);
                self.work.push(Work::Ty(p));
            }
            TypeView::LValueRef(p) => {
                self.out.push(TY_LREF);
                self.work.push(Work::Ty(p));
            }
            TypeView::RValueRef(p) => {
                self.out.push(TY_RREF);
                self.work.push(Work::Ty(p));
            }
            TypeView::MemberPointer { pointee, class } => {
                self.out.push(TY_MEMBER_POINTER);
                self.work.push(Work::Ty(pointee));
                self.work.push(Work::Ty(QualType::unqual(class)));
            }
            TypeView::ConstantArray(a) => {
                self.out.push(TY_ARRAY);
                self.out.extend_from_slice(&a.size.to_le_bytes());
                self.work.push(Work::Ty(a.elem));
            }
            TypeView::IncompleteArray(e) => {
                self.out.push(TY_INCOMPLETE_ARRAY);
                self.work.push(Work::Ty(e));
            }
            TypeView::Function(p) => self.push_function_ty(p)?,
            TypeView::Record(r) => {
                self.out.push(TY_RECORD);
                self.work.push(Work::Ent { d: r, moved: None });
            }
            TypeView::Enum(e) => {
                self.out.push(TY_ENUM);
                self.work.push(Work::Ent { d: e, moved: None });
            }
            TypeView::Complex(e) => {
                self.out.push(TY_COMPLEX);
                self.work.push(Work::Ty(e));
            }
            TypeView::Atomic(e) => {
                self.out.push(TY_ATOMIC);
                self.work.push(Work::Ty(e));
            }
            TypeView::Vector { elem, count, kind, .. } => {
                self.out.push(TY_VECTOR);
                self.work.push(Work::Ty(elem));
                self.work.push(Work::U32(count));
                self.work.push(Work::Byte(kind as u8));
            }
            other => self.push_dependent_ty(other)?,
        }
        self.work.push(Work::PopActive(active_node));
        self.work.push(Work::FinishMemoType { key: c, start, start_steps, start_unmemo });
        self.reverse_from(mark);
        Some(())
    }

    fn push_function_ty(&mut self, p: kiln_ast::types::FuncProto) -> Option<()> {
        let types = &self.ast.types;
        let exc = match types.exc_spec(&p) {
            ExcSpec::None => 0,
            ExcSpec::Nothrow => 1,
            _ => return None,
        };
        if p.info().param_abis() != 0 {
            return None;
        }
        self.out.push(TY_FUNCTION);
        self.work.push(Work::Ty(p.ret()));
        let params = types.params(&p);
        self.work.push(Work::U32(u32::try_from(params.len()).ok()?));
        for &t in params {
            self.work.push(Work::Ty(t));
        }
        self.work.push(Work::U32(p.info().bits()));
        self.work.push(Work::Byte(exc));
        Some(())
    }

    fn push_dependent_ty(&mut self, ty: TypeView) -> Option<()> {
        let ast = self.ast;
        let types = &ast.types;
        match ty {
            TypeView::CanonTemplateTypeParm { depth, index, pack } => {
                self.out.push(TY_PARAMETER);
                self.identity_parameter(depth, index, pack);
            }
            TypeView::TemplateTypeParm(d) => {
                let p = ast.template_parm(d)?;
                self.out.push(TY_PARAMETER);
                self.identity_parameter(p.depth.into(), p.index.into(), p.pack);
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                self.out.push(TY_SPECIALIZATION);
                // In two parses of one unit the map cannot move the builtin.
                // Tag 2 follows the ordinary and parameter names (0 and 1)
                // in step_template_name. Keep the arguments in either case.
                if self.unit_scope.is_some()
                    && self.allow_inst_builtin
                    && let TemplateName::Template(d) =
                        types.template_name_view(types.canonical_template_name(name))
                    && ast.decls.get(d).kind() == DeclKind::BuiltinTemplate
                    && ast.decls.get(d).data() == crate::templ::builtins::MAKE_INTEGER_SEQ
                {
                    self.out.push(2);
                    put_u32(&mut self.out, ast.decls.get(d).data());
                } else {
                    self.work.push(Work::TemplateName(name));
                }
                self.work.push(Work::Args(types.canonical_args(args)));
            }
            TypeView::PackExpansion { pattern, num_expansions } => {
                self.out.push(TY_PACK_EXPANSION);
                self.write_expansion_count(num_expansions);
                self.work.push(Work::Ty(pattern));
            }
            TypeView::DependentSizedArray { elem, size } => {
                self.out.push(TY_DEPENDENT_ARRAY);
                self.work.push(Work::Ty(elem));
                let bound = match size {
                    kiln_ast::types::ExprOperand::Expr(e) => e,
                    kiln_ast::types::ExprOperand::Profile(p) => types.profile_expr(p)?,
                };
                self.work.push(Work::Expr(bound));
            }
            TypeView::DependentDecltype(p) => {
                self.out.push(TY_DECLTYPE);
                self.work.push(Work::Expr(types.profile_expr(p)?));
            }
            TypeView::DependentName { keyword, nns, name } => {
                self.out.extend_from_slice(&[TY_DEPENDENT_NAME, keyword as u8]);
                self.work.push(Work::Nns(nns));
                self.work.push(Work::Sym(name));
            }
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args } => {
                self.out.extend_from_slice(&[TY_DEPENDENT_TEMPLATE, keyword as u8]);
                self.work.push(Work::Nns(nns));
                self.work.push(Work::Sym(name));
                self.work.push(Work::Args(types.canonical_args(args)));
            }
            TypeView::Auto { keyword, deduced, concept, args, pack }
                if deduced.is_none() || deduced == Some(QualType::DEPENDENT) =>
            {
                // Before parsing a function template's body the leaf is
                // undeduced. The pattern later keeps the same placeholder
                // with a dependent result. Neither state supplies a type
                // deduced from the body as part of the template signature.
                self.out.extend_from_slice(&[TY_PLACEHOLDER, keyword as u8, u8::from(pack)]);
                self.out.push(u8::from(concept.is_some()));
                if let Some(concept) = concept {
                    self.work.push(Work::Ent { d: concept, moved: None });
                    if let Some(args) = args {
                        self.work.push(Work::Args(types.canonical_args(args)));
                    } else {
                        self.work.push(Work::U32(0));
                    }
                } else if args.is_some() {
                    return None;
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn step_template_name(&mut self, name: TemplateNameId) -> Option<()> {
        let types = &self.ast.types;
        match types.template_name_view(types.canonical_template_name(name)) {
            TemplateName::Template(d) => {
                self.out.push(0);
                self.work.push(Work::Ent { d, moved: None });
            }
            TemplateName::CanonTemplateTemplateParm { depth, index, pack }
            | TemplateName::TemplateTemplateParm { depth, index, pack, .. } => {
                self.out.push(1);
                self.identity_parameter(depth, index, pack);
            }
            _ => return None,
        }
        Some(())
    }

    fn write_expansion_count(&mut self, count: Option<u32>) {
        self.out.push(u8::from(count.is_some()));
        if let Some(count) = count {
            put_u32(&mut self.out, count);
        }
    }

    fn push_expansion_count(&mut self, count: Option<u32>) {
        self.work.push(Work::Byte(u8::from(count.is_some())));
        if let Some(count) = count {
            self.work.push(Work::U32(count));
        }
    }

    /// Tells the outcome digest which entities say what the symbol name of a
    /// value spells and its key does not: the class of an object, and of a
    /// converted pointer to member the classes whose layouts give the offset.
    fn note_value(&self, v: ConstValueId) {
        let Some(unit) = self.unit_scope else { return };
        let ast = self.ast;
        unit.depend_on_class(ast, ast.consts.ty(v));
        if let Some(Scalar::MemberPtr { member, path, .. }) = ast.consts.scalar(v)
            && !path.is_empty()
        {
            for d in ast.semantic_parent(member).into_iter().chain(path.iter().copied()) {
                unit.depend(ast, d);
            }
        }
    }

    fn step_value(&mut self, v: ConstValueId) -> Option<()> {
        let ast = self.ast;
        let store = &ast.consts;
        self.note_value(v);
        if let Ok(c) = carried_value(store, v) {
            put_value(&mut self.out, &c);
            return Some(());
        }
        let active_node = ActiveNode::Value(v);
        if !self.active.insert(active_node) {
            return None;
        }
        let mark = self.work.len();
        match store.get(v) {
            ConstValue::Scalar(Scalar::Null { kind, .. }) => {
                self.out.extend_from_slice(&[TAG_MEMBER_NULL, kind as u8]);
            }
            ConstValue::Scalar(Scalar::Pointer {
                base, offset, designated, past, unions, ..
            }) => {
                self.out.extend_from_slice(&[
                    TAG_POINTER,
                    u8::from(past)
                        | u8::from(designated.is_some()) << 1
                        | u8::from(!unions.is_none()) << 2,
                ]);
                self.work.push(Work::PtrBase(base));
                self.work.push(Work::Var(offset));
                if let Some(q) = designated {
                    self.work.push(Work::Ty(q));
                }
                if !unions.is_none() {
                    let path = store.union_path(unions);
                    self.work.push(Work::Var(path.len() as u64));
                    for &f in path {
                        self.work.push(Work::Ent { d: f, moved: None });
                    }
                }
            }
            ConstValue::Scalar(Scalar::MemberPtr { member, kind, derived, path, .. }) => {
                self.out.extend_from_slice(&[
                    TAG_MEMBER_POINTER,
                    u8::from(kind == MemberKind::Function) | u8::from(derived) << 1,
                ]);
                self.work.push(Work::Ent { d: member, moved: None });
                self.work.push(Work::Var(path.len() as u64));
                for &p in path {
                    self.work.push(Work::Ent { d: p, moved: None });
                }
            }
            ConstValue::Scalar(Scalar::Reflection { id, .. }) => {
                self.out.push(TAG_REFLECTION);
                self.work.push(Work::Reflectee(ast.reflections.get(id)));
            }
            ConstValue::Scalar(_) => return None,
            ConstValue::Aggregate(img) => {
                self.out.push(TAG_AGGREGATE_EX);
                put_bytes(&mut self.out, img.bytes);
                put_var(&mut self.out, img.padding.len() as u64);
                for r in img.padding {
                    put_var(&mut self.out, u64::from(r.start));
                    put_var(&mut self.out, u64::from(r.len));
                }
                self.work.push(Work::Var(img.relocs.len() as u64));
                for r in img.relocs {
                    self.work.push(Work::Var(u64::from(r.at)));
                    self.work.push(Work::Ty(store.ty(r.value)));
                    self.work.push(Work::Value(r.value));
                }
                self.work.push(Work::Var(img.unions.len() as u64));
                for u in img.unions {
                    self.work.push(Work::Var(u64::from(u.at)));
                    self.work.push(Work::Ent { d: u.field, moved: None });
                }
            }
        }
        self.work.push(Work::PopActive(active_node));
        self.reverse_from(mark);
        Some(())
    }

    // An address or reflection identifies the particular object, even when
    // its declaration alone has a cross-unit key under [basic.def.odr].
    fn push_argument_decl(&mut self, d: DeclId) -> Option<()> {
        if let Some(unit) = self.unit_scope {
            // The key names the declaration. Its row holds its type and value.
            unit.depend(self.ast, d);
        } else if self.ast.formal_linkage(d) == Linkage::Internal
            && self.ast.language_linkage(d) != LanguageLinkage::C
        {
            return self.fail(UnkeyableReason::InternalLinkage);
        }
        self.work.push(Work::Ent { d, moved: None });
        Some(())
    }

    fn step_ptr_base(&mut self, base: PtrBase) -> Option<()> {
        let ast = self.ast;
        let store = &ast.consts;
        let mark = self.work.len();
        // The type of the object decides whether the symbol name has a
        // conversion or a path to a subobject.
        if let Some(unit) = self.unit_scope {
            match base {
                PtrBase::Function(x) => unit.depend(ast, x),
                PtrBase::Temporary(t) => {
                    if let Some(ty) = ast.decls.get(t).ty() {
                        unit.depend_on_class(ast, ty);
                    }
                }
                // Handle declarations below after checking for a parameter
                // object. The key has the type of a constant and its value.
                PtrBase::Decl(_)
                | PtrBase::Const(_)
                | PtrBase::TypeInfo(_)
                | PtrBase::StringLit { .. }
                | PtrBase::Label { .. }
                | PtrBase::Absolute
                | PtrBase::LabelDiff { .. } => {}
            }
        }
        match base {
            PtrBase::Decl(x) => {
                if let Some(pv) = ast.templates.param_object_value(x) {
                    self.out.push(BASE_PARAM_OBJECT);
                    self.work.push(Work::Ty(store.ty(pv)));
                    self.work.push(Work::Value(pv));
                } else {
                    self.out.push(BASE_DECL);
                    self.push_argument_decl(x)?;
                }
            }
            PtrBase::Function(x) => {
                self.out.push(BASE_FUNCTION);
                self.work.push(Work::Ent { d: x, moved: None });
            }
            PtrBase::TypeInfo(q) => {
                self.out.push(BASE_TYPE_INFO);
                self.work.push(Work::Ty(q));
            }
            PtrBase::Const(c) => {
                self.out.push(BASE_CONST);
                self.work.push(Work::Ty(store.ty(c)));
                self.work.push(Work::Value(c));
            }
            PtrBase::Temporary(t) => {
                let l = *ast.decls.lifetime_extended(t)?;
                self.out.push(BASE_TEMPORARY);
                self.work.push(Work::Ent { d: l.extending, moved: None });
                self.work.push(Work::Var(u64::from(l.mangling_index)));
                self.work.push(Work::Ty(ast.decls.get(t).ty()?));
                if let Some(v) = l.value {
                    self.work.push(Work::Byte(1));
                    self.work.push(Work::Ty(store.ty(v)));
                    self.work.push(Work::Value(v));
                } else {
                    self.work.push(Work::Byte(0));
                }
            }
            // Replay-location or unsupported pointer bases have no edit-stable identity.
            PtrBase::StringLit { .. }
            | PtrBase::Label { .. }
            | PtrBase::Absolute
            | PtrBase::LabelDiff { .. } => return None,
        }
        self.reverse_from(mark);
        Some(())
    }

    fn step_reflectee(&mut self, r: Reflectee) -> Option<()> {
        let ast = self.ast;
        let store = &ast.consts;
        self.out.push(r.tag());
        let mark = self.work.len();
        match r {
            Reflectee::Null => {}
            Reflectee::Type(q) => match ast.types.view(q.ty()) {
                TypeView::Typedef { decl, .. } if q.quals_bits() == 0 => {
                    self.out.push(REFL_ALIAS);
                    self.work.push(Work::Ent { d: decl, moved: None });
                }
                TypeView::TemplateSpecialization {
                    name,
                    args,
                    underlying: Some(u),
                    alias: true,
                } if q.quals_bits() == 0 => {
                    let types = &ast.types;
                    let TemplateName::Template(x) = types.template_name_view(name) else {
                        return None;
                    };
                    if types.canonical_template_name(name) != name
                        || types.canonical_args(args) != args
                    {
                        return None;
                    }
                    self.out.push(REFL_ALIAS_SPEC);
                    self.work.push(Work::Ent { d: x, moved: None });
                    self.work.push(Work::Args(args));
                    self.work.push(Work::Ty(u));
                }
                TypeView::TemplateSpecialization { .. } => return None,
                _ => {
                    self.out.push(REFL_TYPE);
                    self.work.push(Work::Ty(q));
                }
            },
            Reflectee::Decl(x) if ast.formal_linkage(x) == Linkage::Internal => {
                self.push_argument_decl(x)?;
            }
            Reflectee::Decl(x) | Reflectee::Namespace(x) | Reflectee::NamespaceAlias(x) => {
                self.work.push(Work::Ent { d: x, moved: None });
            }
            Reflectee::Template(n) => {
                let TemplateName::Template(x) = ast.types.template_name_view(n) else {
                    return None;
                };
                self.work.push(Work::Ent { d: x, moved: None });
            }
            Reflectee::Value(c) | Reflectee::Object(c) => {
                self.work.push(Work::Ty(store.ty(c)));
                self.work.push(Work::Value(c));
            }
            Reflectee::BaseSpec(x, i) | Reflectee::FnParam(x, i) => {
                self.work.push(Work::Ent { d: x, moved: None });
                self.work.push(Work::Var(u64::from(i)));
            }
            Reflectee::DataMemberSpec(_) | Reflectee::Annotation(_) => return None,
        }
        self.reverse_from(mark);
        Some(())
    }

    fn identity_pack(&mut self, pack: DeclId) -> Option<()> {
        if let Some(p) = self.ast.template_parm(pack) {
            self.out.push(0);
            self.identity_parameter(p.depth.into(), p.index.into(), p.pack);
        } else {
            let p = self.ast.decls.param(pack)?;
            self.out.push(1);
            self.identity_parameter(
                p.scope_depth(),
                p.index.into(),
                p.flags & ParamData::PACK != 0,
            );
        }
        Some(())
    }

    fn step_expr(&mut self, expr: ExprId) -> Option<()> {
        let active_node = ActiveNode::Expr(expr);
        if !self.active.insert(active_node) {
            return None;
        }
        let ast = self.ast;
        let exprs = &ast.exprs;
        let n = exprs.get(expr);
        let kind = n.kind();
        let mark = self.work.len();
        if matches!(kind, ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr) {
            self.work.push(Work::Expr(ExprId::try_new(n.a())?));
            self.work.push(Work::PopActive(active_node));
            self.reverse_from(mark);
            return Some(());
        }
        if kind == ExprKind::SubstNonTypeTemplateParmExpr {
            // Like the canonical type of a substituted type parameter,
            // the argument's value survives, not its sugar.
            self.work.push(Work::Expr(exprs.subst_replacement(expr)));
            self.work.push(Work::PopActive(active_node));
            self.reverse_from(mark);
            return Some(());
        }
        self.out.extend_from_slice(&(kind as u16).to_le_bytes());
        match kind {
            ExprKind::ParenExpr => self.work.push(Work::Expr(exprs.operand(expr))),
            ExprKind::DeclRefExpr => self.push_decl_ref_expr(expr)?,
            ExprKind::DependentScopeDeclRefExpr => {
                let nns = ast.types.canonical_nns(NnsId::from_raw(n.a())?);
                let name = ast.dependent_scope_ref_name(expr).as_ident()?;
                let args = ast.templates.expr_targs.get(expr).copied();
                self.work.push(Work::Nns(nns));
                self.work.push(Work::Sym(name));
                self.work.push(Work::Byte(u8::from(args.is_some())));
                if let Some(args) = args {
                    self.work.push(Work::Args(ast.types.canonical_args(args)));
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                self.work.push(Work::Ent { d: DeclId::from_raw(n.a())?, moved: None });
                self.work
                    .push(Work::Args(ast.types.canonical_args(exprs.concept_spec_args(expr)?)));
            }
            ExprKind::IntegerLiteral => {
                self.work.push(Work::Ty(n.ty()));
                if n.has(ExprFlags::WIDE) {
                    self.work.push(Work::Byte(1));
                    self.work.push(Work::Value(exprs.literal_const(expr)?));
                } else {
                    self.work.push(Work::Byte(0));
                    self.work.push(Work::U64(exprs.int_value(expr)?));
                }
            }
            ExprKind::CXXBoolLiteralExpr => self.out.push(u8::from(exprs.bool_value(expr))),
            ExprKind::CharacterLiteral => {
                self.work.push(Work::Ty(n.ty()));
                self.work.push(Work::Byte(exprs.char_kind(expr) as u8));
                self.work.push(Work::U32(exprs.char_value(expr)));
            }
            ExprKind::UnaryOperator => {
                self.out.push(exprs.unary_op(expr) as u8);
                self.work.push(Work::Expr(exprs.operand(expr)));
            }
            ExprKind::BinaryOperator => {
                self.out.push(exprs.binary_op(expr) as u8);
                for operand in exprs.operands(expr) {
                    self.work.push(Work::Expr(operand));
                }
            }
            ExprKind::SizeOfPackExpr => self.identity_pack(DeclId::try_new(n.a())?)?,
            ExprKind::CXXNoexceptExpr => {
                self.work.push(Work::Expr(exprs.noexcept_operand(expr)));
            }
            ExprKind::ConditionalOperator => {
                self.work.push(Work::Expr(ExprId::try_new(n.a())?));
                for arm in exprs.cond_arms(expr) {
                    self.work.push(Work::Expr(arm));
                }
            }
            _ => self.push_written_expression(expr)?,
        }
        self.work.push(Work::PopActive(active_node));
        self.reverse_from(mark);
        Some(())
    }

    fn push_decl_ref_expr(&mut self, expr: ExprId) -> Option<()> {
        let ast = self.ast;
        let decl = ast.exprs.decl(expr);
        let node = ast.decls.get(decl);
        if let Some(p) = ast.template_parm(decl) {
            self.out.push(0);
            self.identity_parameter(p.depth.into(), p.index.into(), p.pack);
            self.work.push(Work::Ty(node.ty()?));
        } else if node.kind() == DeclKind::ParmVar {
            if !self.requirement_parameter(decl)? {
                let p = ast.decls.param(decl)?;
                self.out.push(2);
                self.identity_parameter(
                    p.scope_depth(),
                    p.index.into(),
                    p.flags & ParamData::PACK != 0,
                );
                self.work.push(Work::Ty(node.ty()?));
            }
        } else {
            self.out.push(1);
            self.work.push(Work::Ent { d: decl, moved: None });
        }
        Some(())
    }
}

/// Resolve language linkage and identity linkage tag for `d`, failing closed
/// on non-const or unnamed-namespace internal C++ declarations while admitting
/// named-namespace or global non-volatile `const` variables (`[basic.link]/3.1`,
/// `[basic.link]/3.2`, `[basic.def.odr]`).
fn identity_decl_linkage(
    ast: &Ast,
    kind: DeclKind,
    d: DeclId,
    pattern: DeclId,
    unit_scope: bool,
) -> Option<(LanguageLinkage, u8)> {
    // [basic.link]/3 excludes variable templates from the namespace
    // const rule. The Var pattern alone looks like an ordinary const
    // variable. Ask the template instead, preserving static and unnamed
    // namespace exclusions. The const pattern alone also lacks the
    // template's external C++ language linkage.
    let owner = if kind == DeclKind::VarTemplate {
        d
    } else if kind == DeclKind::Var {
        ast.described_template(d).unwrap_or(pattern)
    } else {
        pattern
    };
    let formal = ast.formal_linkage(owner);
    let linkage = if owner != pattern && formal == Linkage::External {
        LanguageLinkage::Cxx
    } else {
        ast.language_linkage(pattern)
    };
    if formal == Linkage::Internal && linkage != LanguageLinkage::C {
        if !is_named_namespace_const_var(ast, owner) {
            return unit_scope.then_some((linkage, LINKAGE_INTERNAL));
        }
        return Some((linkage, LINKAGE_INTERNAL_CONST_VAR));
    }
    let tag = match linkage {
        LanguageLinkage::None => 0,
        LanguageLinkage::C => 1,
        LanguageLinkage::Cxx => 2,
    };
    Some((linkage, tag))
}

/// Whether `q` (unwrapping arrays and aliases) is `const`-qualified and not
/// `volatile`-qualified (`[basic.link]/3.2`, `[basic.def.odr]`).
fn is_const_non_volatile(ast: &Ast, q: QualType) -> bool {
    let mut q = ast.types.canonical(q);
    let mut quals = ast.types.effective_quals(q);
    while let Some(e) = ast.types.element(q) {
        q = ast.types.canonical(e);
        quals |= ast.types.effective_quals(q);
    }
    quals.is_const() && !quals.is_volatile()
}

/// Whether `d` is an internal-linkage non-volatile `const` variable at
/// named-namespace or global scope (`constexpr`, `const`, `static constexpr`,
/// `static const`, or `[[clang::internal_linkage]] constexpr`/`const`;
/// `[basic.link]/3.1`, `[basic.link]/3.2`, `[basic.def.odr]`).
///
/// External templates may name such variables in `requires`-clauses and other
/// dependent signatures (`[temp.over.link]`), and Itanium ABI mangles all of
/// them identically (`L_Z...L<name>E`). Non-const or `volatile` internal
/// variables, internal functions/types/variable templates, and entities in
/// unnamed namespaces stay excluded.
fn is_named_namespace_const_var(ast: &Ast, d: DeclId) -> bool {
    let first = ast.first(d);
    let node = ast.decls.get(first);
    if node.kind() != DeclKind::Var || ast.described_template(first).is_some() {
        return false;
    }
    let Some(parent) = identity_parent(ast, first) else {
        return false;
    };
    if !matches!(ast.decls.get(parent).kind(), DeclKind::TranslationUnit | DeclKind::Namespace) {
        return false;
    }
    if ast.in_anonymous_namespace(first) {
        return false;
    }
    node.ty().is_some_and(|ty| is_const_non_volatile(ast, ty))
}

fn namespace_path(ast: &Ast, ns: DeclId) -> Option<Vec<&str>> {
    namespace_path_in(ast, ns, false)
}

fn namespace_path_in(ast: &Ast, mut ns: DeclId, unit_scope: bool) -> Option<Vec<&str>> {
    let mut path = Vec::new();
    let mut seen = FxHashSet::default();
    while ns != ast.tu {
        if !seen.insert(ns) {
            return None;
        }
        let n = ast.decls.get(ns);
        if n.kind() != DeclKind::Namespace {
            return None;
        }
        path.push(if unit_scope && ast.is_anonymous_namespace(ns) {
            ""
        } else {
            let name = ast.symbols().as_str(n.name().as_ident()?);
            if unit_scope && name.is_empty() {
                return None;
            }
            name
        });
        ns = ast.semantic_parent(ns)?;
    }
    path.reverse();
    Some(path)
}
