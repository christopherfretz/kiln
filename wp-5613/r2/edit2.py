p='crates/kiln_ast/src/dump/names.rs'; s=open(p).read()
s=s.replace("""            DeclKind::Enum if ast.is_transparent(c) => {}
            DeclKind::LinkageSpec | DeclKind::Export => {}
            _ => {
                self.write_key_component(c, out);
                if ast""","""            _ => {
                self.write_key_component(c, out);
                if ast""",1)
s=s.replace("""        let owner = ast.first(owner);
        let previous = (1..lambda.index()).filter(|&i| {
            let other = ast.exprs.lambdas.get(LambdaId::new(i)).closure;
            ast.closure_owner(other).is_some_and(|o| ast.first(o) == owner)
        });""","""        let owner = crate::diag_names::closure_owner_identity(ast, owner);
        let previous = (1..lambda.index()).filter(|&i| {
            let other = ast.exprs.lambdas.get(LambdaId::new(i)).closure;
            ast.closure_owner(other)
                .is_some_and(|o| crate::diag_names::closure_owner_identity(ast, o) == owner)
        });""",1)
s=s.replace("""/// The declarations whose signature or template arguments a
/// substitution-key name is printing.""","""/// The scopes of a substitution key whose component is being printed
/// ([`AstNames::write_key_scope`]).""")
open(p,'w').write(s)
p='crates/kiln_ast/src/diag_names.rs'; s=open(p).read()
s=s.replace("""        let mut owner_counts = FxHashMap::<DeclId, u32>::default();
""","""        let mut owner_counts = FxHashMap::<(DeclId, Option<ArgListId>), u32>::default();
""")
s=s.replace("""owner_counts.entry(ast.first(owner)).or_default();""","""owner_counts.entry(closure_owner_identity(ast, owner)).or_default();""")
s=s.replace("""pub(crate) fn local_tag_owner_scope(""","""/// What the ordinal of a closure counts over: `owner`, or for a
/// specialization its template and canonical arguments. Every deduction
/// that fails on a function template's signature leaves a declaration of
/// its own, which prints as the others with these arguments do, so their
/// closures are numbered together.
pub(crate) fn closure_owner_identity(ast: &Ast, owner: DeclId) -> (DeclId, Option<ArgListId>) {
    match ast.spec_info(owner) {
        Some((_, info)) => {
            (ast.first(info.template), Some(ast.types.canonical_args(info.args)))
        }
        None => (ast.first(owner), None),
    }
}

pub(crate) fn local_tag_owner_scope(""",1)
s=s.replace("use crate::ids::LambdaId;","use crate::ids::{ArgListId, LambdaId};")
open(p,'w').write(s)
p='crates/kiln_sema/src/written_keys.rs'; s=open(p).read()
s=s.replace("""        let has_failed_lookup = s.events.iter().any(|e| matches!(e, ScopeEvent::FailedLookup(_)));
        let complete =
            ok &&""","""        if ok
            && matches!(s.kind, SubstKind::Alias | SubstKind::DefaultArg | SubstKind::NttpType)
            && std::mem::take(&mut s.lost_name)
        {
            // It completed past a name no row can hold, as in
            // `!requires { p->T::nope::~nope(); }`. Its users name the key
            // (`verify_completed_written_substitutions`), so commit it with
            // the miss counted (§18.14.3, WP-5613).
            s.misses = s.misses.saturating_add(1);
        }
        let has_failed_lookup = s.events.iter().any(|e| matches!(e, ScopeEvent::FailedLookup(_)));
        let complete =
            ok &&""",1)
open(p,'w').write(s)
