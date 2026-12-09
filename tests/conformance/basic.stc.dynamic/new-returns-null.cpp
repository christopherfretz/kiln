// [basic.stc.dynamic.allocation]/3, [new.delete]: a potentially-throwing
// operator new / operator new[] returning a null pointer warns under
// -Wnew-returns-null (default-on).
//@ verify

using size_t = decltype(sizeof(0));
struct Tag {};
struct T1 {};
struct T2 {};
struct T3 {};
struct T4 {};
struct T5 {};
struct T6 {};
struct T7 {};
struct T8 {};
struct T9 {};
struct T10 {};
struct T11 {};
struct T12 {};
struct T13 {};
struct T14 {};
struct T15 {};
struct T16 {};
struct T17 {};
struct T18 {};
struct T19 {};

constexpr void* kNull = nullptr;
constexpr void* get_null() { return nullptr; }
void side();
int g;

// Global operator new / operator new[], template, and explicit specialization.
void* operator new(size_t, Tag) {
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new[](size_t, Tag) {
  return nullptr; // expected-warning {{'operator new[]' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
template <class T>
void* operator new(size_t, Tag, T) {
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
template <>
void* operator new(size_t, Tag, int) {
  return nullptr; // expected-warning {{'operator new<int>' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, void* p) {
  (void)p;
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}

// Class-scope static operator new / operator new[] and member templates.
struct S {
  void* operator new(size_t) {
    return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
  }
  static void* operator new[](size_t) {
    return nullptr; // expected-warning {{'operator new[]' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
  }
  void* operator new(size_t, Tag) noexcept { return nullptr; }
  template <class T>
  void* operator new(size_t, Tag, T) {
    return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
  }
  static void* operator new(size_t, T1);
};
void* S::operator new(size_t, T1) {
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}

// Null pointer constant forms and constant-folded null expressions.
void* operator new(size_t, T2) {
  return 0; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T3) {
  return __null; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T4) {
  return (void*)0; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T5) {
  return static_cast<void*>(0); // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T6) {
  return reinterpret_cast<void*>(0); // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T7) {
  return kNull; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T8) {
  void* const p = nullptr;
  return p; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T9) {
  return {}; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T10) {
  return get_null(); // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T11) {
  return true ? nullptr : &g; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T12) {
  return (side(), nullptr); // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T13) noexcept(false) {
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}

// Negative controls: non-throwing exception specs, non-null returns, lambdas.
void* operator new(size_t, T14) noexcept { return nullptr; }
void* operator new(size_t, T15) noexcept(true) { return nullptr; }
void* operator new(size_t, T16) throw() { return nullptr; }
__attribute__((nothrow)) void* operator new(size_t, T17) { return nullptr; }
void* operator new(size_t, T18) {
  void* p = nullptr;
  return p;
}
void* operator new(size_t, T19) {
  auto lam = []() -> void* { return nullptr; };
  (void)lam;
  return false ? nullptr : &g;
}

// Uninstantiated templates with dependent noexcept or dependent return expr: no warning.
template <bool B>
struct DepNoexceptUninst {};
template <bool B>
void* operator new(size_t, DepNoexceptUninst<B>) noexcept(B) {
  return nullptr;
}

template <class T>
struct DepRetUninst {};
template <class T>
void* operator new(size_t, DepRetUninst<T>) {
  return T{};
}

// Dependent noexcept instantiated with true (no warning) vs false (warns).
template <bool B>
struct DepNoexcept {};
template <bool B>
void* operator new(size_t, DepNoexcept<B>) noexcept(B) {
  return nullptr; // expected-warning {{'operator new<false>' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}

// Dependent return expression instantiated with null pointer types.
template <class T>
struct DepRet {};
template <class T>
void* operator new(size_t, DepRet<T>) {
  return T{}; // expected-warning {{'operator new<std::nullptr_t>' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
              // expected-warning@-1 {{'operator new<void *>' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}

// Class-template member operator new / operator new[] warn at definition and
// again on each instantiation.
template <class T>
struct AllocBox {
  void* operator new(size_t) {
    return nullptr; // expected-warning 3 {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
  }
  static void* operator new[](size_t) {
    return nullptr; // expected-warning 2 {{'operator new[]' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
  }
};

void instantiate() {
  operator new(1, DepNoexcept<true>{});
  operator new(1, DepNoexcept<false>{}); // expected-note {{in instantiation of function template specialization 'operator new<false>' requested here}}
  operator new(1, DepRet<decltype(nullptr)>{}); // expected-note {{in instantiation of function template specialization 'operator new<std::nullptr_t>' requested here}}
  operator new(1, DepRet<void*>{}); // expected-note {{in instantiation of function template specialization 'operator new<void *>' requested here}}
  (void)AllocBox<int>::operator new(1); // expected-note {{in instantiation of member function 'AllocBox<int>::operator new' requested here}}
  (void)AllocBox<double>::operator new(1); // expected-note {{in instantiation of member function 'AllocBox<double>::operator new' requested here}}
  (void)AllocBox<int>::operator new[](1); // expected-note {{in instantiation of member function 'AllocBox<int>::operator new[]' requested here}}
}

// Pragma control.
struct P1 {};
struct P2 {};
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnew-returns-null"
void* operator new(size_t, P1) { return nullptr; }
#pragma clang diagnostic pop
void* operator new(size_t, P2) {
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
