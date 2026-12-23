//! WP-5580: session-wide index of function-targeting `Friend` declarations for
//! stringized-literal decay proofs.
//!
//! A friend declaration can carry clang's `enable_if` or `diagnose_if`
//! attributes even inside an uninstantiated class template or on a non-selected
//! specialization, and sema does not attach a redeclaration node for every
//! friend route. Rather than marking declarations per route, this index scans
//! every `DeclKind::Friend` in the AST arena once per session and refuses the
//! entire befriended name in the recorded owner (class or namespace), or in
//! every owner when the qualifier is dependent or unresolvable, or everywhere
//! when a friend shape is unrecognized.
use std::collections::HashSet;

use kiln_ast::decl::{DeclFlags, DeclKind as D, FriendTarget, TemplLinkKind};
use kiln_ast::friend_form::{FriendFormAnswer, FriendFormFlags, FriendFormKind};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::types::Nns;
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

use super::RequalSession;

/// Memoized index of function-targeting `Friend` declarations in one session.
pub(in crate::requal::landing) struct FriendIndex {
    /// Count of `Friend` declarations that could not be classified cleanly
    /// (missing binding, empty name, or unexpected target kind). Non-zero
    /// refuses every query.
    unknown: usize,
    /// Names refused in every class/namespace (dependent or unresolvable
    /// qualifier, `EVERY_SPEC`, `UNSUPPORTED`, `NotCarried` on a function-typed
    /// `Type` target, or a function-typed `Type` target with no resolved owner).
    open: HashSet<DeclName>,
    /// True when a constructor friend is open (for example `friend U::U();`),
    /// refusing constructors of every class regardless of each class's distinct
    /// `DeclNameView::Constructor(TypeId)`.
    constructors_open: bool,
    /// `(first(owner), name)` pairs refused in that resolved class or namespace.
    recorded: HashSet<(DeclId, DeclName)>,
    /// Normalized class owners with any recorded constructor friend.
    recorded_constructors: HashSet<DeclId>,
    /// Names carried by any function-targeting `Friend` that does not pass
    /// `stream::system_std` (system header at both expansion and spelling
    /// locations, under top-level `::std`), used by `stream::accepts`.
    non_system_std_names: HashSet<DeclName>,
}

/// Lazily build and return the session's [`FriendIndex`].
pub(super) fn index<'a>(session: &'a RequalSession<'_, '_>) -> &'a FriendIndex {
    session.landing.friends.get_or_init(|| FriendIndex::build(session.ast, session.sm))
}

impl FriendIndex {
    pub(super) fn build(ast: &Ast, sm: &SourceManager) -> Self {
        let mut out = Self {
            unknown: 0,
            open: HashSet::new(),
            constructors_open: false,
            recorded: HashSet::new(),
            recorded_constructors: HashSet::new(),
            non_system_std_names: HashSet::new(),
        };
        for fd in ast.decls.ids() {
            match ast.decls.get(fd).kind() {
                D::Friend => out.ingest_friend(ast, sm, fd),
                D::FriendTemplate => out.unknown += 1,
                _ => {}
            }
        }
        out
    }

