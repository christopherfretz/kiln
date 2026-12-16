//! Declaration identities for independently parsed translation units.

use kiln_ast::decl::{DeclFlags, DeclKind, ParamData, PayloadClass};
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{NnsId, RawId, TemplateNameId, TemplateParamListId};
use kiln_ast::linkage::{LanguageLinkage, Linkage};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::types::{ArgView, Nns, TemplateName, TypeView};
use kiln_ast::{Ast, DeclId, ExprId, QualType};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, SourceManager};

use super::{KeyCx, MAX_DEPTH, put_bytes, put_u32};

mod expressions;
mod movement;
mod written;
pub use movement::{DeclIdentityMove, DeclIdentityMoveError};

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
const ARG_EXPRESSION: u8 = b'E';
const ARG_TEMPLATE_EXPANSION: u8 = b'X';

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

/// The client variant of the BMI entity encoder. Replay positions have
/// no meaning across edits, so the declaration leaves need semantic
/// paths and overload signatures.
pub(super) struct IdentityMode<'a> {
    rename: Option<NamespaceRename<'a>>,
    movement: Option<&'a DeclIdentityMove<'a>>,
    /// The entity whose placement prevents a signature comparison.
    unknown_placement: Option<DeclId>,
    /// Local requires-expression binders, from outermost to innermost.
    requirements: Vec<kiln_ast::ids::ListId>,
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
    let rename = rename.filter(|r| r.from != r.to);
    if rename.is_some_and(|r| !valid_rename(r)) {
        return None;
    }
    encode(
        ast,
        sm,
        d,
        IdentityMode { rename, movement: None, unknown_placement: None, requirements: Vec::new() },
    )
}

fn valid_rename(r: NamespaceRename<'_>) -> bool {
    [r.from, r.to]
        .into_iter()
        .all(|path| !path.is_empty() && path.iter().all(|c| !c.is_empty() && !c.contains("::")))
}

fn encode<'a>(
    ast: &'a Ast,
    sm: &'a SourceManager,
    d: DeclId,
    mode: IdentityMode<'a>,
) -> Option<Box<[u8]>> {
    if d.index() as usize > ast.decls.len() {
        return None;
    }
    let mut cx = KeyCx::key(ast, sm, |_| None, Vec::new());
    cx.identity = Some(mode);
    cx.ent(d, 0)?;
    cx.room(0)?;
    Some(cx.out.into_boxed_slice())
}

fn encode_overload_signature<'a>(
    ast: &'a Ast,
    sm: &'a SourceManager,
    d: DeclId,
    mode: IdentityMode<'a>,
    unavailable: DeclIdentityMoveError,
) -> Result<Box<[u8]>, DeclIdentityMoveError> {
    let mut cx = KeyCx::key(ast, sm, |_| None, Vec::new());
    cx.identity = Some(mode);
    let d = ast.pattern_friend_declared(d).unwrap_or(d);
    let template = ast.template_info(d);
    let pattern = template.and_then(|t| t.pattern).unwrap_or(d);
    cx.out.push(u8::from(template.is_some()));
    let complete = (|| {
        if let Some(t) = template {
            cx.identity_head(t.params, 1)?;
        }
        cx.identity_function_signature(pattern, template.is_some(), 1, true)?;
        cx.room(0)
    })();
    complete.ok_or_else(|| {
        cx.identity
            .and_then(|mode| mode.unknown_placement)
            .map_or(unavailable, DeclIdentityMoveError::Unkeyable)
    })?;
    Ok(cx.out.into_boxed_slice())
}

/// A block-scope function or extern variable targets the innermost
/// namespace ([basic.link]/6, [dcl.meaning.general]). Keep lookup in its
/// original block while giving the entity its ABI owner.
fn identity_parent(ast: &Ast, d: DeclId) -> Option<DeclId> {
    kiln_abi::mangle::local_extern_ns(ast, d).or_else(|| ast.semantic_parent(d))
}

