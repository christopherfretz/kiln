// [dcl.fct.def.coroutine]/12, [class.member.lookup]/6 (WP-4863): multiple-base
// lookup ambiguity for a promise's `operator delete` (both usual and non-usual
// forms) stops at the lookup diagnostic without emitting a duplicate
// `multiple suitable` or spurious `no suitable member` error, matching clang 19
// and 22 under `-fno-exceptions`.
//@ verify
//@ args: -std=c++20 -fno-exceptions -ferror-limit=0
#include "Inputs/coro.h"

struct BasePromise {
  std::suspend_never initial_suspend() noexcept { return {}; }
  std::suspend_never final_suspend() noexcept { return {}; }
  void return_void() {}
  void unhandled_exception() {}
};

struct DelB1 { void operator delete(void *) noexcept; }; // #db1
struct DelB2 { void operator delete(void *) noexcept; }; // #db2
struct DelBaseAmbig {
  struct promise_type : BasePromise, DelB1, DelB2 {
    DelBaseAmbig get_return_object() { return {}; }
  };
};
DelBaseAmbig co_del_base() { co_return; }
// expected-error@-1 {{member 'operator delete' found in multiple base classes of different types}}
// expected-note@#db1 {{member found by ambiguous name lookup}}
// expected-note@#db2 {{member found by ambiguous name lookup}}

struct NonUsualB1 { void operator delete(void *, int) noexcept; }; // #nub1
struct NonUsualB2 { void operator delete(void *, int) noexcept; }; // #nub2
struct NonUsualBaseAmbig {
  struct promise_type : BasePromise, NonUsualB1, NonUsualB2 {
    NonUsualBaseAmbig get_return_object() { return {}; }
  };
};
NonUsualBaseAmbig co_del_non_usual_base() { co_return; }
// expected-error@-1 {{member 'operator delete' found in multiple base classes of different types}}
// expected-note@#nub1 {{member found by ambiguous name lookup}}
// expected-note@#nub2 {{member found by ambiguous name lookup}}
