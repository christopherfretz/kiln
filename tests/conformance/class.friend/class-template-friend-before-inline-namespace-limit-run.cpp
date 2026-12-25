//@ expect: run
//@ skip(clang): clang calls `h` of a, b and c in `late` too and prints 3 3 3 3 3 3
//@ stdout: 3 5 3 5 3 5\n
// [dcl.meaning.general]/3.5, [namespace.memdef]/3: a limit. The friend defines
// `a::h`, and the block-scope declaration in `late` declares that one too. kiln
// takes the later `a::i::h` there, as it does without the friend: the 5s are its
// own. GCC and clang call `a::h`. Before WP-5751 kiln emitted no friend's body for
// a call in front of the friend (`early`), and the program did not link. WP-6270.
extern "C" int printf(const char *, ...);

namespace a {
template <class T> int early(T) { int h(int); return h(1); }
template int early(int);
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
template <class T> int late(T) { int h(int); return h(1); }
inline namespace i { int h(int) { return 5; } }
}  // namespace a

namespace b {
struct M { template <class T> int early(T) { int h(int); return h(1); } };
template int M::early(int);
template <class T> int late(T) { int h(int); return h(1); }
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
inline namespace i { int h(int) { return 5; } }
}  // namespace b

namespace c {
template <class T> int early(T) { int h(int); return h(1); }
template int early(int);
struct S { friend int h(int) { return 3; } };
template <class T> int late(T) { int h(int); return h(1); }
inline namespace i { int h(int) { return 5; } }
}  // namespace c

int main() {
  printf("%d %d ", a::early(0), a::late(0));
  printf("%d %d ", b::M().early(0), b::late(0));
  printf("%d %d\n", c::early(0), c::late(0));
}
