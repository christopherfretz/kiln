// [temp.alias]/2, [temp.over.link]/5: an alias template named with a dependent
// argument in the declared type of a function template: its nested requirement
// is not substituted in part, so the skipped operand instantiates nothing
// (WP-5771).
//@ expect: run
//@ std: c++20
//@ stdout: 9
//@ skip(clang): clang 19 cannot mangle the requires-expression
extern "C" int printf(const char *, ...);
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <bool V> struct B { static constexpr bool v = V; };
template <class T> constexpr bool no() { return false; }
template <class T, class U> using Skips = B<requires { requires no<T>() && (sizeof(Bad<T>) > sizeof(U)); }>;
template <class T> struct M {
  template <class U> Skips<T, U> f(U) { return {}; }
};
template <class U> Skips<X, U> g(U) { return {}; }

int main() {
  M<X>().f(1), g(1);
  printf("9\n");
}
