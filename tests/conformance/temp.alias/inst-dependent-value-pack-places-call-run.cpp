// The places of inst-dependent-value-pack-places-run.cpp with a call as the
// alias argument. The return type of `call` names its own template parameter,
// so at clang compat 19 the type of `call<TRAIT>` still names the pack: the
// call stays as written and each element resolves it (WP-6382). At 22 the trait
// has no value in the pattern, with the same result (WP-5832).
//   kiln before   rejected ("pack expansion does not contain any unexpanded
//                 parameter packs")
//@ expect: run
//@ std: c++20
//@ stdout: 8 8 8 9 9 18 64 21 17 9
//@ stdout: 24 28 8 16 1 0
#define ARG sizeof(call<TRAIT>(0)) == 8
template <bool, class, class> struct C;
template <bool B> typename C<B, long, char>::type call(int);
#include "inst-dependent-value-pack-places-run.cpp"
