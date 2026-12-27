// The type named in clang's `preferred_type` in C (spec/ast.md §18.8,
// WP-6602): the tag after `enum` and a typedef name are entries; `_Bool`
// names nothing.
//@ written-refs: attr-preferred-type-c.refs
//@ std: c23
enum K { a, b };
typedef enum K Alias;
struct S {
  __attribute__((preferred_type(enum K))) unsigned a : 1;
  [[clang::preferred_type(Alias)]] unsigned b : 1;
  __attribute__((preferred_type(_Bool))) unsigned c : 1;
};
