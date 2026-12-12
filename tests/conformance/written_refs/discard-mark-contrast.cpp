// The contrast of discard-mark-request (spec/ast.md §18.14.14): `Meta` is
// constructible from `Str`, so both candidates are viable and the call picks
// one by its last argument; no key is marked.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-contrast.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class F> class ref;
struct Meta2 { Meta2(Str); };
template <class R> class ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  ref(C &&) {}
};
void begin(const char *, ref<Str()>, int) {}
void begin(const char *, ref<Meta2()>, long) {}
void use() { begin("x", [] { return Str("detail"); }, 0); }
