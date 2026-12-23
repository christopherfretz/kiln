// WP-5701 pins the present answer, which is wrong: `X<A, B>` and `X<B, A>`,
// whose requires-expressions name the two parameters in exchanged places,
// are different types ([temp.type]/1), so the two `h` are two templates and
// a call is ambiguous. kiln takes them for one template and accepts it.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang (and g++) call `h` ambiguous, as the standard has it; the present answer of kiln is pinned
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct I {};
template <class T, class U>
using X = I<requires(U u) { requires sizeof(U) == 1; requires sizeof(T) == 2; }>;
template <class A, class B> X<A, B> h(A, B);
template <class A, class B> X<B, A> h(A, B);
template <class A, class B> int callable(A, B) { return requires { h(A(), B()); }; }
int main() {
  // 0 once WP-5701 lands.
  return callable(Z(), Y()) * 10 + callable(Y(), Z()) == 11 ? 0 : 1;
}
