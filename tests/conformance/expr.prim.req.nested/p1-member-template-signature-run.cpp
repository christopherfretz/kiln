// [temp.mem], [temp.over.link]/5, [temp.expl.spec]: in the declared type of a
// member function template of a class template, the arguments of the class are
// substituted into a nested requirement although the parameters of the member
// stay: the mangled name shows the result, and an explicit specialization is
// matched against it (WP-5771).
//@ expect: run
//@ std: c++20
//@ stdout: 1 0 1 0 1 1 9
extern "C" int printf(const char *, ...);
struct X {};
template <bool V> struct B { static constexpr bool v = V; };
template <class T> constexpr bool no() { return false; }
template <class T> struct Two {
  template <class U> B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> f(U) { return {}; }
};
template <class T> struct Call {
  template <class U> B<requires { requires no<T>() || sizeof(U) == 4; }> f(U) { return {}; }
};
template <class T> struct Special {
  template <class U> B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> f(U);
};
template <> template <class U>
B<requires { requires sizeof(X) == 1 && sizeof(U) == 4; }> Special<X>::f(U) { return {}; }

B<true> a() __asm__("_ZN3TwoI1XE1fIiEE1BIXrqQaaeqLm1ELi1EeqstT_Li4EEEES4_");
B<false> b() __asm__("_ZN3TwoIiE1fIiEE1BIXrqQaaeqLm4ELi1EeqstT_Li4EEEES3_");

int main() {
  printf("%d %d ", Two<X>().f(1).v, Two<int>().f(1).v);
  printf("%d %d ", Call<X>().f(1).v, Call<X>().f('a').v);
  printf("%d %d ", Call<int>().f(1).v, Special<X>().f(1).v);
  a(), b();
  printf("9\n");
}
