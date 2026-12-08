// [temp.names]/5: -Wno-template-in-declaration-name silences the warning.
//@ verify
//@ args: -Wno-template-in-declaration-name
// expected-no-diagnostics

template <class T>
struct A {
  template <class U>
  int f(U);
  template <class U>
  static int v;
  template <class U>
  struct Inner {};
};

template <>
template <>
int A<int>::template f<int>(int) {
  return 2;
}

template <>
template <>
int A<int>::template v<int> = 2;

template <>
template <>
struct A<int>::template Inner<int> {};
