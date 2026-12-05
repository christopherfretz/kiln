// [temp.deduct.type]/20. The corresponding template-id parameter has a
// fixed type, so both outer placeholders deduce the same type.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ skip(gcc): GCC chooses decltype(auto) for these fixed types
//@ diag: 21:27 error "call to 'f' is ambiguous"
//@ diag: 19:24 note "candidate function [with x = 1]"
//@ diag: 20:35 note "candidate function [with x = 1]"
//@ diag: 29:30 error "call to 'f' is ambiguous"
//@ diag: 27:24 note "candidate function [with x = C{1}]"
//@ diag: 28:35 note "candidate function [with x = C{1}]"
//@ diag: 36:32 error "call to 'f' is ambiguous"
//@ diag: 34:24 note "candidate function [with x = 1]"
//@ diag: 35:35 note "candidate function [with x = 1]"

namespace integral {
template<int q> struct D;
template<auto x> long *f(D<x> *);
template<decltype(auto) x> short *f(D<x> *);
long *g(D<1> *p) { return f(p); }
}

namespace structural {
struct C { int n; };
template<C q> struct K;
template<auto x> long *f(K<x> *);
template<decltype(auto) x> short *f(K<x> *);
long *g(K<C{1}> *p) { return f(p); }
}

namespace substituted {
template<class T, T q> struct D;
template<auto x> long *f(D<int, x> *);
template<decltype(auto) x> short *f(D<int, x> *);
long *g(D<int, 1> *p) { return f(p); }
}
