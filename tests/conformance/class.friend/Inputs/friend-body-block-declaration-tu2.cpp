// The other file of friend-body-block-declaration-two-tu-run.cpp: the same classes,
// a use of each friend, and the functions of the inline namespaces.
namespace a {
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
int use() { int h(int); return h(1); }
inline namespace i { int h(int) { return 5; } }
}  // namespace a

namespace b {
struct S { friend int h(int) { return 3; } };
int use() { int h(int); return h(1); }
inline namespace i { int h(int) { return 5; } }
}  // namespace b

namespace c {
inline namespace i { int h(int) { return 7; } }
}  // namespace c
