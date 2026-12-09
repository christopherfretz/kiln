// [temp.names]/5: -Wtemplate-in-declaration-name is an ExtWarn, so
// -pedantic-errors promotes it to an error (unlike regular warnings).
//@ verify
//@ args: -pedantic-errors

template <class T>
struct A {
  template <class U>
  int f(U);
};

template <>
template <>
int A<int>::template f<int>(int) { // expected-error {{'template' cannot be used after a declarative nested name specifier}}
  return 2;
}
