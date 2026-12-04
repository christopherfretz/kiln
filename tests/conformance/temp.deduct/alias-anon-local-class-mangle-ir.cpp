// [dcl.typedef]/9, Itanium ABI (WP-4237 follow-up from WP-4122):
// An alias-declaration `using L = struct { ... };` gives the unnamed class a
// name for linkage (`1L`), so passing `L{}` to a template, implicit special
// members, `typeid(L)`, and non-template functions mangle `L` as `1L` (matching
// clang 19 and 22). (Instantiated user-written member functions of a template's
// local typedef/alias-named class mangling as `Ut_` is tracked in WP-4263.)
//@ expect: ir
//@ std: c++20
#include <typeinfo>

struct NT {
  NT() {}
  ~NT() {}
};

template <class U> int consume(U u) { return u.x; }

template <class T> int pass_alias() {
  using L = struct {
    T x;
  };
  return consume(L{1});
}

template <class T> int sm_alias() {
  using L = struct {
    NT nt;
    int x;
  };
  L a;
  return static_cast<int>(sizeof(a));
}

template <class T> const void* ti_alias() {
  using L = struct {
    int x;
  };
  return &typeid(L);
}

inline int nf_alias() {
  using L = struct {
    int g() { return 1; }
  };
  return L{}.g();
}

int use() {
  return pass_alias<int>() + sm_alias<int>() + (ti_alias<int>() != nullptr) + nf_alias();
}
