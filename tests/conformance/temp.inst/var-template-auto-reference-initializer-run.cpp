//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 main 1 2 3
// WP-6004: the initializer of one variable template specialization with a
// placeholder type reads another one, a reference: that one is started first.
// `copy`: before, the reference was null there and the program crashed.
// `alias`: the reference is named before, only for its type.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <int I> inline const auto &reference = e(I);
template <int I> inline auto copy = reference<I>;
int one() { return copy<1>; }
template <int I> inline const auto &alias = reference<I>;
using Named = decltype(reference<2>);
int two() { return alias<2>; }
template <int I> inline const auto value = e(I);
template <int I> inline auto of_value = value<I>;
int three() { return of_value<3>; }
int main() { printf("main %d %d %d\n", one(), two(), three()); }
