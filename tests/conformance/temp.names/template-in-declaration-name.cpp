// [temp.names]/5: 'template' cannot be used in or after a declarative
// nested-name-specifier (-Wtemplate-in-declaration-name, default-on ExtWarn).
// Friends, explicit instantiations, and type references are exempt.
//@ verify

template <class T>
struct A {
  template <class U>
  int f(U) {
    return 1;
  }
  template <class U>
  static int v;
  template <class U>
  struct Inner {
    void foo();
    template <class V>
    void bar(V);
    struct Sub;
  };
};

template <class T>
template <class U>
int A<T>::v = 1;

template <>
template <>
int A<int>::template f<int>(int) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 2;
}

template <>
template <>
int A<int>::template v<int> = 2; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

template <class T>
template <class U>
int A<T>::template v<U*> = 3; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

template <>
template <>
struct A<int>::template Inner<int> {}; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

template <class T>
template <class U>
struct A<T>::template Inner<U*> {}; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

template <class T>
template <class U>
void A<T>::template Inner<U>::foo() {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

template <>
template <>
template <>
void A<char>::template Inner<int>::template bar<int>(int) {} // expected-warning 2 {{'template' cannot be used after a declarative nested name specifier}}

template <class T>
template <class U>
struct A<T>::template Inner<U>::Sub {}; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

namespace N {
template <class T>
int g(T) {
  return 0;
}
} // namespace N

template <>
int N::template g<int>(int) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 1;
}

struct S {
  template <class T>
  void operator+(T);
  template <class T>
  void operator()(T);
  template <class T>
  void operator[](T);
  template <class T>
  static void* operator new(decltype(sizeof(0)), T);
  template <class T>
  static void* operator new[](decltype(sizeof(0)), T);
  template <class T>
  static void operator delete(void*, T) noexcept;
  template <class T>
  static void operator delete[](void*, T) noexcept;
  template <class T>
  int operator->*(T);
  template <class T>
  int operator co_await();
};

int op_alloc_buf;
template <>
void S::template operator+<int>(int) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
void S::template operator()<int>(int) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
void S::template operator[]<int>(int) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
void* S::template operator new<int>(decltype(sizeof(0)), int) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return &op_alloc_buf;
}
template <>
void* S::template operator new[]<int>(decltype(sizeof(0)), int) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return &op_alloc_buf;
}
template <>
void S::template operator delete<int>(void*, int) noexcept {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
void S::template operator delete[]<int>(void*, int) noexcept {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
int S::template operator->*<int>(int) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 0;
}
template <>
int S::template operator co_await<int>() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 0;
}

// Parenthesized declarators with `template` after the nested-name-specifier.
template <class T>
struct ParenHost {
  template <class U>
  int f(U);
  template <class U>
  int* fp(U);
  template <class U>
  static int v;
};
template <class T>
template <class U>
int ParenHost<T>::v = 0;

template <>
template <>
int (ParenHost<int>::template f<int>)(int) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 1;
}
template <>
template <>
int* (ParenHost<int>::template fp<double>)(double) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return nullptr;
}
template <>
template <>
int (ParenHost<int>::template v<int>) = 2; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

// DR482 extra-qualification takes precedence over -Wtemplate-in-declaration-name
// (only -Wextra-qualification is emitted, matching clang).
namespace DR482 {
template <class T>
void g(T);
template <>
void DR482::template g<int>(int) {} // expected-warning {{extra qualification on member 'g'}}

template <class T>
int v = 0;
template <>
int DR482::template v<int> = 1; // expected-warning {{extra qualification on member 'v'}}

template <class T>
struct X;
template <>
struct DR482::template X<int> {}; // expected-warning {{extra qualification on member 'X'}}
template <>
struct DR482::X<double> {}; // expected-warning {{extra qualification on member 'X'}}

template <class T, class U>
struct P;
template <class T>
struct DR482::template P<T, int> {}; // expected-warning {{extra qualification on member 'P'}}
template <class T>
struct DR482::P<T, double> {}; // expected-warning {{extra qualification on member 'P'}}

inline namespace In {
template <class T>
struct IX;
} // namespace In
template <>
struct In::template IX<int> {}; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
struct DR482::template IX<double> {}; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
struct DR482::IX<char> {};
inline namespace In {
template <>
struct DR482::template IX<short> {}; // expected-warning {{extra qualification on member 'IX'}}
template <>
struct DR482::IX<long> {}; // expected-warning {{extra qualification on member 'IX'}}
} // namespace In
} // namespace DR482

template <class T>
void global_g(T);
template <>
void ::template global_g<int>(int) {} // expected-warning {{extra qualification on member 'global_g'}}
template <class T>
struct GlobalX;
template <>
struct ::template GlobalX<int> {}; // expected-warning {{extra qualification on member 'GlobalX'}}
template <>
struct ::GlobalX<double> {}; // expected-warning {{extra qualification on member 'GlobalX'}}

// Pragma suppression.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wtemplate-in-declaration-name"
template <>
template <>
int A<int>::template f<double>(double) {
  return 3;
}
#pragma clang diagnostic pop

template <>
template <>
int A<int>::template f<long>(long) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 4;
}

// Negative controls: explicit instantiations, friends, and type references.
template int A<double>::template f<int>(int);
template int A<double>::template v<int>;
template struct A<double>::template Inner<int>;
template int N::template g<double>(double);

struct Befriender {
  friend int A<double>::template f<int>(int);
  friend struct A<double>::template Inner<int>;
  friend void A<double>::template Inner<int>::foo();
};

void take_type_ref(struct A<double>::template Inner<int>* p);
