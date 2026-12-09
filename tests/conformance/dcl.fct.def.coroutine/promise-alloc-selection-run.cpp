// [dcl.fct.def.coroutine]/9, [dcl.fct.def.coroutine]/12 (WP-4863): non-tied
// coroutine frame allocation and deallocation selection:
// - promise `operator delete(void*, size_t)` beats `operator delete(void*)` in
//   both declaration orders (and beats two tied unsized overloads);
// - a redeclared promise `operator delete(void*)` deduplicates cleanly;
// - a promise without `operator delete` falls back to global `::operator delete`;
// - more-constrained `operator new(size_t)` wins in both declaration orders;
// - more-specialized `operator new` template wins;
// - ambiguous parameter-forwarding `operator new(size_t, int)` falls back to
//   `operator new(size_t)`.
//@ expect: run
//@ std: c++20
//@ stdout: sized_ab
//@ stdout: sized_ba
//@ stdout: sized_over_tied_unsized
//@ stdout: redecl
//@ stdout: global_del
//@ stdout: new_more_ab
//@ stdout: new_more_ba
//@ stdout: new_tmpl_ptr
//@ stdout: new_fwd_fallback
#include "Inputs/coro.h"

extern "C" void *malloc(decltype(sizeof 0));
extern "C" void free(void *);

using size_t = decltype(sizeof 0);

static bool trace_global_del = false;

void *operator new(size_t n) { return malloc(n ? n : 1); }
void operator delete(void *p) noexcept {
  if (trace_global_del) printf("global_del\n");
  free(p);
}
void operator delete(void *p, size_t) noexcept {
  if (trace_global_del) printf("global_del\n");
  free(p);
}

template <class T> concept C1 = sizeof(T) >= 1;
template <class T> concept C2 = alignof(T) >= 1;

struct BasePromise {
  std::suspend_never initial_suspend() noexcept { return {}; }
  std::suspend_never final_suspend() noexcept { return {}; }
  void return_void() {}
  void unhandled_exception() {}
};

// Both unsized and sized in promise (unsized first) -> sized selected.
struct DelSizedAB {
  struct promise_type : BasePromise {
    DelSizedAB get_return_object() { return {}; }
    static void operator delete(void *p) noexcept { printf("unsized_ab\n"); free(p); }
    static void operator delete(void *p, size_t) noexcept { printf("sized_ab\n"); free(p); }
  };
};
DelSizedAB co_sized_ab() { co_return; }

// Both sized and unsized in promise (sized first) -> sized selected.
struct DelSizedBA {
  struct promise_type : BasePromise {
    DelSizedBA get_return_object() { return {}; }
    static void operator delete(void *p, size_t) noexcept { printf("sized_ba\n"); free(p); }
    static void operator delete(void *p) noexcept { printf("unsized_ba\n"); free(p); }
  };
};
DelSizedBA co_sized_ba() { co_return; }

// Two tied unsized candidates plus one sized candidate -> sized selected.
template <class T> struct DelSizedOverTiedUnsized {
  struct promise_type : BasePromise {
    DelSizedOverTiedUnsized get_return_object() { return {}; }
    static void operator delete(void *p) noexcept requires C1<T> { printf("bad1\n"); free(p); }
    static void operator delete(void *p) noexcept requires C2<T> { printf("bad2\n"); free(p); }
    static void operator delete(void *p, size_t) noexcept {
      printf("sized_over_tied_unsized\n");
      free(p);
    }
  };
};
DelSizedOverTiedUnsized<int> co_sized_over_tied() { co_return; }

// In-class declaration + out-of-line definition must not tie with itself.
struct DelRedecl {
  struct promise_type : BasePromise {
    DelRedecl get_return_object() { return {}; }
    static void operator delete(void *p) noexcept;
  };
};
void DelRedecl::promise_type::operator delete(void *p) noexcept {
  printf("redecl\n");
  free(p);
}
DelRedecl co_redecl() { co_return; }

// No promise `operator delete` -> global fallback.
struct DelGlobal {
  struct promise_type : BasePromise {
    DelGlobal get_return_object() { return {}; }
  };
};
DelGlobal co_global() { co_return; }

// More-constrained `operator new(size_t)` (less constrained declared first).
template <class T> struct NewMoreAB {
  struct promise_type : BasePromise {
    NewMoreAB get_return_object() { return {}; }
    static void *operator new(size_t n) requires C1<T> {
      printf("new_less_ab\n");
      return malloc(n ? n : 1);
    }
    static void *operator new(size_t n) requires (C1<T> && C2<T>) {
      printf("new_more_ab\n");
      return malloc(n ? n : 1);
    }
  };
};
NewMoreAB<int> co_new_more_ab() { co_return; }

// More-constrained `operator new(size_t)` (more constrained declared first).
template <class T> struct NewMoreBA {
  struct promise_type : BasePromise {
    NewMoreBA get_return_object() { return {}; }
    static void *operator new(size_t n) requires (C1<T> && C2<T>) {
      printf("new_more_ba\n");
      return malloc(n ? n : 1);
    }
    static void *operator new(size_t n) requires C1<T> {
      printf("new_less_ba\n");
      return malloc(n ? n : 1);
    }
  };
};
NewMoreBA<int> co_new_more_ba() { co_return; }

// More-specialized `operator new` template wins.
struct NewTmplSpec {
  struct promise_type : BasePromise {
    NewTmplSpec get_return_object() { return {}; }
    template <class U> static void *operator new(size_t n, U) {
      printf("new_tmpl_gen\n");
      return malloc(n ? n : 1);
    }
    template <class U> static void *operator new(size_t n, U *) {
      printf("new_tmpl_ptr\n");
      return malloc(n ? n : 1);
    }
  };
};
NewTmplSpec co_new_tmpl(int *) { co_return; }

// Ambiguous parameter-forwarding `operator new(size_t, int)` falls back to
// `operator new(size_t)`.
template <class T> struct NewFwdFallback {
  struct promise_type : BasePromise {
    NewFwdFallback get_return_object() { return {}; }
    static void *operator new(size_t n, int) requires C1<T> {
      printf("new_fwd1\n");
      return malloc(n ? n : 1);
    }
    static void *operator new(size_t n, int) requires C2<T> {
      printf("new_fwd2\n");
      return malloc(n ? n : 1);
    }
    static void *operator new(size_t n) {
      printf("new_fwd_fallback\n");
      return malloc(n ? n : 1);
    }
  };
};
NewFwdFallback<int> co_new_fwd_fallback(int) { co_return; }

int main() {
  co_sized_ab();
  co_sized_ba();
  co_sized_over_tied();
  co_redecl();
  trace_global_del = true;
  co_global();
  trace_global_del = false;
  co_new_more_ab();
  co_new_more_ba();
  int x = 0;
  co_new_tmpl(&x);
  co_new_fwd_fallback(1);
}
