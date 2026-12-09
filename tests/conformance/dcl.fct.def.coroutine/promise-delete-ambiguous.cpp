// [dcl.fct.def.coroutine]/9, [dcl.fct.def.coroutine]/12 (WP-4863): tied
// promise-scope `operator delete` candidates (unsized, sized, both declaration
// orders, tied sized alongside unsized, top-level promise class) are diagnosed
// as ambiguous; non-usual `operator delete` templates produce no suitable
// member; tied promise `operator new` candidates (constrained, default arg,
// parameter forwarding, templates) report unusable `operator new`; and
// multiple-base lookup ambiguity for `operator new` stops at a single lookup
// diagnostic, matching clang 19 and 22.
//@ verify
//@ args: -std=c++20 -ferror-limit=0 -Wno-ambiguous-delete
#include "Inputs/coro.h"

using size_t = decltype(sizeof 0);

template <class T> concept C1 = sizeof(T) >= 1;
template <class T> concept C2 = alignof(T) >= 1;

struct BasePromise {
  std::suspend_never initial_suspend() noexcept { return {}; }
  std::suspend_never final_suspend() noexcept { return {}; }
  void return_void() {}
  void unhandled_exception() {}
};

// Tied unsized `operator delete(void*)` in order C1 then C2.
template <class T> struct DelUnsizedAB {
  struct promise_type : BasePromise {
    DelUnsizedAB get_return_object() { return {}; }
    void operator delete(void *) noexcept requires C1<T>; // #du_ab1
    void operator delete(void *) noexcept requires C2<T>; // #du_ab2
  };
};
DelUnsizedAB<int> co_du_ab() { co_return; }
// expected-error@-1 {{multiple suitable 'operator delete' functions in 'promise_type'}}
// expected-note@#du_ab1 {{member 'operator delete' declared here}}
// expected-note@#du_ab2 {{member 'operator delete' declared here}}

// Tied unsized `operator delete(void*)` in order C2 then C1.
template <class T> struct DelUnsizedBA {
  struct promise_type : BasePromise {
    DelUnsizedBA get_return_object() { return {}; }
    void operator delete(void *) noexcept requires C2<T>; // #du_ba1
    void operator delete(void *) noexcept requires C1<T>; // #du_ba2
  };
};
DelUnsizedBA<int> co_du_ba() { co_return; }
// expected-error@-1 {{multiple suitable 'operator delete' functions in 'promise_type'}}
// expected-note@#du_ba1 {{member 'operator delete' declared here}}
// expected-note@#du_ba2 {{member 'operator delete' declared here}}

// Tied sized `operator delete(void*, size_t)` in order C1 then C2.
template <class T> struct DelSizedAB {
  struct promise_type : BasePromise {
    DelSizedAB get_return_object() { return {}; }
    void operator delete(void *, size_t) noexcept requires C1<T>; // #ds_ab1
    void operator delete(void *, size_t) noexcept requires C2<T>; // #ds_ab2
  };
};
DelSizedAB<int> co_ds_ab() { co_return; }
// expected-error@-1 {{multiple suitable 'operator delete' functions in 'promise_type'}}
// expected-note@#ds_ab1 {{member 'operator delete' declared here}}
// expected-note@#ds_ab2 {{member 'operator delete' declared here}}

// Tied sized `operator delete(void*, size_t)` in order C2 then C1.
template <class T> struct DelSizedBA {
  struct promise_type : BasePromise {
    DelSizedBA get_return_object() { return {}; }
    void operator delete(void *, size_t) noexcept requires C2<T>; // #ds_ba1
    void operator delete(void *, size_t) noexcept requires C1<T>; // #ds_ba2
  };
};
DelSizedBA<int> co_ds_ba() { co_return; }
// expected-error@-1 {{multiple suitable 'operator delete' functions in 'promise_type'}}
// expected-note@#ds_ba1 {{member 'operator delete' declared here}}
// expected-note@#ds_ba2 {{member 'operator delete' declared here}}

// Two tied sized candidates alongside a single unsized candidate: sized is
// preferred, so the two sized candidates tie.
template <class T> struct DelTiedSizedPlusUnsized {
  struct promise_type : BasePromise {
    DelTiedSizedPlusUnsized get_return_object() { return {}; }
    void operator delete(void *, size_t) noexcept requires C1<T>; // #dsu1
    void operator delete(void *, size_t) noexcept requires C2<T>; // #dsu2
    void operator delete(void *) noexcept;
  };
};
DelTiedSizedPlusUnsized<int> co_dsu() { co_return; }
// expected-error@-1 {{multiple suitable 'operator delete' functions in 'promise_type'}}
// expected-note@#dsu1 {{member 'operator delete' declared here}}
// expected-note@#dsu2 {{member 'operator delete' declared here}}

