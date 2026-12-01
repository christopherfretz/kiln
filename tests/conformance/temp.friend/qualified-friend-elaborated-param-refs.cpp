// [basic.scope.pdecl]/7, [dcl.type.elab]/4, [basic.lookup.unqual]:
// `struct MB` in `friend int ::acme::fs<>(struct MB *);` resolves to
// `legacy::MB` (redeclaring the earlier `friend struct MB;`), NOT `acme::MB`.
// Consequently, a second `struct MB *` parameter references `legacy::MB@11:28`,
// `namespace acme { struct MB; }` is a fresh first declaration (no
// `elaborated` ref to `acme::MB` at the friend), and `acme::fs((legacy::MB *)nullptr)`
// uses `legacy::MB@11:28`. WP-3868.
//@ expect: compile-ok
//@ strict-diags
//@ written-refs: qualified-friend-elaborated-param-refs.refs
namespace acme { template <class T> int fs(T *, T *); }
namespace legacy {
  struct A { friend struct MB; friend int ::acme::fs<>(struct MB *, struct MB *); };
  struct MB {};
}
static_assert(sizeof(legacy::MB) == 1);
namespace acme { struct MB; }
int x = acme::fs((legacy::MB *)nullptr, (legacy::MB *)nullptr);
