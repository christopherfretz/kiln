// [temp.over.link]/5, [temp.type]/1: `X<A, B>` and `X<B, A>`, whose
// requires-expressions name the two parameters in exchanged places, are
// different types whatever the order of the requirements. The two `h` are
// two templates and a call is ambiguous.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct I {};
template <class T, class U>
using X = I<requires(U u) { requires sizeof(U) == 1; requires sizeof(T) == 2; }>;
template <class A, class B> X<A, B> h(A, B);
template <class A, class B> X<B, A> h(A, B);
template <class A, class B> int callable(A, B) { return requires { h(A(), B()); }; }
int main() { return callable(Z(), Y()) * 10 + callable(Y(), Z()); }
