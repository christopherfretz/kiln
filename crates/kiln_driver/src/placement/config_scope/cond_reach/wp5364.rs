//! WP-5364, spec/ast.md §4.3.1. Command-line directives contribute
//! replacement tokens or invalidate a binding, but never supply a binding.
use super::super::{MacroA6Provenance, lex_builtin_buffer, parse_user_define_into_table};
use super::{Atom, Interner, NameTable, Origin, SourceManager};
use kiln_lex::{LexOptions, Lexer, Std};

#[test]
fn command_line_replacements_do_not_bind() {
    let sm = SourceManager::new();
    let syms = Interner::new();
    let opts = LexOptions::new(Std::Cxx20);
    let src = "# 1 \"<command line>\" 1\n#define FLAG OTHER\n#undef REMOVED\n";
    let builtin = sm.add_virtual("<built-in>", src.to_owned()).unwrap();
    let mut table = NameTable::new();
    lex_builtin_buffer(&sm, &syms, builtin, opts, &mut table);
    let flag = syms.intern("FLAG");
    let removed = syms.intern("REMOVED");
    let other = syms.intern("OTHER");
    let def = &table.reach.defs[&flag][0];
    assert!(matches!(def.origin, Origin::Other));
    assert!(def.body == [Atom::Ident(other, true)]);
    assert!(table.reach.invalid.contains(&removed));
    assert!(!table.reach.defs.contains_key(&removed));

    // The built-in buffer currently passes no definition site, so a
    // source-level test alone cannot distinguish the origin filter. Give
    // the parser the same location for every origin. A known location
    // must not turn a -D or prefix definition into a user binding.
    let file = sm.add_virtual("flags.h", "#define FLAG OTHER\n".to_owned()).unwrap();
    let base = sm.loc(file, 0);
    for (cmdline, prefix, binds) in
        [(false, false, true), (true, false, false), (false, true, false)]
    {
        let mut lexer = Lexer::new(&sm, &syms, file, base, opts);
        let hash = lexer.next().span.lo;
        lexer.set_in_directive(true);
        let _directive = lexer.next();
        let mut row = NameTable::new();
        let name = parse_user_define_into_table(
            &sm,
            &syms,
            &mut lexer,
            opts,
            &mut row,
            cmdline,
            prefix,
            cmdline || prefix,
            None,
            Some((base, hash, Vec::new())),
            Some((file, 0)),
            &MacroA6Provenance::Unmapped { is_live: true },
        );
        assert_eq!(name, Some(flag));
        let parsed = &row.reach.defs[&flag][0];
        assert!(parsed.body == def.body);
        assert_eq!(
            matches!(parsed.origin, Origin::User(at) if at == hash),
            binds,
            "cmdline={cmdline}, prefix={prefix}"
        );
    }
}

/// WP-5364. These sources of instability can coincide in a real record.
/// Isolate each one before other placement rules can mask its effect.
#[test]
fn wp5364_raw_paste_requires_an_unchanged_user_binding() {
    use super::Inputs;

    let syms = Interner::new();
    let id = syms.intern("CAT");
    let mut inputs = Inputs::default();
    let mut table = NameTable::new();
    assert!(inputs.stable(id, &table));
    table.entries.entry(id).or_default().cmdline = true;
    assert!(!inputs.stable(id, &table));
    table = NameTable::new();
    table.entries.entry(id).or_default().has_undef = true;
    assert!(!inputs.stable(id, &table));
    table = NameTable::new();
    table.mark_pragma_macro(id, None);
    assert!(!inputs.stable(id, &table));
    inputs.invalidate(id);
    assert!(!inputs.stable(id, &NameTable::new()));
}
