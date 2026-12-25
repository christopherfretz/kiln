//@ expect: run
//@ std: c++20
//@ stdout: s1 s2 s3 s4 s5 s6 s7 s8 s15 s16 s17 s18 s11 s12 s13 s14 main
// WP-6004: a constant that names an `auto` variable template specialization only
// where it is not evaluated starts nothing before itself: the `auto` ones (11 to
// 18) that something uses start at the end of the unit.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("s%d ", i), i; }
template <int I> inline auto a = e(I + 10);
template <int I> inline const auto size = e(I) + int(sizeof(a<I>));
template <int I> inline const auto type = e(I) + decltype(a<I>)(4);
template <int I> inline const auto except = e(I) + int(noexcept(a<I>));
template <int I> inline const auto constraint = e(I) + int(requires { a<I>; });
template <int I> inline const auto body = e(I) + int(sizeof([] { return a<I>; }));
template <int I> inline const auto branch = e(I) + (I ? 4 : a<I>);
template <int I> inline const auto both = e(I) + (I == 0 && a<I>);
template <int I> inline const auto either = e(I) + (I != 0 || a<I>);
int f() {
  return size<1> + type<2> + except<3> + constraint<4> + body<5> + branch<6> + both<7> + either<8>;
}
int g() { return a<1> + a<2> + a<3> + a<4> + a<5> + a<6> + a<7> + a<8>; }
int main() { printf("main\n"); }
