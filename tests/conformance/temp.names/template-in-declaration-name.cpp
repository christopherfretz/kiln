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
};

template <>
void S::template operator+<int>(int) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}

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
