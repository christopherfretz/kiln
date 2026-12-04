#include "constexpr-member-var-template-spec-two-tu.h"

// Declaration only ([temp.expl.spec]/14): TU1 defines it without odr-using it
// there; TU2 takes its address and must link against TU1's weak_odr comdat def.
template <> template <> const int O<char>::v_decl_only<long>;

Addrs from_tu2() {
  return {
      &O<char>::v<long>,
      &O<char>::iv<long>,
      &O<char>::m<long>,
      &S::v<long>,
      &SpecO<char>::v<long>,
      &g_ic<int>,
      &g_i<int>,
      &M<char>::s,
      &M<char>::is,
      &CSpec<char>::s,
      &CSpecRedecl<char>::s,
      &O<char>::v_decl_only<long>,
  };
}
