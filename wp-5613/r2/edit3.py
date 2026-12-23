p='crates/kiln_sema/src/written_keys.rs'; s=open(p).read()
i=s.index("        if ok\n            && matches!(s.kind, SubstKind::Alias | SubstKind::DefaultArg | SubstKind::NttpType)\n"); j=s.index("        let has_failed_lookup = s.events.iter().any(|e| matches!(e, ScopeEvent::FailedLookup(_)));\n        let complete =\n",i)
s=s[:i]+"""        let existing = self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra);
        if ok
            && s.poisoned
            && matches!(s.kind, SubstKind::Alias | SubstKind::DefaultArg | SubstKind::NttpType)
        {
            // It completed past a name no row can hold, as in
            // `!requires { p->T::nope::~nope(); }`. A completed one of these
            // kinds must have a key (`verify_completed_written_substitutions`),
            // so commit it with the miss counted (§18.14.3, WP-5613).
            s.misses = s.misses.saturating_add(1);
            s.poisoned =
                existing.is_some_and(|k| s.misses > self.ast.written_refs.subst_misses(k));
        }
"""+s[j:]
s=s.replace("""            ok && !s.poisoned && !has_failed_lookup && self.diags.error_count() == s.errors;
        if let Some(existing) =
            self.ast.written_refs.subst_key_of(s.kind, s.template, s.args, s.extra)
        {
            if ok {""","""            ok && !s.poisoned
                && !s.root_missing
                && !has_failed_lookup
                && self.diags.error_count() == s.errors;
        if let Some(existing) = existing {
            if ok {""",1)
s=s.replace("""        debug_assert!(self.key_scope_records(id));
        self.key_scopes.scopes[id.0 as usize].poisoned = true;""","""        debug_assert!(self.key_scope_records(id));
        self.key_scopes.scopes[id.0 as usize].root_missing = true;""",1)
s=s.replace("    pub(crate) fn key_scope_poison_missing_root(","    pub(crate) fn key_scope_note_missing_root(")
s=s.replace("""    pub(crate) poisoned: bool,
    /// The error count""","""    pub(crate) poisoned: bool,
    /// The substitution completed, but no canonical root was found for it:
    /// it commits no key.
    root_missing: bool,
    /// The error count""",1)
s=s.replace("            poisoned: false,\n","            poisoned: false,\n            root_missing: false,\n")
open(p,'w').write(s)