    #[allow(clippy::too_many_lines)]
    fn ingest_friend(&mut self, ast: &Ast, sm: &SourceManager, fd: DeclId) {
        let Some(&binding) = ast.decls.cold.friend_bindings.get(fd) else {
            self.unknown += 1;
            return;
        };
        let form = ast.friend_form(fd);
        let target_decl = match ast.decls.friend_target(fd) {
            FriendTarget::Type { ty, owned_tag: None }
                if ast.types.is_function(ty)
                    || matches!(form, FriendFormAnswer::Row(v) if v.kind() != FriendFormKind::Class) =>
            {
                None
            }
            FriendTarget::Type { ty, owned_tag: Some(_) } if ast.types.is_function(ty) => {
                self.unknown += 1;
                return;
            }
            FriendTarget::Type { .. } => return,
            FriendTarget::Decl(t) => match ast.decls.get(t).kind() {
                D::CXXRecord
                | D::ClassTemplate
                | D::ClassTemplateSpecialization
                | D::ClassTemplatePartialSpecialization
                | D::Typedef
                | D::TypeAlias
                | D::TypeAliasTemplate => return,
                D::Function
                | D::CXXMethod
                | D::CXXConstructor
                | D::CXXDestructor
                | D::CXXConversion
                | D::FunctionTemplate => Some(t),
                _ => {
                    self.unknown += 1;
                    return;
                }
            },
        };

        let mut entities: Vec<DeclId> = Vec::new();
        if let Some(t) = target_decl {
            entities.push(t);
        }
        if let Some(b) = binding.bound {
            entities.push(b);
        }
        if let FriendFormAnswer::Row(v) = form {
            if let Some(e) = v.form().entity {
                entities.push(e);
            }
            entities.extend(v.found());
        }

        let mut names: Vec<DeclName> = Vec::new();
        let mut push_name = |n: DeclName| {
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
        };
        for &e in &entities {
            push_name(ast.decls.get(e).name());
        }
        if let FriendFormAnswer::Row(v) = form {
            push_name(v.name());
        }
        if names.is_empty() {
            self.unknown += 1;
            return;
        }

        let is_ctor = matches!(form, FriendFormAnswer::Row(v) if v.kind() == FriendFormKind::Constructor)
            || names.iter().any(|&n| matches!(ast.names.view(n), DeclNameView::Constructor(_)))
            || entities.iter().any(|&e| is_constructor_decl(ast, e));

        if !super::stream::system_std(ast, sm, fd, false) {
            for &n in &names {
                self.non_system_std_names.insert(n);
            }
        }

        let mut owners: Vec<DeclId> = Vec::new();
        let mut push_owner = |ctx: DeclId| {
            if let Some(o) = resolved_owner(ast, ctx)
                && !owners.contains(&o)
            {
                owners.push(o);
            }
        };
        for &e in &entities {
            if let Some(ctx) = ast.decls.get(e).ctx() {
                push_owner(ctx);
            }
            if let Some((_, spec)) = ast.spec_info(e)
                && let Some(tctx) = ast.decls.get(spec.template).ctx()
            {
                push_owner(tctx);
            }
        }

        let mut is_open = false;
        match form {
            FriendFormAnswer::None => {}
            FriendFormAnswer::NotCarried => {
                if target_decl.is_none() {
                    is_open = true;
                }
            }
            FriendFormAnswer::Row(v) => {
                if v.has(FriendFormFlags::EVERY_SPEC) || v.has(FriendFormFlags::UNSUPPORTED) {
                    is_open = true;
                }
                if let Some(q) = v.qualifier() {
                    match ast.types.nns_view(q) {
                        Nns::Global => push_owner(ast.tu),
                        Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => {
                            push_owner(ns);
                        }
                        Nns::Type { ty, .. } => {
                            if ast.types.is_dependent(ty) {
                                is_open = true;
                            } else if let Some(rec) = ast.types.as_record(ty)
                                && let Some(o) = resolved_owner(ast, rec)
                            {
                                if !owners.contains(&o) {
                                    owners.push(o);
                                }
                            } else {
                                is_open = true;
                            }
                        }
                        Nns::Identifier { .. } | Nns::Splice(..) => {
                            is_open = true;
                        }
                    }
                }
            }
        }

        if target_decl.is_none() && owners.is_empty() {
            is_open = true;
        }

        if is_open {
            for &n in &names {
                self.open.insert(n);
            }
            if is_ctor {
                self.constructors_open = true;
            }
        } else {
            for &o in &owners {
                for &n in &names {
                    self.recorded.insert((o, n));
                }
                if is_ctor {
                    self.recorded_constructors.insert(o);
                }
            }
        }
    }

    /// Whether `name` is refused in `owner` (a class or namespace declaration).
    pub(super) fn refuses(&self, ast: &Ast, owner: DeclId, name: DeclName) -> bool {
        if self.unknown > 0 || self.open.contains(&name) {
            return true;
        }
        let owner = ast.first(owner);
        if matches!(ast.names.view(name), DeclNameView::Constructor(_))
            && (self.constructors_open || self.recorded_constructors.contains(&owner))
        {
            return true;
        }
        self.recorded.contains(&(owner, name))
    }

    /// Whether any `Friend` declaration that is not under top-level `::std`
    /// in a system header (both expansion and spelling locations) names
    /// `name`, or the index saw an unrecognized friend shape. Used by
    /// `stream::accepts` for `operator<<`.
    pub(super) fn refuses_non_system_std_stream(&self, name: DeclName) -> bool {
        self.unknown > 0 || self.non_system_std_names.contains(&name)
    }

