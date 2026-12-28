// Second translation unit for block-extern-friend-body-two-tu-run.cpp.
namespace a {
template <class T> struct S { friend int h(int) { return 3; } };
template struct S<int>;
int h(int);
int use() { return h(0); }
inline namespace i { int h(int) { return 5; } }
}
