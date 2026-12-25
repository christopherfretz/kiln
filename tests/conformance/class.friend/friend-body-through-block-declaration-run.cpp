//@ expect: run
//@ stdout: 3 3 3 4 4
// [temp.inst]/4, [basic.def.odr]/11: a friend's body that is needed only through a
// block-scope declaration is emitted, of a class and of a class template, from a
// function template, a member and a generic lambda. The instance of such a declaration
// brings no body of its own (WP-6270); the friend's is found by the entity.
extern "C" int printf(const char *, ...);

namespace a {
struct P { friend int h(int) { return 3; } };
template <class T> int late(T) { int h(int); return h(1); }
template <class T> struct Q {
  int m() { int h(int); return h(1); }
  int l() { return [](auto) { int h(int); return h(1); }(1); }
};
}  // namespace a

namespace b {
template <class T> struct S { friend int g(int) { return 4; } };
template <class T> int late(T) { int g(int); return g(1); }
template struct S<int>;
template <class T> struct Q { int m() { int g(int); return g(1); } };
}  // namespace b

int main() {
  a::Q<int> q;
  printf("%d %d %d ", a::late(1), q.m(), q.l());
  printf("%d %d\n", b::late(1), b::Q<int>().m());
}