// Top-level promise class template specialization.
template <class T> struct TopTask;
template <class T> struct TopPromise : BasePromise {
  TopTask<T> get_return_object() { return {}; }
  void operator delete(void *) noexcept requires C1<T>; // #tp1
  void operator delete(void *) noexcept requires C2<T>; // #tp2
};
template <class T> struct TopTask { using promise_type = TopPromise<T>; };
TopTask<int> co_top() { co_return; }
// expected-error@-1 {{multiple suitable 'operator delete' functions in 'TopPromise<int>'}}
// expected-note@#tp1 {{member 'operator delete' declared here}}
// expected-note@#tp2 {{member 'operator delete' declared here}}

// Non-type-aware `operator delete` function templates are never usual.
struct DelTmpl {
  struct promise_type : BasePromise {
    DelTmpl get_return_object() { return {}; }
    template <class U = int> void operator delete(void *, size_t) noexcept; // #dt1
    template <class U = int, class V = int> void operator delete(void *, size_t) noexcept; // #dt2
  };
};
DelTmpl co_dt() { co_return; }
// expected-error@-1 {{no suitable member 'operator delete' in 'promise_type'}}
// expected-note@#dt1 {{member 'operator delete' declared here}}
// expected-note@#dt2 {{member 'operator delete' declared here}}

// Tied constrained `operator new(size_t)`.
template <class T> struct NewConstrainedTie {
  struct promise_type : BasePromise {
    NewConstrainedTie get_return_object() { return {}; }
    void *operator new(size_t) requires C1<T>;
    void *operator new(size_t) requires C2<T>;
  };
};
NewConstrainedTie<int> co_new_c() { co_return; }
// expected-error@-1 {{is not usable with the function signature of 'co_new_c'}}

// Tied `operator new(size_t)` vs `operator new(size_t, int = 0)`.
struct NewDefaultTie {
  struct promise_type : BasePromise {
    NewDefaultTie get_return_object() { return {}; }
    void *operator new(size_t);
    void *operator new(size_t, int = 0);
  };
};
NewDefaultTie co_new_d() { co_return; }
// expected-error@-1 {{is not usable with the function signature of 'co_new_d'}}

// Tied parameter-forwarding `operator new(size_t, int)` with no fallback.
template <class T> struct NewFwdTie {
  struct promise_type : BasePromise {
    NewFwdTie get_return_object() { return {}; }
    void *operator new(size_t, int) requires C1<T>;
    void *operator new(size_t, int) requires C2<T>;
  };
};
NewFwdTie<int> co_new_fwd(int) { co_return; }
// expected-error@-1 {{is not usable with the function signature of 'co_new_fwd'}}

// Tied parameter-forwarding `operator new` templates with no fallback.
struct NewTmplFwdTie {
  struct promise_type : BasePromise {
    NewTmplFwdTie get_return_object() { return {}; }
    template <class U = int> void *operator new(size_t, int);
    template <class U = int, class V = int> void *operator new(size_t, int);
  };
};
NewTmplFwdTie co_new_tfwd(int) { co_return; }
// expected-error@-1 {{is not usable with the function signature of 'co_new_tfwd'}}

// Multiple-base lookup ambiguity for `operator new` (0-param and 1-param).
struct NewB1 { void *operator new(size_t); }; // #nb1
struct NewB2 { void *operator new(size_t); }; // #nb2
struct NewBaseAmbig {
  struct promise_type : BasePromise, NewB1, NewB2 {
    NewBaseAmbig get_return_object() { return {}; }
  };
};
NewBaseAmbig co_new_base0() { co_return; }
// expected-error@-1 {{member 'operator new' found in multiple base classes of different types}}
// expected-note@#nb1 {{member found by ambiguous name lookup}}
// expected-note@#nb2 {{member found by ambiguous name lookup}}

NewBaseAmbig co_new_base1(int) { co_return; }
// expected-error@-1 {{member 'operator new' found in multiple base classes of different types}}
// expected-note@#nb1 {{member found by ambiguous name lookup}}
// expected-note@#nb2 {{member found by ambiguous name lookup}}
