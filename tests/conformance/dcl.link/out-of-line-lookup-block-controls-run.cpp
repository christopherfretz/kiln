// [dcl.link]/5, [basic.lookup.unqual], [temp.local]/8: lookups past a linkage
// specification that give the same result whether or not it were a scope:
// friends, members and initializers defined in the class, a name the
// enclosing namespace holds itself, a name of the using-directive's namespace
// hidden by a nearer namespace, and the template parameters of an out-of-line
// definition, which hide the members of the namespaces around the class, a
// block between two of them included (WP-5997).
//@ expect: run
//@ std: c++20

namespace M { inline int g(double) { return 2; } }
extern "C++" {
inline int g(int) { return 1; }
}
using namespace M;
extern "C++" {
struct S {
  friend int friend_in_class(S) { return g(1.5); }
  friend int friend_outside(S);
  int in_class(int a = g(1.5)) { return a; }
  int m = g(1.5);
};
}
int friend_outside(S) { return g(1.5); }

extern "C++" {
struct L { int f(); };
inline int later(int) { return 1; }
}
inline int later(double) { return 2; }
int L::f() { return later(1.5); }

// The directive's names appear in the namespace that encloses both it and
// `M`: `N::g` hides them.
namespace N {
extern "C++" {
struct S { int f(); };
inline int g(int) { return 2; }
}
using namespace M;
}
int N::S::f() { return g(1.5); }

// The template parameter `T` hides a class `T` of either namespace.
namespace P {
struct T { char c[9]; };
extern "C++" {
struct U { char c[9]; };
namespace I {
struct T { char c[9]; };
template <class> struct S { int f(); int h(); };
}
}
}
template <class T> int P::I::S<T>::f() { return sizeof(T); }
template <class U> int P::I::S<U>::h() { return sizeof(U); }

namespace Q {
extern "C++" {
struct T { char c[9]; };
template <class> struct S { int f(); };
}
}
template <class T> int Q::S<T>::f() { return sizeof(T); }

int main() {
  int n = 0;
  char two[2];
  using Two = char[2];
  int r[] = {friend_in_class(S()), friend_outside(S()), S().in_class(), S().m,
             L().f(), N::S().f(), P::I::S<Two>().f(), P::I::S<Two>().h(),
             Q::S<Two>().f(), int(sizeof two)};
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
