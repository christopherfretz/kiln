// Qualifiers in token-pasting and forwarding macros (spec/ast.md §18.5,
// spec/pp.md "Written ranges" / "Fates", WP-5022): each written qualifier
// component keeps its macro-body token range and links to a terminal whose
// range is the pasted scratch-space token (`FEATURE_##E`) or the argument
// token (`case Intrinsic::ID:`), both directly and through forwarding macros
// in a `.def`-style include.
//@ written-refs: macro-qualifiers.refs
namespace lib {
namespace X86 {
enum Feature {
  FEATURE_AVX = 1,
  FEATURE_SSE = 2,
};
} // namespace X86
} // namespace lib

namespace Intrinsic {
enum ID {
  add = 10,
  sub = 20,
};
} // namespace Intrinsic

#define F(E) lib::X86::FEATURE_##E
#define G(ID) case Intrinsic::ID:
#define INTRINSIC_CASE(ID) G(ID)

int direct_paste() {
  int v = F(AVX);
  return v;
}

int switch_cases(Intrinsic::ID id) {
  switch (id) {
    G(add) return 1;
    INTRINSIC_CASE(sub) return 2;
  }
  return 0;
}

#define X86_FEATURE(E) F(E)
const int default_forwarded[] = {
#include "Inputs/macro-qualifiers.def"
};

#define X86_FEATURE(E) F(E)
#define X86_FEATURE_COMPAT(E) X86_FEATURE(E)
const int explicit_forwarded[] = {
#include "Inputs/macro-qualifiers.def"
};
