// [temp.over.link]/5, [basic.def.odr]: a nested requirement in a member alias
// template that names the class's parameter through a member of the class: `h`
// here and `h` in the other unit are two functions and have two mangled names,
// as the constant is substituted with the class (WP-5771).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2
//@ unit: Inputs/partial-other.cpp
//@ skip(clang): clang 19 cannot mangle them
extern "C" int printf(const char *, ...);
struct X {};
struct Y { char c[2]; };
template <bool> struct B {};
template <class T, class W> struct M {
  static constexpr int n = sizeof(W);
  template <class U> using A = B<requires { requires sizeof(T) == 1 && n == 1 && sizeof(U) == 4; }>;
};
template <class V> int h(typename M<X, X>::template A<V> *, V) { return 1; }
int other();
int main() {
  int a = h((B<true> *)nullptr, 1), b = other();
  printf("%d %d\n", a, b);
}
