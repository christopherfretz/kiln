// [temp.mem], [temp.over.link]/5, [expr.prim.req.nested]: the mangled name of
// a member function template on a member alias template whose requirement names
// the class's parameter and its own. The arguments of the class are
// substituted operand by operand, a skipped operand is left out together with
// its operator, and what is left is not decided before the alias's own
// argument is known (WP-6495). The names are clang 22's; clang 19 cannot
// mangle them.
//@ expect: run
//@ std: c++20
//@ stdout: 111011111 01101000 10 01
//@ skip(clang): clang 19 cannot mangle these requirements
extern "C" int printf(const char *, ...);
struct X { static constexpr int n = 1; };
template <bool V> struct B { static constexpr bool v = V; };
template <class T> constexpr bool yes() { return true; }
template <class T> constexpr bool no() { return false; }
template <class T> constexpr bool var = true;
template <class T> struct Tr { static constexpr bool value = true; };
template <class T> struct M {
  template <class U> using A1 = B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }>;
  template <class U> using A2 = B<requires { requires sizeof(T) == 1 || sizeof(U) == 4; }>;
  template <class U> using A3 = B<requires { requires yes<T>() || sizeof(U) == 4; }>;
  template <class U> using A4 = B<requires { requires no<T>() && sizeof(U) == 4; }>;
  template <class U> using A5 = B<requires { requires var<T> && Tr<T>::value && sizeof(U) == 4; }>;
  template <class U> using A6 = B<requires { requires sizeof(U) == 4 && sizeof(T) == 1; }>;
  template <class U> using A7 = B<requires { requires sizeof(T) == 1 && sizeof(U) == 4 && yes<T>(); }>;
  template <class U> using A8 = B<requires { requires sizeof(U) == sizeof(T) * 4; }>;
  template <class U> using A9 = B<requires { requires sizeof(T) == 1; requires sizeof(U) == 4; }>;
  template <class U> using R = B<requires(U u) { requires sizeof(T) == 4 && sizeof(u) == 8; }>;
  template <class... U> using P = B<requires { requires ((sizeof(U) == 4) && ...) && sizeof(T) == 1; }>;
  template <class U> static A1<U> f1(U) { return {}; }
  template <class U> static A2<U> f2(U) { return {}; }
  template <class U> static A3<U> f3(U) { return {}; }
  template <class U> static A4<U> f4(U) { return {}; }
  template <class U> static A5<U> f5(U) { return {}; }
  template <class U> static A6<U> f6(U) { return {}; }
  template <class U> static A7<U> f7(U) { return {}; }
  template <class U> static A8<U> f8(U) { return {}; }
  template <class U> static A9<U> f9(U) { return {}; }
  template <class V, class U> static R<U *> r(V, U) { return {}; }
  template <class... U> static P<U...> p(U...) { return {}; }
};
void n1() __asm__("_ZN1MI1XE2f1IiEE1BIXrqQaaeqLm1ELi1EeqstT_Li4EEEES4_");
void n2() __asm__("_ZN1MI1XE2f2IiEE1BIXrqQeqLm1ELi1EEEET_");
void n3() __asm__("_ZN1MI1XE2f3IiEE1BIXrqQclL_Z3yesIS0_EbvEEEEET_");
void n4() __asm__("_ZN1MI1XE2f4IiEE1BIXrqQclL_Z2noIS0_EbvEEEEET_");
void n5() __asm__("_ZN1MI1XE2f5IiEE1BIXrqQaaaaL_Z3varIS0_EEL_ZN2TrIS0_E5valueEEeqstT_Li4EEEES7_");
void n6() __asm__("_ZN1MI1XE2f6IiEE1BIXrqQaaeqstT_Li4EeqLm1ELi1EEEES4_");
void n7() __asm__("_ZN1MI1XE2f7IiEE1BIXrqQaaaaeqLm1ELi1EeqstT_Li4EclL_Z3yesIS0_EbvEEEEES4_");
void n8() __asm__("_ZN1MI1XE2f8IiEE1BIXrqQeqstT_mlLm1ELi4EEEES4_");
void n9() __asm__("_ZN1MI1XE2f9IiEE1BIXrqQeqLm1ELi1EQeqstT_Li4EEEES4_");
void n10() __asm__("_ZN1MIiE2f1IiEE1BIXrqQeqLm4ELi1EEEET_");
void n11() __asm__("_ZN1MIiE2f2IiEE1BIXrqQooeqLm4ELi1EeqstT_Li4EEEES3_");
void n12() __asm__("_ZN1MIiE2f3IiEE1BIXrqQclL_Z3yesIiEbvEEEEET_");
void n13() __asm__("_ZN1MIiE2f4IiEE1BIXrqQclL_Z2noIiEbvEEEEET_");
void n14() __asm__("_ZN1MIiE2f5IiEE1BIXrqQaaaaL_Z3varIiEEL_ZN2TrIiE5valueEEeqstT_Li4EEEES6_");
void n15() __asm__("_ZN1MIiE2f6IiEE1BIXrqQaaeqstT_Li4EeqLm4ELi1EEEES3_");
void n16() __asm__("_ZN1MIiE2f7IiEE1BIXrqQeqLm4ELi1EEEET_");
void n17() __asm__("_ZN1MIiE2f8IiEE1BIXrqQeqstT_mlLm4ELi4EEEES3_");
void n18() __asm__("_ZN1MI1XE1pIJiiEEE1BIXrqQaafraaeqstT_Li4EeqLm1ELi1EEEEDpS4_");
void n19() __asm__("_ZN1MIiE1pIJiiEEE1BIXrqQaafraaeqstT_Li4EeqLm4ELi1EEEEDpS3_");
void n20() __asm__("_ZN1MI1XE1rIciEE1BIXrQPT0__QeqLm1ELi4EEEET_S4_");
void n21() __asm__("_ZN1MIiE1rIciEE1BIXrQPT0__QaaeqLm4ELi4EeqszfL0p_Li8EEEET_S3_");
int main() {
  printf("%d%d%d%d%d%d%d%d%d %d%d%d%d%d%d%d%d %d%d %d%d\n",
    M<X>::f1(1).v, M<X>::f2(1).v, M<X>::f3(1).v, M<X>::f4(1).v, M<X>::f5(1).v, M<X>::f6(1).v, M<X>::f7(1).v, M<X>::f8(1).v, M<X>::f9(1).v,
    M<int>::f1(1).v, M<int>::f2(1).v, M<int>::f3(1).v, M<int>::f4(1).v, M<int>::f5(1).v, M<int>::f6(1).v, M<int>::f7(1).v, M<int>::f8(1).v,
    M<X>::p(1, 2).v, M<int>::p(1, 2).v,
    M<X>::r('a', 1).v, M<int>::r('a', 1).v);
  n1(), n2(), n3(), n4(), n5(), n6(), n7(), n8(),
  n9(), n10(), n11(), n12(), n13(), n14(), n15(), n16(),
  n17(), n18(), n19(), n20(), n21();
}
