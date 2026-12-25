//@ expect: run
//@ std: c++20
//@ stdout: 4 11 13 21 22 31 32 33 41 42 51 52 1 2 3 | 12 | main
// WP-6511: the order of all starts, as with clang 19 and 22. What a unit can
// share with another one (`inline`, an instantiation) has an initializer of its
// own and starts first, the ordinary variables 1, 2, 3 and 12 follow in one go,
// each in the order written. Among the first, an implicit instantiation of a
// variable that is not constant follows the ones that are written out (4, 11, 13),
// in the order of the first use, after what its initializer reads. The standard
// leaves its place open ([basic.start.dynamic]/1); g++ has another one.
extern "C" int printf(const char *, ...);
int e(int i, const char *after = "") { return printf("%d %s", i, after), i; }
inline int ordinary_inline = e(4);
int ordinary1 = e(1);

// Named in the reversed order, only for the type.
template <int I> inline auto reversed = e(I);
using Named = decltype(reversed<22> + reversed<21>);
int use21() { return reversed<21>; }
int use22() { return reversed<22>; }

// The reader is named first.
template <int I> inline auto read = e(I);
template <int I> inline auto reader = read<I - 1> + e(I);
using NamedReader = decltype(reader<32>);
int use32() { return reader<32>; }
template <class T> struct S {
  static inline auto member = e(33);
};
int use_member() { return S<int>::member; }

// Written and deduced types in one queue.
template <int I> inline int written = e(I);
int use41() { return written<41> + reversed<42>; }

int ordinary2 = e(2);
int ordinary3 = e(3, "| ");

template <> inline auto reversed<11> = e(11);
template <> auto read<12> = e(12);
template int reversed<13>;
int separator = (printf("| "), 0);

// Used only by a function that nothing calls.
inline int not_called() { return reversed<51>; }
template <class T> int instantiated() { return read<52>; }
int use52() { return instantiated<int>(); }

int main() { printf("main\n"); }
