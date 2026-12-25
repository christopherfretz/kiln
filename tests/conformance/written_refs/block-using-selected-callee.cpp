// The function a call selects through a block-scope using-declaration of a
// template, for each specialization: in the body, a lambda, a generic lambda
// and a member of a local class (spec/sema-templates.md §5.5, WP-6501). `int`
// selects the function the template's definition saw, not the later better
// one; `K` selects a later one, found by argument-dependent lookup.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: block-using-selected-callee.refs
namespace d { int g(long); struct K {}; }

template <class T> int plain(T t) {
  using d::g;
  return g(t);
}

template <class T> int lambda(T t) {
  using d::g;
  return [&] { return g(t); }();
}

template <class T> int generic(T t) {
  using d::g;
  return [](auto x) { return g(x); }(t);
}

template <class T> int local(T t) {
  using d::g;
  struct L {
    static int f(T x) { return g(x); }
  };
  return L::f(t);
}

namespace d { int g(int); int g(K); }

int ints = plain(1) + lambda(1) + generic(1) + local(1);
int classes = plain(d::K{}) + lambda(d::K{}) + generic(d::K{}) + local(d::K{});
