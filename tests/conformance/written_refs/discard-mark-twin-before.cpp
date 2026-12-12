// Memo twin (spec/ast.md §18.14.13): the `is_convertible<Str, Meta>` key the
// discarded candidate forms is also used before the call, from live code. It
// is not marked; discard-mark-twin-after and -before mark the same keys.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-before.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class F> class ref;
template <class R> class ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  ref(C &&) {}
};

void begin(const char *, ref<Str()>) {}
void begin(const char *, ref<Meta()>) {}
static_assert(!is_convertible<Str, Meta>::value, "");
void use() { begin("x", [] { return Str("detail"); }); }
