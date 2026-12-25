//@ expect: run
//@ std: c++20
//@ stdout: 3 3 3 3
//@ skip(clang): clang 19/22 print 1 3 1 3, see below
// WP-6511: `z` reads `w`, which another function uses again. clang 19/22 then
// give `w`, whose own initializer calls nothing, the place of the last use if its
// type is deduced: `z` starts first and reads 0. With a written type `z` reads 2
// there too, as with g++ 14 and 16 in both. The standard leaves the order open
// ([basic.start.dynamic]/1); kiln starts `w` once, before `z`
// (docs/status/deviations.md).
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> inline auto v = e(1);
template <class T> inline auto w = v<T> + 1;
template <class T> inline auto z = w<T> + 1;
int deduced() { return z<int>; }
int deduced_again() { return w<int>; }

template <class T> inline int vi = e(1);
template <class T> inline int wi = vi<T> + 1;
template <class T> inline int zi = wi<T> + 1;
int written() { return zi<int>; }
int written_again() { return wi<int>; }

// The other use is in the same function, or only in one that nothing calls.
int one_function() { return z<char> + 0 * w<char>; }
int before() { return w<long> * 0 + z<long>; }

int main() { printf("%d %d %d %d\n", deduced(), written(), one_function(), before()); }
