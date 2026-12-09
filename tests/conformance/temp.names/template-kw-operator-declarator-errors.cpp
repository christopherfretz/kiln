// [temp.names]/5, [temp.expl.spec], [temp.explicit], [over.oper], [over.literal]:
// after a declarator nested-name-specifier, the `template` keyword before an
// operator-function-id or literal-operator-id requires a template-argument-list;
// omitting `<...>` is ill-formed (`expected unqualified-id`), including for
// multi-token operators (`operator new`, `operator new[]`, `operator delete`,
// `operator delete[]`, `operator()`, `operator[]`, `operator co_await`,
// `operator""_y`) and maximal-munch `operator<<int>`.
//@ verify
//@ std: c++20

using size_t = decltype(sizeof(0));

struct A {
  int operator+(int);
  void* operator new(size_t);
  void* operator new[](size_t);
  void operator delete(void*) noexcept;
  void operator delete[](void*) noexcept;
  int operator()(int);
  int operator[](int);
  int operator<(int);
  int operator<<(int);
  int operator co_await();
};

int A::template operator+(int) { return 0; }               // expected-error {{expected unqualified-id}}
void* A::template operator new(size_t) { return 0; }       // expected-error {{expected unqualified-id}}
void* A::template operator new[](size_t) { return 0; }     // expected-error {{expected unqualified-id}}
void A::template operator delete(void*) noexcept {}        // expected-error {{expected unqualified-id}}
void A::template operator delete[](void*) noexcept {}      // expected-error {{expected unqualified-id}}
int A::template operator()(int) { return 0; }              // expected-error {{expected unqualified-id}}
int A::template operator[](int) { return 0; }              // expected-error {{expected unqualified-id}}
int A::template operator<(int) { return 0; }               // expected-error {{expected unqualified-id}}
int A::template operator<<(int) { return 0; }              // expected-error {{expected unqualified-id}}
int A::template operator co_await() { return 0; }          // expected-error {{expected unqualified-id}}

template <class T> struct C {
  int operator-(int);
};
template <> int C<char>::template operator-(int) { return 0; } // expected-error {{expected unqualified-id}}

template <class T> struct D {
  template <class U> int operator<(U) { return 1; }
};
// Maximal munch lexes `<<` as a single token (`operator<<`), not `<` + `<`.
template int D<int>::template operator<<int>(int);         // expected-error {{expected unqualified-id}}

namespace N {
  int operator""_y(unsigned long long);
}
int N::template operator""_y(unsigned long long) { return 0; } // expected-error {{expected unqualified-id}}
