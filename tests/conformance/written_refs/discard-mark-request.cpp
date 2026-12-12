// Discarded-only marks (spec/ast.md §18.14.14, WP-5127), reduced from real
// code: `begin(const char *, ref<Meta()>)` is tried for a callable that
// returns `Str` and removed from the viable set. The `is_convertible<Str,
// Meta>` base-clause key and the failed deduction of `ref<Meta()>::ref` are
// marked, naming that candidate and the call.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-request.refs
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
void use() { begin("x", [] { return Str("detail"); }); }
