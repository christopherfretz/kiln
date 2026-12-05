// WP-4554: [class.pre]/3 and [basic.scope.scope]/7 permit real namespace
// members and members of the nominated namespace's inline namespace set.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

namespace N {
  namespace Other {
    template<class T> struct Direct { int other; };
    template<class T> struct Inlined { int other; };
  }
  using namespace Other;

  template<class T> struct Direct;
  inline namespace I { template<class T> struct Inlined; }
}

template<class T> struct N::Direct { int direct; };
template<class T> struct N::Inlined { int inlined; };
static_assert(requires(N::Direct<int> d) { d.direct; });
static_assert(requires(N::I::Inlined<int> i) { i.inlined; });
static_assert(requires(N::Other::Direct<int> d) { d.other; });
static_assert(requires(N::Other::Inlined<int> i) { i.other; });
