//@ expect: run
//@ skip(clang): clang names the namespace's own `h` in `late` and prints 3 3 3 3 5 5
//@ unit: Inputs/friend-body-block-declaration-tu2.cpp
//@ stdout: 3 5 3 5 5 7\n
// [basic.def.odr]/1, [temp.inst]/3: a block-scope declaration defines nothing. In
// the template `late` it declares `a::h`, its instance redeclares `a::i::h` (a
// limit, docs/status/deviations.md). The instance took the body of `a::h`, of a
// friend or of the namespace's own function, for its `a::i::h`: a second, strong
// definition beside the one in the other file. WP-6270; a, with a class template,
// linked at -O0 before WP-5751, b and c did not. The second value of each pair (5, 5
// and 7) is kiln's own, a call of `a::i::h`; clang and GCC call `a::h` and print
// 3 3 3 3 5 5. The same at -O2:
// friend-body-block-declaration-two-tu-O2-run.cpp.
extern "C" int printf(const char *, ...);

namespace a {
template <class T> int early(T) { int h(int); return h(1); }
template int early(int);
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
template <class T> int late(T) { int h(int); return h(1); }
inline namespace i { int h(int); }
}  // namespace a

namespace b {
template <class T> int early(T) { int h(int); return h(1); }
template int early(int);
struct S { friend int h(int) { return 3; } };
template <class T> int late(T) { int h(int); return h(1); }
inline namespace i { int h(int); }
}  // namespace b

namespace c {
int h(int) { return 5; }
int own() { return h(1); }
template <class T> int late(T) { int h(int); return h(1); }
inline namespace i { int h(int); }
}  // namespace c

int main() {
  printf("%d %d ", a::early(0), a::late(0));
  printf("%d %d ", b::early(0), b::late(0));
  printf("%d %d\n", c::own(), c::late(0));
}
