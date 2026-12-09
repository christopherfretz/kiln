// [temp.names]/5, [temp.expl.spec], [class.ctor], [class.dtor]:
// qualified constructor, destructor, and conversion-function declarators after
// `template` in a nested-name-specifier are accepted (emitting only
// -Wtemplate-in-declaration-name, or silent on explicit instantiations), while
// constructor names used in type contexts still error.
//@ verify
//@ args: -std=c++20

template <class T>
struct A {
  template <class U>
  struct Inner {
    using Param = int;
    Inner();
    Inner(Param);
    ~Inner();
    template <class V>
    Inner(V);
    int f();
    template <class V>
    int g(V);
    static int v;
    operator int();
    template <class V>
    operator V*();
  };
};

// Explicit specializations of ctor, dtor, member ctor template, ordinary
// members, and conversion operators after `template` in NNS.
template <>
template <>
A<int>::template Inner<int>::Inner() {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
template <>
A<int>::template Inner<int>::Inner(Param) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
template <>
A<int>::template Inner<int>::~Inner() {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
template <>
template <>
A<int>::template Inner<int>::Inner(long) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
template <>
int A<int>::template Inner<int>::f() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 1;
}
template <>
template <>
template <>
int A<int>::template Inner<int>::g<long>(long) { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 2;
}
template <>
template <>
template <>
int A<int>::template Inner<int>::template g<short>(short) { // expected-warning 2 {{'template' cannot be used after a declarative nested name specifier}}
  return 3;
}
template <>
template <>
int A<int>::template Inner<int>::v = 4; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <>
template <>
A<int>::template Inner<int>::operator int() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 5;
}
template <>
template <>
template <>
A<int>::template Inner<int>::operator char*() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return nullptr;
}

// Unspecialized out-of-line member definitions with `template` in NNS.
template <class T>
struct B {
  template <class U>
  struct Inner {
    Inner();
    ~Inner();
    template <class V>
    Inner(V);
    int f();
    operator int();
  };
};
template <class T>
template <class U>
B<T>::template Inner<U>::Inner() {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <class T>
template <class U>
B<T>::template Inner<U>::~Inner() {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <class T>
template <class U>
template <class V>
B<T>::template Inner<U>::Inner(V) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
template <class T>
template <class U>
int B<T>::template Inner<U>::f() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 1;
}
template <class T>
template <class U>
B<T>::template Inner<U>::operator int() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 2;
}

// Explicit instantiations are exempt from -Wtemplate-in-declaration-name.
template <class T>
struct C {
  template <class U>
  struct Inner {
    Inner() {}
    ~Inner() {}
    template <class V>
    Inner(V) {}
  };
};
template C<int>::template Inner<int>::Inner();
template C<int>::template Inner<int>::~Inner();
template C<int>::template Inner<int>::Inner(long);

// Invalid constructor-name-as-type contexts must still error.
A<int>::template Inner<int>::Inner x; // expected-error {{qualified reference to 'Inner' is a constructor name rather than a type in this context}}
A<int>::Inner<int>::Inner y; // expected-error {{qualified reference to 'Inner' is a constructor name rather than a type in this context}}
void take_bad(A<int>::template Inner<int>::Inner); // expected-error {{qualified reference to 'Inner' is a constructor name rather than a type in this context}}
void take_bad2(A<int>::Inner<int>::Inner); // expected-error {{qualified reference to 'Inner' is a constructor name rather than a type in this context}}
A<int>::template Inner<int>::Inner (*bad_fn_ptr)(); // expected-error {{qualified reference to 'Inner' is a constructor name rather than a type in this context}}
A<int>::template Inner<int>::Inner (bad_paren_var); // expected-error {{qualified reference to 'Inner' is a constructor name rather than a type in this context}}
