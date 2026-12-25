// [temp.alias]/2, [temp.type]/1: an alias template named with a dependent
// argument, whose nested requirement waits for that argument: two such types
// that differ in the argument already known are two types, and overloads on
// them have two mangled names. clang 19 and 22 take them for one and reject;
// GCC 14 and 16.1 give the overloads one symbol, which the assembler refuses (WP-5771).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 1 2
//@ skip(clang): takes the two types for one
extern "C" int printf(const char *, ...);
struct X {};
template <class T, class U> using Size = char[requires { requires sizeof(T) == 1 && sizeof(U) == 4; } ? 1 : 2];
template <class V> struct E {
  static constexpr int f(Size<X, V> *) { return 1; }
  static constexpr int f(Size<int, V> *) { return 2; }
};
template <class V> constexpr int h(Size<X, V> *, V) { return 1; }
template <class V> constexpr int h(Size<int, V> *, V) { return 2; }

int main() {
  char one[1], two[2];
  printf("%d %d %d %d\n", E<int>::f(&one), E<int>::f(&two), h(&one, 1), h(&two, 1));
}
