// The initializers of use-array-new-unbuilt{,-pch,-module,-module-image}-run.cpp.
// A list has a value for each element at some uses and leaves elements out
// at others; the default constructor is instantiated only for the latter.
constexpr int line(int l = __builtin_LINE()) { return l; }
// `built` counts the constructors that run, `gone` the destructors.
inline int built, gone;
struct Some {
  int v;
  template <class T = int> Some() : v(5) { ++built; }
  Some(int x) : v(x) { ++built; }
  ~Some() { ++gone; }
};
struct Never {
  int v;
  template <class T = int> Never() : v(5) { static_assert(sizeof(T) < 0); }
  Never(int x) : v(x) { ++built; }
  ~Never() { ++gone; }
};
struct Member { Never n; int w = 6; };
template <class T> int two(T *p) { int r = p[0].v * 10 + p[1].v; delete[] p; return r; }
template <class T> int four(T *p) {
  int r = p[0].v * 1000 + p[1].v * 100 + p[2].v * 10 + p[3].v;
  delete[] p;
  return r;
}
// The bound is 2 where the initializer is written and for a use on a line
// from 1000 to 1999, and 4 for a use after them.
#define NEW(T, ...) new T[line() < 2000 ? 2 : 4] __VA_ARGS__
struct SomeUses { Some *list = NEW(Some, {1, 2}); };
struct NeverUses { Never *list = NEW(Never, {1, 2}); };
struct MemberUses { Member *list = NEW(Member, {{1}, {2}}); };
inline Some *some(Some *p = NEW(Some, {1, 2})) { return p; }
inline Never *never(Never *p = NEW(Never, {1, 2})) { return p; }
// Two lists of one class, one of which leaves elements out.
struct BothUses {
  Some *full = NEW(Some, {1, 2}), *part = new Some[line() < 2000 ? 4 : 3]{1, 2};
};
