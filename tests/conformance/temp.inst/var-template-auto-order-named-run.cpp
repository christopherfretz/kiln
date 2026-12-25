//@ expect: run
//@ std: c++20
//@ stdout: 0 0 0
// WP-6004: 0 with clang 19/22, 1 with g++ 14/16.1 and with kiln before: the order is unspecified ([basic.start.dynamic]/1).
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <int I> inline auto v = e(1);
template <int I> inline const auto deduced = v<I>;
template <int I> inline const int written = v<I>;

// What the reader reads is named before it, only for its type.
using N1 = decltype(v<1>);
using N2 = decltype(v<2>);
int reads_deduced() { return deduced<1>; }
int reads_written() { return written<2>; }

// A template that is never instantiated names the reader first.
template <class T> int never() { return written<3>; }
int reads_named() { return written<3>; }

int main() { printf("%d %d %d\n", reads_deduced(), reads_written(), reads_named()); }
