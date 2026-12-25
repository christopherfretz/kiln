// [dcl.fct.default]/4: two blocks of an instantiated body each give their own
// default argument, or only one of them gives one. No declaration of the
// functions precedes the instantiations. clang rejects each function below:
// an ambiguous call for the two named so, where it takes the default (8) of
// the other scope, and "redefinition of default argument" for the others,
// also for `under_if`, whose block gives none. GCC agrees with kiln. See
// docs/status/deviations.md.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 use the default arguments of the first block for the others
//@ stdout: 2 2 2 2 2 3 50 50
extern "C" int printf(const char *, ...);
template <class T> int sibling() { { int e1(T = 1); } { int e1(T = 2); return e1(); } }
template <class T> int nested() { int e2(T = 1); { int e2(T = 2); return e2(); } }
template <class T> struct Class {
  int member() { { int e3(T = 1); } { int e3(T = 2); return e3(); } }
};
template <class T> int plain() { { int e4(int = 1); } { int e4(int = 2); return e4(); } }
template <class T> int under_if(T n) { if (int e8(T = 1); n) { int e8(T); return e8(3); } return 0; }
template <class T> int ambiguous() { { int e6(T, T = 8); } { int e6(T, T); int e6(T); return e6(T(0)); } }
int e7(int, int b) { return b; }
int e7(int) { return 50; }
int ambiguous_if(int n) { if (int e7(int, int = 8); n) { int e7(int, int); int e7(int); return e7(0); } return 0; }
template int sibling<int>();
template int nested<int>();
template struct Class<int>;
template int plain<int>();
template int under_if<int>(int);
template int ambiguous<int>();
auto generic = [](auto a) { using T = decltype(a); { int e5(T = 1); } { int e5(T = 2); return e5(); } };

int main() {
  printf("%d %d %d %d %d %d ", sibling<int>(), nested<int>(), Class<int>().member(), plain<int>(), generic(0), under_if(1));
  printf("%d %d\n", ambiguous<int>(), ambiguous_if(1));
}

int e1(int a) { return a; }
int e2(int a) { return a; }
int e3(int a) { return a; }
int e4(int a) { return a; }
int e5(int a) { return a; }
int e6(int, int b) { return b; }
int e6(int) { return 50; }
int e8(int a) { return a; }
