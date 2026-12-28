// [expr.prim.req.type], [temp.arg.nontype]. The braced template argument
// is checked at substitution. Its extra braces must fail the requirement
// even though the element is a constant (WP-6441).
//@ expect: run
//@ std: c++26
//@ args: -w
//@ stdout: 0
extern "C" int printf(const char *, ...);
template <class T, T N> struct X {};
template <class T> concept K = requires { typename X<T, {{1}}>; };
int main() { printf("%d\n", K<int>); }
