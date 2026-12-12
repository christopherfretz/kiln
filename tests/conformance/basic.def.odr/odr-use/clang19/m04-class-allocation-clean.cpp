// WP-5133 odr-use matrix, M04 (clean twin): [basic.def.odr]/8: a class's non-placement allocation and deallocation functions are odr-used by the definition of a constructor, and the deallocation function by the destructor.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m04-class-allocation-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
typedef decltype(sizeof 0) size_t;
struct N {
  N();
  ~N();
  void *operator new(size_t);
  void operator delete(void *);
};