    #[cfg(test)]
    pub(super) fn unknown_count(&self) -> usize {
        self.unknown
    }

    #[cfg(test)]
    pub(super) fn open_count(&self) -> usize {
        self.open.len()
    }
}

fn is_constructor_decl(ast: &Ast, d: DeclId) -> bool {
    match ast.decls.get(d).kind() {
        D::CXXConstructor => true,
        D::FunctionTemplate => ast
            .template_info(d)
            .and_then(|info| info.pattern)
            .is_some_and(|pat| ast.decls.get(pat).kind() == D::CXXConstructor),
        _ => false,
    }
}

fn is_dependent_record(ast: &Ast, c: DeclId) -> bool {
    if ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX) {
        return true;
    }
    ast.decls.record(c).is_some_and(|r| {
        matches!(
            r.templ.get(),
            Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
        )
    })
}

/// Normalize a context declaration to a non-dependent class or namespace owner
/// (stepping through `LinkageSpec` and `Export`), keyed by `ast.first`.
fn resolved_owner(ast: &Ast, mut ctx: DeclId) -> Option<DeclId> {
    loop {
        match ast.decls.get(ctx).kind() {
            D::LinkageSpec | D::Export => {
                ctx = ast.decls.get(ctx).ctx()?;
            }
            D::CXXRecord | D::ClassTemplateSpecialization => {
                return (!is_dependent_record(ast, ctx)).then(|| ast.first(ctx));
            }
            D::Namespace | D::TranslationUnit => {
                return Some(ast.first(ctx));
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use kiln_ast::builder::{AstBuilder, DeclHead};
    use kiln_ast::decl::{DeclFlags, DeclKind as D, FnSpec, FriendTarget, TagKind, VarSpec};
    use kiln_ast::friend_form::{
        FriendBinding, FriendBindingRule, FriendForm, FriendFormFlags, FriendFormKind,
    };
    use kiln_ast::names::{DeclName, OverloadedOperator};
    use kiln_ast::types::{ExcSpec, FuncInfo, Nns, TargetTypes, TypeContext};
    use kiln_ast::{Ast, DeclId, ExprId, QualType};
    use kiln_source::symbol::Interner;
    use kiln_source::{Loc, SourceManager};

    use super::FriendIndex;
    use crate::front_end::{FrontEndOptions, run_front_end};

    fn fresh_ast() -> (Ast, SourceManager) {
        let interner = Arc::new(Interner::new());
        let ast = Ast::new(interner, TypeContext::new(TargetTypes::default()));
        let sm = SourceManager::new();
        (ast, sm)
    }

    fn add_class(b: &mut AstBuilder<'_>, parent: DeclId, name: &str) -> (DeclId, QualType) {
        let sym = b.ast().symbols().intern(name);
        let head = DeclHead::new(parent, DeclName::ident(sym), Loc::INVALID);
        let c = b.record(head, TagKind::Struct, None);
        let ty = QualType::unqual(b.ast_mut().types.record_type(c));
        (c, ty)
    }

    fn fn_type(b: &mut AstBuilder<'_>) -> QualType {
        b.ast_mut().types.function(QualType::INT, &[], FuncInfo::default(), ExcSpec::None)
    }

    fn empty_binding(bound: Option<DeclId>) -> FriendBinding {
        FriendBinding {
            rule: FriendBindingRule::Qualified,
            bound,
            via: None,
            introduces: false,
            deferred_to_instantiation: false,
        }
    }

    #[test]
    fn friend_index_owner_from_bound_only() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(Some(method)));

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_owner_from_row_entity_only() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(None));
        let mut row = FriendForm::new(FriendFormKind::Specialization, check, Loc::INVALID);
        row.entity = Some(method);
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_owner_from_row_found_only() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(None));
        let mut row = FriendForm::new(FriendFormKind::Specialization, check, Loc::INVALID);
        row.found = b.list(&[method]);
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_owner_from_row_qualifier_only() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, owner_ty) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(None));
        let q = b.ast_mut().types.nns(Nns::Type { prefix: None, ty: owner_ty, template_kw: false });
        let mut row = FriendForm::new(FriendFormKind::Function, check, Loc::INVALID);
        row.qualifier = Some(q);
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_owner_from_spec_template_only() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let dep_head =
            DeclHead::new(tu, DeclName::ident(b.ast().symbols().intern("Dep")), Loc::INVALID)
                .flags(DeclFlags::DEPENDENT_CTX);
        let dep_cls = b.record(dep_head, TagKind::Struct, None);
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let pat = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let plist = b.template_param_list(Loc::INVALID, Loc::INVALID, Loc::INVALID, 0, &[], None);
        let tmpl = b.template_decl(D::FunctionTemplate, pat, plist, None);
        let args = kiln_ast::ids::ArgListId::EMPTY;
        let real_spec = b.function_spec(tmpl, args, args, D::CXXMethod, fty, FnSpec::default());
        let templ_link = b.ast().decls.function(real_spec).unwrap().templ;
        // Put the specialization itself inside a dependent class so only its
        // primary template's context (`owner`) yields a non-dependent owner.
        let detached_spec = b.function(
            DeclHead::new(dep_cls, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        b.ast_mut().decls.set_templ(detached_spec, templ_link).unwrap();
        let fd = b.friend(befriender, Loc::INVALID, FriendTarget::Decl(detached_spec));
        b.set_friend_binding(fd, empty_binding(Some(detached_spec)));

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_counts_invalid_friend() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd = b.friend(befriender, Loc::INVALID, FriendTarget::Decl(method));
        b.ast_mut().decls.set_flags(fd, DeclFlags::INVALID);
        b.set_friend_binding(fd, empty_binding(Some(method)));

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_unexpected_target_kind_is_unknown() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let var = b.var(
            DeclHead::new(owner, check, Loc::INVALID),
            QualType::INT,
            VarSpec::default(),
            None,
        );
        let fd = b.friend(befriender, Loc::INVALID, FriendTarget::Decl(var));
        b.set_friend_binding(fd, empty_binding(Some(var)));

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 1);
        assert!(idx.refuses(&ast, owner, check));
        assert!(idx.refuses_non_system_std_stream(check));
    }

    #[test]
    fn friend_index_missing_binding_and_empty_name_are_unknown() {
        // Missing binding -> unknown.
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let _fd = b.friend(befriender, Loc::INVALID, FriendTarget::Decl(method));
        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 1);
        assert!(idx.refuses(&ast, owner, check));

        // Empty name -> unknown.
        let (mut ast2, sm2) = fresh_ast();
        let mut b2 = AstBuilder::new(&mut ast2);
        let tu2 = b2.ast().tu;
        let (owner2, _) = add_class(&mut b2, tu2, "Owner");
        let (befriender2, _) = add_class(&mut b2, tu2, "X");
        let fty2 = fn_type(&mut b2);
        let fd2 =
            b2.friend(befriender2, Loc::INVALID, FriendTarget::Type { ty: fty2, owned_tag: None });
        b2.set_friend_binding(fd2, empty_binding(None));
        let idx2 = FriendIndex::build(&ast2, &sm2);
        assert_eq!(idx2.unknown_count(), 1);
        let check2 = DeclName::ident(ast2.symbols().intern("check"));
        assert!(idx2.refuses(&ast2, owner2, check2));
    }

    #[test]
    fn friend_index_local_class_requalification_refuses_enclosing_local_class() {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kiln-wp5580-local-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.cpp");
        let src = r"
struct Unrelated { static int check(const char*, int); };
void host() {
  struct Outer {
    static int check(const char*, int);
    struct Inner {
      friend int check(const char*, int);
    };
  };
}
";
        std::fs::write(&path, src).unwrap();
        for compat in [19u8, 22u8] {
            let args = [
                "-std=c++20".to_owned(),
                "--target=x86_64-unknown-linux-gnu".to_owned(),
                format!("-fclang-compat={compat}"),
                "-fsyntax-only".to_owned(),
                path.to_str().unwrap().to_owned(),
            ];
            let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                let idx = FriendIndex::build(fe.ast, fe.sm);
                assert_eq!(idx.unknown_count(), 0, "compat {compat}");
                assert_eq!(idx.open_count(), 0, "compat {compat}");
                let outer = fe
                    .ast
                    .decls
                    .ids()
                    .find(|&d| {
                        fe.ast.decls.get(d).kind() == D::CXXRecord
                            && fe
                                .ast
                                .decls
                                .get(d)
                                .name()
                                .as_ident()
                                .is_some_and(|s| fe.ast.symbols().as_str(s) == "Outer")
                    })
                    .expect("Outer record");
                let unrelated = fe
                    .ast
                    .decls
                    .ids()
                    .find(|&d| {
                        fe.ast.decls.get(d).kind() == D::CXXRecord
                            && fe
                                .ast
                                .decls
                                .get(d)
                                .name()
                                .as_ident()
                                .is_some_and(|s| fe.ast.symbols().as_str(s) == "Unrelated")
                    })
                    .expect("Unrelated record");
                let check = DeclName::ident(fe.ast.symbols().intern("check"));
                assert!(idx.refuses(fe.ast, outer, check), "compat {compat}: must refuse Outer");
                assert!(
                    !idx.refuses(fe.ast, unrelated, check),
                    "compat {compat}: must not refuse Unrelated"
                );
            })
            .unwrap();
            assert_eq!(report.errors, 0, "compat {compat}: {:?}", report.first_error);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn friend_index_all_headers_zero_unknown_and_zero_open() {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kiln-wp5580-headers-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("headers.cpp");
        let src = "\
#include <algorithm>
#include <functional>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <ostream>
#include <ranges>
#include <set>
#include <sstream>
#include <string>
#include <string_view>
#include <tuple>
#include <type_traits>
#include <unordered_map>
#include <variant>
#include <vector>
";
        std::fs::write(&path, src).unwrap();

        // 1. libstdc++
        let args = [
            "-std=c++20".to_owned(),
            "-fclang-compat=22".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
            let idx = FriendIndex::build(fe.ast, fe.sm);
            let total_friends =
                fe.ast.decls.ids().filter(|&d| fe.ast.decls.get(d).kind() == D::Friend).count();
            let op_shl = DeclName::operator(OverloadedOperator::LessLess);
            let non_std_shl = idx.refuses_non_system_std_stream(op_shl);
            eprintln!(
                "libstdcxx all-headers: decls={} friends={} unknown={} open={} non_system_std_shl={}",
                fe.ast.decls.len(),
                total_friends,
                idx.unknown_count(),
                idx.open_count(),
                non_std_shl,
            );
            assert_eq!(idx.unknown_count(), 0, "libstdc++ unknown");
            assert_eq!(idx.open_count(), 0, "libstdc++ open");
            assert!(!non_std_shl, "libstdc++ must have 0 non-system-std operator<< friends");
        })
        .unwrap();
        assert_eq!(report.errors, 0, "libstdc++: {:?}", report.first_error);

        // 2. libc++ (when installed)
        let libcxx_available = Path::new("/usr/include/c++/v1/type_traits").is_file()
            || Path::new("/usr/lib/llvm-19/include/c++/v1/type_traits").is_file()
            || Path::new("/usr/lib/llvm-22/include/c++/v1/type_traits").is_file();
        if libcxx_available {
            let args = [
                "-std=c++20".to_owned(),
                "-stdlib=libc++".to_owned(),
                "-fclang-compat=22".to_owned(),
                "-fsyntax-only".to_owned(),
                path.to_str().unwrap().to_owned(),
            ];
            let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                let idx = FriendIndex::build(fe.ast, fe.sm);
                let total_friends =
                    fe.ast.decls.ids().filter(|&d| fe.ast.decls.get(d).kind() == D::Friend).count();
                let op_shl = DeclName::operator(OverloadedOperator::LessLess);
                let non_std_shl = idx.refuses_non_system_std_stream(op_shl);
                eprintln!(
                    "libcxx all-headers: decls={} friends={} unknown={} open={} non_system_std_shl={}",
                    fe.ast.decls.len(),
                    total_friends,
                    idx.unknown_count(),
                    idx.open_count(),
                    non_std_shl,
                );
                assert_eq!(idx.unknown_count(), 0, "libc++ unknown");
                assert_eq!(idx.open_count(), 0, "libc++ open");
                assert!(!non_std_shl, "libc++ must have 0 non-system-std operator<< friends");
            })
            .unwrap();
            assert_eq!(report.errors, 0, "libc++: {:?}", report.first_error);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn friend_index_open_every_spec_flag() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(Some(method)));
        let mut row = FriendForm::new(FriendFormKind::Function, check, Loc::INVALID);
        row.flags = FriendFormFlags::EVERY_SPEC;
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 1);
        assert!(idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_open_unsupported_flag() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(Some(method)));
        let mut row = FriendForm::new(FriendFormKind::Function, check, Loc::INVALID);
        row.flags = FriendFormFlags::UNSUPPORTED;
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 1);
        assert!(idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_open_not_carried_type_target() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(Some(method)));
        b.ast_mut().decls.set_friend_form_not_carried(fd);

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 1);
        assert!(idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_open_type_target_with_no_owner() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(None));
        let row = FriendForm::new(FriendFormKind::Function, check, Loc::INVALID);
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 1);
        assert!(idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_open_non_class_type_qualifier() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, _) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fty = fn_type(&mut b);
        let method = b.function(
            DeclHead::new(owner, check, Loc::INVALID),
            D::CXXMethod,
            fty,
            FnSpec::default(),
            None,
        );
        let fd =
            b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
        b.set_friend_binding(fd, empty_binding(Some(method)));
        let q = b.ast_mut().types.nns(Nns::Type {
            prefix: None,
            ty: QualType::INT,
            template_kw: false,
        });
        let mut row = FriendForm::new(FriendFormKind::Function, check, Loc::INVALID);
        row.qualifier = Some(q);
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 1);
        assert!(idx.refuses(&ast, other, check));
    }

    #[test]
    fn friend_index_open_identifier_and_splice_qualifiers() {
        for use_splice in [false, true] {
            let (mut ast, sm) = fresh_ast();
            let mut b = AstBuilder::new(&mut ast);
            let tu = b.ast().tu;
            let (owner, _) = add_class(&mut b, tu, "Owner");
            let (other, _) = add_class(&mut b, tu, "Other");
            let (befriender, _) = add_class(&mut b, tu, "X");
            let check = DeclName::ident(b.ast().symbols().intern("check"));
            let fty = fn_type(&mut b);
            let method = b.function(
                DeclHead::new(owner, check, Loc::INVALID),
                D::CXXMethod,
                fty,
                FnSpec::default(),
                None,
            );
            let fd =
                b.friend(befriender, Loc::INVALID, FriendTarget::Type { ty: fty, owned_tag: None });
            b.set_friend_binding(fd, empty_binding(Some(method)));
            let q = if use_splice {
                b.ast_mut().types.nns(Nns::Splice(ExprId::new(1)))
            } else {
                let sym = b.ast().symbols().intern("DepIdent");
                b.ast_mut().types.nns(Nns::Identifier { prefix: None, name: sym })
            };
            let mut row = FriendForm::new(FriendFormKind::Function, check, Loc::INVALID);
            row.qualifier = Some(q);
            b.ast_mut().decls.set_friend_form(fd, row).unwrap();

            let idx = FriendIndex::build(&ast, &sm);
            assert_eq!(idx.unknown_count(), 0, "use_splice={use_splice}");
            assert_eq!(idx.open_count(), 1, "use_splice={use_splice}");
            assert!(idx.refuses(&ast, other, check), "use_splice={use_splice}");
        }
    }

    #[test]
    fn friend_index_non_function_type_target_with_non_class_row_kind() {
        let (mut ast, sm) = fresh_ast();
        let mut b = AstBuilder::new(&mut ast);
        let tu = b.ast().tu;
        let (owner, owner_ty) = add_class(&mut b, tu, "Owner");
        let (other, _) = add_class(&mut b, tu, "Other");
        let (befriender, _) = add_class(&mut b, tu, "X");
        let check = DeclName::ident(b.ast().symbols().intern("check"));
        let fd = b.friend(
            befriender,
            Loc::INVALID,
            FriendTarget::Type { ty: QualType::INT, owned_tag: None },
        );
        b.set_friend_binding(fd, empty_binding(None));
        let q = b.ast_mut().types.nns(Nns::Type { prefix: None, ty: owner_ty, template_kw: false });
        let mut row = FriendForm::new(FriendFormKind::Specialization, check, Loc::INVALID);
        row.qualifier = Some(q);
        b.ast_mut().decls.set_friend_form(fd, row).unwrap();

        let idx = FriendIndex::build(&ast, &sm);
        assert_eq!(idx.unknown_count(), 0);
        assert_eq!(idx.open_count(), 0);
        assert!(idx.refuses(&ast, owner, check));
        assert!(!idx.refuses(&ast, other, check));
    }
}
