// WP-5701 pins the present answer, which is wrong: `X<A, B>` and `X<B, A>`,
// whose requires-expressions name the two parameters in exchanged places,
// are different types ([temp.type]/1), so the two `h` are two templates and
// a call is ambiguous. kiln takes them for one template and accepts it.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang (and g++) call `h` ambiguous, as the standard has it; the present answer of kiln is pinned
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <bool B> struct If {};
template <> struct If<true> { using type = int; };
template <bool B> struct I {};
template <class T, class U>
using X = I<requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }>;
template <class A, class B> X<A, B> h(A, B);
template <class A, class B> X<B, A> h(A, B);
template <class A, class B> int callable(A, B) { return requires { h(A(), B()); }; }
int main() {
  // 0 once WP-5701 lands.
  return callable(Z(), Y()) * 10 + callable(Y(), Z()) == 11 ? 0 : 1;
}
