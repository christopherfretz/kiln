// [dcl.init.list]/3.9: a mixed requirement, of which only a part depends on a
// template parameter, with a list that names a global variable or a constant.
// kiln keeps that part as the definition formed it and the requirement is
// true; clang forms it again and its warning about the braces makes the
// requirement false. See template-requirement-braces-mixed-run.cpp for
// the corresponding local variables (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ skip(clang): clang substitutes the list again and says 0 0 0
//@ stdout: 1 1 1
extern "C" int printf(const char *, ...);
int i = 1;
int g(int, int);
template <class T> concept Global = requires(T t) { g(t, int{{i}}); };
template <class T> concept Constant = requires(T t) { g(t, int{{1}}); };
template <class T> bool in_function(T t) { return requires { g(t, int{{i}}); }; }
int main() { printf("%d %d %d\n", Global<int>, Constant<int>, in_function(1)); }
