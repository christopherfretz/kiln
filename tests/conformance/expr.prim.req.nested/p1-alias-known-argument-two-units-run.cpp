// [temp.over.link]/5, [basic.def.odr]: `h` here and `h` in the other unit
// differ in the first argument of the alias template, so they are two
// functions, and the linker must not merge them: the mangled names show the
// argument (WP-5771).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2
//@ unit: Inputs/alias-known-argument-other.cpp
//@ skip(clang): clang 22 gives the two one name, clang 19 cannot mangle them
extern "C" int printf(const char *, ...);
struct X {};
template <class T, class U> using Size = char[requires { requires sizeof(T) == 1 && sizeof(U) == 4; } ? 1 : 2];
template <class V> int h(Size<X, V> *, V) { return 1; }
int other();
int main() {
  char one[1];
  int a = h(&one, 1), b = other();
  printf("%d %d\n", a, b);
}