impl<F: FnMut(FileId) -> Option<u32>> KeyCx<'_, F> {
    /// Keep inherited placement, or resolve a new entity's placement when
    /// encoding a selective move. An absent selective rule carries no flag.
    #[allow(clippy::option_option, reason = "unknown placement vs. no selective move")]
    pub(super) fn identity_placement(
        &mut self,
        d: DeclId,
        inherited: Option<bool>,
    ) -> Option<Option<bool>> {
        if inherited.is_some() {
            return Some(inherited);
        }
        let Some(mode) = self.identity.as_mut() else { return Some(None) };
        let Some(movement) = mode.movement else { return Some(None) };
        let moved = movement.is_moved(d);
        if moved.is_none() {
            mode.unknown_placement = Some(d);
        }
        moved.map(Some)
    }

    pub(super) fn identity_decl(
        &mut self,
        d: DeclId,
        depth: u32,
        moved: Option<bool>,
    ) -> Option<()> {
        self.room(depth)?;
        let ast = self.ast;
        let node = ast.decls.get(d);
        let kind = node.kind();
        if kind == DeclKind::Namespace {
            return self.identity_namespace(d, moved);
        }
        // A pattern friend can anchor a later namespace declaration.
        // Use the ordinary declaration's signature, parameter depths
        // and linkage when that chain exists.
        let signature_decl = ast.pattern_friend_declared(d).unwrap_or(d);
        let template = ast.template_info(signature_decl);
        let pattern = template.and_then(|t| t.pattern).unwrap_or(signature_decl);
        let function = ast.decls.get(pattern).kind().is_function();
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
            return None;
        }
        let parent = identity_parent(ast, d)?;
        let parent_kind = ast.decls.get(parent).kind();
        if !(matches!(
            parent_kind,
            DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::Enum
        ) || parent_kind.payload() == PayloadClass::Record)
        {
            return None;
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
            )
        {
            return None;
        }

        self.out.extend_from_slice(&[
            ENT_IDENTITY,
            kind as u8,
            match linkage {
                LanguageLinkage::None => 0,
                LanguageLinkage::C => 1,
                LanguageLinkage::Cxx => 2,
            },
        ]);
        put_bytes(&mut self.out, ast.module_attachment(pattern).unwrap_or("").as_bytes());
        if linkage != LanguageLinkage::C {
            self.ent_placed(parent, depth + 1, moved)?;
        }
        self.written_name(d, depth + 1)?;

        if let Some(using) = shadow {
            return self.identity_shadow(d, using, depth + 1, moved);
        }

        if kind == DeclKind::Using {
            return self.identity_using_scope(ast.using_qualifier(d)?, depth + 1);
        }
        if linkage == LanguageLinkage::C {
            return Some(());
        }
        let head =
            template.or_else(|| ast.described_template(pattern).and_then(|t| ast.template_info(t)));
        self.out.push(u8::from(head.is_some()));
        if let Some(template) = head {
            self.identity_head(template.params, depth + 1)?;
        }
        if function {
            self.identity_function(pattern, head.is_some(), depth + 1, moved)?;
        }
        Some(())
    }

    fn identity_function(
        &mut self,
        pattern: DeclId,
        templated: bool,
        depth: u32,
        moved: Option<bool>,
    ) -> Option<()> {
        let ast = self.ast;
        let definition = ast.definition(pattern).unwrap_or(pattern);
        // A friend defined in a class template can have that class's
        // parameters in its signature even when it has no head of its own.
        let friend_owner = ast
            .decls
            .function(definition)
            .filter(|f| f.body.is_some())
            .and_then(|_| ast.decls.lexical_ctx(definition))
            .filter(|&owner| {
                ast.semantic_parent(pattern) != Some(owner)
                    && ast.decls.get(owner).kind().payload() == PayloadClass::Record
                    && (ast.described_template(owner).is_some()
                        || ast.partial_spec_info(owner).is_some())
            });
        self.out.push(u8::from(friend_owner.is_some()));
        if let Some(owner) = friend_owner {
            self.ent_placed(owner, depth, moved)?;
        }
        self.identity_function_signature(pattern, templated, depth, false)
    }

    fn identity_function_signature(
        &mut self,
        pattern: DeclId,
        templated: bool,
        depth: u32,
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
        if templated || declaration.kind() == DeclKind::CXXConversion {
            self.ty(proto.ret(), depth)?;
        }
        let params = types.params(&proto);
        put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
        for &param in params {
            self.ty(param, depth)?;
        }
        self.identity_optional_expr(ast.templates.trailing_requires.get(pattern).copied(), depth)
    }

    fn identity_shadow(
        &mut self,
        d: DeclId,
        using: DeclId,
        depth: u32,
        moved: Option<bool>,
    ) -> Option<()> {
        let ast = self.ast;
        let target = ast.strip_shadow(d);
        let using_kind = ast.decls.get(using).kind();
        self.out.push(using_kind as u8);
        self.ent_placed(ast.semantic_parent(using)?, depth, moved)?;
        match using_kind {
            DeclKind::Using => self.identity_using_scope(ast.using_qualifier(using)?, depth)?,
            DeclKind::UsingEnum => {}
            _ => return None,
        }
        if target == d {
            return None;
        }
        self.ent(target, depth)?;
        let named = ast.shadow_named(d);
        self.out.push(u8::from(named.is_some()));
        if let Some(named) = named {
            self.ent(named, depth)?;
        }
        Some(())
    }

    fn identity_using_scope(&mut self, nns: NnsId, depth: u32) -> Option<()> {
        let ast = self.ast;
        self.identity_nns(nns, depth)?;
        // Keep lookup through alias and non-enclosing namespace
        // components. An ordinary namespace ancestor is already in
        // the terminal component's semantic path.
        let mut extra = Vec::new();
        let mut inner = nns;
        for _ in 0..MAX_DEPTH {
            let Some(prefix) = ast.types.nns_prefix(inner) else { break };
            match ast.types.nns_view(prefix) {
                Nns::Global => {}
                Nns::Namespace { ns, .. }
                    if self.identity_nns_parent(inner) == Some(ast.first(ns)) => {}
                _ => extra.push(prefix),
            }
            inner = prefix;
        }
        if ast.types.nns_prefix(inner).is_some() {
            return None;
        }
        put_u32(&mut self.out, u32::try_from(extra.len()).ok()?);
        for part in extra.into_iter().rev() {
            self.identity_nns(part, depth + 1)?;
        }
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

    fn identity_nns(&mut self, nns: NnsId, depth: u32) -> Option<()> {
        self.room(depth)?;
        match self.ast.types.nns_view(nns) {
            Nns::Global => self.out.push(0),
            Nns::Namespace { ns, .. } => {
                self.out.push(1);
                self.ent(ns, depth + 1)?;
            }
            Nns::NamespaceAlias { alias, ns, .. } => {
                self.out.push(2);
                self.ent(alias, depth + 1)?;
                self.ent(ns, depth + 1)?;
            }
            Nns::Type { ty, .. } => {
                self.out.push(3);
                self.ty(ty, depth + 1)?;
            }
            Nns::Identifier { prefix, name } => {
                self.out.push(4);
                self.identity_nns(prefix?, depth + 1)?;
                self.identity_symbol(name)?;
            }
            Nns::Splice(_) => return None,
        }
        Some(())
    }

    // Numbering is per context and lambda signature. The number alone
    // conflates overloads, and the spelling location changes across edits.
    // Recurse through the semantic owner and parameter types so a namespace
    // move can project each of them independently.
    pub(super) fn identity_closure(
        &mut self,
        d: DeclId,
        lambda: kiln_ast::ids::LambdaId,
        depth: u32,
    ) -> Option<()> {
        self.room(depth)?;
        let ast = self.ast;
        let data = ast.exprs.lambdas.get(lambda);
        if data.mangling.number == 0 {
            return None;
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
            self.ent(owner, depth + 1)?;
            put_u32(&mut self.out, u32::try_from(slot).ok()?);
        } else {
            self.out.push(b'L');
            self.ent(ast.closure_owner(d)?, depth + 1)?;
        }
        put_u32(&mut self.out, data.mangling.number);
        self.out.push(u8::from(template.is_some()));
        if let Some(t) = template {
            self.identity_head(t.params, depth + 1)?;
            // Itanium §5.1.8 numbers by <lambda-sig>. Only written template
            // parameters appear in that signature, so the same canonical
            // head and ordinal can describe both [](auto) and []<class T>(T).
            // The head above already encodes the length of this sequence.
            let list = ast.templates.param_list(t.params);
            for param in ast.lists.iter::<DeclId>(list.params) {
                self.out.push(u8::from(ast.decls.get(param).has(DeclFlags::IMPLICIT)));
            }
        }
        // A lambda's ABI signature omits the result type deduced from the body.
        self.identity_function_signature(call, false, depth + 1, false)
    }

    pub(super) fn identity_inst_decl(
        &mut self,
        d: DeclId,
        pattern: DeclId,
        tag: u8,
        depth: u32,
        moved: Option<bool>,
    ) -> Option<()> {
        let ast = self.ast;
        // An instantiated block declaration names the namespace entity
        // with this substituted signature, independently of its pattern.
        if ast.is_block_scope_extern(d) {
            return self.identity_decl(d, depth, moved);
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
                return self.identity_decl(d, depth, moved);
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
        self.ent_placed(owner, depth, moved)?;
        self.ent_placed(pattern, depth, moved)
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

    pub(super) fn identity_partial(
        &mut self,
        d: DeclId,
        depth: u32,
        moved: Option<bool>,
    ) -> Option<()> {
        let ast = self.ast;
        let (_, p) = ast.partial_spec_info(d)?;
        self.out.extend_from_slice(&[b'Q', ast.decls.get(d).kind() as u8]);
        self.ent_placed(p.template, depth, moved)?;
        self.identity_head(p.params, depth)?;
        self.args(p.canonical, depth)
    }

    fn identity_namespace(&mut self, ns: DeclId, moved: Option<bool>) -> Option<()> {
        let path = namespace_path(self.ast, ns)?;
        let mode = self.identity.as_ref()?;
        let (prefix, suffix) = match (mode.rename, mode.movement, moved) {
            (_, Some(movement), Some(true)) => {
                let rename = movement.rename;
                (rename.to, path.strip_prefix(rename.from)?)
            }
            (Some(r), _, _) if path.starts_with(r.from) => (r.to, &path[r.from.len()..]),
            (Some(r), _, _) if path.starts_with(r.to) => return None,
            _ => (&[][..], path.as_slice()),
        };
        self.out.push(ENT_NAMESPACE);
        put_u32(&mut self.out, u32::try_from(prefix.len() + suffix.len()).ok()?);
        for component in prefix.iter().chain(suffix) {
            self.identity_symbol_text(component)?;
        }
        Some(())
    }

    fn identity_symbol_text(&mut self, text: &str) -> Option<()> {
        if text.is_empty() || text.len() > self.limit.saturating_sub(self.out.len()) {
            return None;
        }
        put_bytes(&mut self.out, text.as_bytes());
        Some(())
    }

    fn identity_symbol(&mut self, s: Symbol) -> Option<()> {
        self.identity_symbol_text(self.ast.symbols().as_str(s))
    }

    fn identity_name(&mut self, name: DeclName) -> Option<()> {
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

    fn identity_head(&mut self, head: TemplateParamListId, depth: u32) -> Option<()> {
        self.room(depth)?;
        let ast = self.ast;
        let list = ast.templates.param_list(head);
        let params = ast.lists.iter::<DeclId>(list.params);
        put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
        for param in params {
            let p = ast.template_parm(param)?;
            let n = ast.decls.get(param);
            self.out.extend_from_slice(&[n.kind() as u8, u8::from(p.pack)]);
            match n.kind() {
                DeclKind::TemplateTypeParm => {}
                DeclKind::NonTypeTemplateParm => self.ty(n.ty()?, depth + 1)?,
                DeclKind::TemplateTemplateParm => {
                    self.out.push(p.ttp_kind as u8);
                    self.identity_head(p.params?, depth + 1)?;
                }
                _ => return None,
            }
            self.identity_optional_expr(p.constraint, depth + 1)?;
        }
        self.identity_optional_expr(list.requires, depth + 1)
    }

    fn identity_optional_expr(&mut self, expr: Option<ExprId>, depth: u32) -> Option<()> {
        self.out.push(u8::from(expr.is_some()));
        if let Some(expr) = expr {
            self.identity_expr(expr, depth)?;
        }
        Some(())
    }

    fn identity_parameter(&mut self, depth: u32, index: u32, pack: bool) {
        put_u32(&mut self.out, depth);
        put_u32(&mut self.out, index);
        self.out.push(u8::from(pack));
    }

    pub(super) fn identity_type(&mut self, ty: TypeView, depth: u32) -> Option<()> {
        let ast = self.ast;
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
                self.identity_template_name(name, depth)?;
                self.args(ast.types.canonical_args(args), depth)?;
            }
            TypeView::PackExpansion { pattern, num_expansions } => {
                self.out.push(TY_PACK_EXPANSION);
                self.identity_expansion_count(num_expansions);
                self.ty(pattern, depth)?;
            }
            TypeView::DependentSizedArray { elem, size } => {
                self.out.push(TY_DEPENDENT_ARRAY);
                self.ty(elem, depth)?;
                let bound = match size {
                    kiln_ast::types::ExprOperand::Expr(e) => e,
                    kiln_ast::types::ExprOperand::Profile(p) => ast.types.profile_expr(p)?,
                };
                self.identity_expr(bound, depth)?;
            }
            TypeView::DependentDecltype(p) => {
                self.out.push(TY_DECLTYPE);
                self.identity_expr(ast.types.profile_expr(p)?, depth)?;
            }
            TypeView::DependentName { keyword, nns, name } => {
                self.out.extend_from_slice(&[TY_DEPENDENT_NAME, keyword as u8]);
                self.identity_nns(nns, depth)?;
                self.identity_symbol(name)?;
            }
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args } => {
                self.out.extend_from_slice(&[TY_DEPENDENT_TEMPLATE, keyword as u8]);
                self.identity_nns(nns, depth)?;
                self.identity_symbol(name)?;
                self.args(ast.types.canonical_args(args), depth)?;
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
                    self.ent(concept, depth + 1)?;
                    if let Some(args) = args {
                        self.args(ast.types.canonical_args(args), depth + 1)?;
                    } else {
                        put_u32(&mut self.out, 0);
                    }
                } else if args.is_some() {
                    return None;
                }
            }
            _ => return None,
        }
        Some(())
    }

    pub(super) fn identity_template_name(
        &mut self,
        name: TemplateNameId,
        depth: u32,
    ) -> Option<()> {
        let types = &self.ast.types;
        match types.template_name_view(types.canonical_template_name(name)) {
            TemplateName::Template(d) => {
                self.out.push(0);
                self.ent(d, depth)?;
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

    fn identity_expansion_count(&mut self, count: Option<u32>) {
        self.out.push(u8::from(count.is_some()));
        if let Some(count) = count {
            put_u32(&mut self.out, count);
        }
    }

    pub(super) fn identity_arg(&mut self, arg: ArgView, depth: u32) -> Option<()> {
        let e = match arg {
            ArgView::Expr { expr, .. } => expr,
            ArgView::Profile(p) => self.ast.types.profile_expr(p)?,
            ArgView::TemplateExpansion { name, num_expansions } => {
                self.out.push(ARG_TEMPLATE_EXPANSION);
                self.identity_expansion_count(num_expansions);
                return self.identity_template_name(name, depth);
            }
            _ => return None,
        };
        self.out.push(ARG_EXPRESSION);
        self.identity_expr(e, depth)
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

    fn identity_expr(&mut self, expr: ExprId, depth: u32) -> Option<()> {
        self.room(depth)?;
        let ast = self.ast;
        let exprs = &ast.exprs;
        let n = exprs.get(expr);
        let kind = n.kind();
        if matches!(kind, ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr) {
            return self.identity_expr(ExprId::try_new(n.a())?, depth + 1);
        }
        if kind == ExprKind::SubstNonTypeTemplateParmExpr {
            // Like the canonical type of a substituted type parameter,
            // the argument's value survives, not its sugar.
            return self.identity_expr(exprs.subst_replacement(expr), depth + 1);
        }
        self.out.extend_from_slice(&(kind as u16).to_le_bytes());
        match kind {
            ExprKind::ParenExpr => self.identity_expr(exprs.operand(expr), depth + 1)?,
            ExprKind::DeclRefExpr => {
                let decl = exprs.decl(expr);
                let node = ast.decls.get(decl);
                if let Some(p) = ast.template_parm(decl) {
                    self.out.push(0);
                    self.identity_parameter(p.depth.into(), p.index.into(), p.pack);
                    self.ty(node.ty()?, depth + 1)?;
                } else if node.kind() == DeclKind::ParmVar {
                    if self.requirement_parameter(decl)? {
                        return Some(());
                    }
                    let p = ast.decls.param(decl)?;
                    self.out.push(2);
                    self.identity_parameter(
                        p.scope_depth(),
                        p.index.into(),
                        p.flags & ParamData::PACK != 0,
                    );
                    self.ty(node.ty()?, depth + 1)?;
                } else {
                    self.out.push(1);
                    self.ent(decl, depth + 1)?;
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                let nns = ast.types.canonical_nns(NnsId::from_raw(n.a())?);
                self.identity_nns(nns, depth + 1)?;
                self.identity_symbol(ast.dependent_scope_ref_name(expr).as_ident()?)?;
                let args = ast.templates.expr_targs.get(expr).copied();
                self.out.push(u8::from(args.is_some()));
                if let Some(args) = args {
                    self.args(ast.types.canonical_args(args), depth + 1)?;
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                self.ent(DeclId::from_raw(n.a())?, depth + 1)?;
                self.args(ast.types.canonical_args(exprs.concept_spec_args(expr)?), depth + 1)?;
            }
            ExprKind::IntegerLiteral => {
                self.ty(n.ty(), depth + 1)?;
                if n.has(ExprFlags::WIDE) {
                    self.out.push(1);
                    self.value(exprs.literal_const(expr)?, depth + 1)?;
                } else {
                    self.out.push(0);
                    self.out.extend_from_slice(&exprs.int_value(expr)?.to_le_bytes());
                }
            }
            ExprKind::CXXBoolLiteralExpr => self.out.push(u8::from(exprs.bool_value(expr))),
            ExprKind::CharacterLiteral => {
                self.ty(n.ty(), depth + 1)?;
                self.out.push(exprs.char_kind(expr) as u8);
                put_u32(&mut self.out, exprs.char_value(expr));
            }
            ExprKind::UnaryOperator => {
                self.out.push(exprs.unary_op(expr) as u8);
                self.identity_expr(exprs.operand(expr), depth + 1)?;
            }
            ExprKind::BinaryOperator => {
                self.out.push(exprs.binary_op(expr) as u8);
                for operand in exprs.operands(expr) {
                    self.identity_expr(operand, depth + 1)?;
                }
            }
            ExprKind::SizeOfPackExpr => self.identity_pack(DeclId::try_new(n.a())?)?,
            ExprKind::CXXNoexceptExpr => {
                self.identity_expr(exprs.noexcept_operand(expr), depth + 1)?;
            }
            ExprKind::ConditionalOperator => {
                self.identity_expr(ExprId::try_new(n.a())?, depth + 1)?;
                for arm in exprs.cond_arms(expr) {
                    self.identity_expr(arm, depth + 1)?;
                }
            }
            _ => self.written_expression(expr, depth + 1)?,
        }
        Some(())
    }
}

fn namespace_path(ast: &Ast, mut ns: DeclId) -> Option<Vec<&str>> {
    let mut path = Vec::new();
    while ns != ast.tu {
        if path.len() == MAX_DEPTH as usize {
            return None;
        }
        let n = ast.decls.get(ns);
        if n.kind() != DeclKind::Namespace {
            return None;
        }
        path.push(ast.symbols().as_str(n.name().as_ident()?));
        ns = ast.semantic_parent(ns)?;
    }
    path.reverse();
    Some(path)
}
