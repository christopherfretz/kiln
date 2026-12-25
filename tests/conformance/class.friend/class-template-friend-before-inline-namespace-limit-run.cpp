//@ expect: run
//@ skip(clang): clang names `a::h` in both templates and prints 1 1 1
//@ stdout: 0 0 0\n
// [dcl.meaning.general]/3.5, [namespace.memdef]/3: a limit. The friend defines
// `a::h`, and the block-scope declaration in `late` declares it too: one function,
// one address, as in GCC and clang. kiln takes the later `a::i::h` in `late`, as it
// does without the friend, and emits the friend's body for it as well. None of
// this linked before WP-6270: for the friend of a class template kiln emitted
// neither function, for that of another class (namespace c) only `a::i::h`, or
// both if the friend is `used`.
extern "C" int printf(const char *, ...);

namespace a {
template <class T> void *early(T) { int h(int); return (void *)&h; }
template void *early(int);
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
template <class T> void *late(T) { int h(int); return (void *)&h; }
inline namespace i { int h(int); }
}  // namespace a

namespace b {
struct M { template <class T> void *early(T) { int h(int); return (void *)&h; } };
template void *M::early(int);
template <class T> void *late(T) { int h(int); return (void *)&h; }
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
inline namespace i { int h(int); }
}  // namespace b

namespace c {
template <class T> void *early(T) { int h(int); return (void *)&h; }
template void *early(int);
struct S { friend int h(int) { return 3; } };
template <class T> void *late(T) { int h(int); return (void *)&h; }
inline namespace i { int h(int); }
}  // namespace c

int main() {
  int a1 = a::early(0) == a::late(0), b1 = b::M().early(0) == b::late(0), c1 = c::early(0) == c::late(0);
  printf("%d %d %d\n", a1, b1, c1);
}
