// WP-3970: `#define` and `#undef` directives inside skipped conditional groups
// are recorded as `skipped-def` / `skipped-undef` rows without entering the
// active macro table or emitting diagnostics on malformed lines (spec/pp.md
// "Preprocessing record").
//@ expect: compile-ok
//@ strict-diags
//@ pp-record: skipped-macros.record
#define LIVE 1
#if 0
#define SKIP_OBJ 1
#define SKIP_FN(x) ((x) + 1)
#define SKIP_SPACE (x)
#undef LIVE
#ifdef NESTED_DEAD
#define INNER_DEF 2
#undef INNER_DEF
#endif
#define
#define 123 bad
#undef
#undef 99
#endif
#ifdef LIVE
int v = LIVE;
#else
#define ELSE_SKIP 3
#undef ELSE_SKIP
#endif
