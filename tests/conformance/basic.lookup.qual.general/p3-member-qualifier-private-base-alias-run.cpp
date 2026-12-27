// [class.access.base]/4, [class.mfct.non.static]/2: `A` is a public alias of a private
// base of `X`, so `this->A::m()` converts `this` to an inaccessible base and is an error;
// clang 19 and 22 and g++ 13, 14 and 16.1 reject it. kiln accepts it when `A` is found in
// the instantiation: known gap, WP-6262 (WP-5817).
//@ expect: run
//@ skip(clang): clang 19 and 22 say "cannot cast 'C<X>' to its private base class 'B1'"
//@ stdout: 3
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 3; } };
class X : B1 { public: using A = B1; };
template <class T> struct C : T { int f() { return this->A::m(); } };
int main() { printf("%d\n", C<X>().f()); }
