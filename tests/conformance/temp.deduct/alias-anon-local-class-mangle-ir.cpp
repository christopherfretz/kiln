// [dcl.typedef]/9, Itanium ABI (WP-4237 follow-up from WP-4122):
// An alias-declaration `using L = struct { ... };` gives the unnamed class a
// name for linkage (`1L`), so passing `L{}` to a template, implicit special
// members, `typeid(L)`, and non-template functions mangle `L` as `1L` (matching
// clang 19 and 22). Kiln currently fails to record a linkage name for
// alias-named unnamed classes and emits `Ut_` everywhere.
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4237, alias-named unnamed classes get no name for linkage (kiln emits Ut_ where clang emits 1L)
#include <typeinfo>

struct NT {
  NT() {}
  ~NT() {}
};

template <class U> int consume(U u) { return u.g(); }

template <class T> int pass_alias() {
  using L = struct {
    T g() { return T(); }
  };
  return consume(L{});
}

template <class T> int sm_alias() {
  using L = struct {
    NT nt;
    int g() { return 1; }
  };
  L a;
  return a.g();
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
