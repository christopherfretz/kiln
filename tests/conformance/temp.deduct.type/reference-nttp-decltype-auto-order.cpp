// [temp.deduct.type]/20, examples F and G. decltype(auto) accepts the
// reference from the template-id. For a value, bare auto is more specialized.
//@ std: c++26
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): Clang calls the G<j> overload ambiguous
//@ skip(gcc): GCC selects the decltype(auto) overload for G<j>

namespace draft_f {
template<const int &> struct F;
template<decltype(auto) x> void f(F<x> *) {
  static_assert(__is_same(decltype(x), const int &));
}
int i;
void g(F<i> *ap) { f(ap); }
}

namespace draft_g {
template<decltype(auto) q> struct G;
template<auto x> long *f(G<x> *) { return nullptr; }
template<decltype(auto) x> short *f(G<x> *) { return nullptr; }

const int j = 0;
short *g(G<(j)> *ap) { return f(ap); }
long *g(G<j> *ap) { return f(ap); }
}

namespace auto_primary {
template<auto q> struct H;
template<auto x> long *f(H<x> *);
template<decltype(auto) x> short *f(H<x> *);
long *g(H<1> *p) { return f(p); }
}
