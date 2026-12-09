// [temp.names]/5: -Werror=template-in-declaration-name promotes the
// default-on extension warning to an error.
//@ verify
//@ args: -Werror=template-in-declaration-name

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
