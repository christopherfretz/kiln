//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 leave the specializations undefined (a link error)
// WP-5674: [basic.def]/2: the out-of-class declaration of a static data member
// is its definition, that of a partial specialization first declared there
// too: without an initializer it default-initializes the specialization.
// clang takes it for a declaration.
extern "C" [[noreturn]] void _Exit(int);
int made, gone;
struct C { int id; C() : id(7) { ++made; } ~C() { ++gone; } };
struct K { int id; constexpr K() : id(5) {} };
struct Plain { int a; };
struct M {
  template<class T> static T m;
  template<class T> static T array[2];
};
template<class U> struct S { template<class T> static T m; };
template<class T> T M::m<T *>;
template<class T> T M::array<T *>[2];
template<class U> template<class T> T S<U>::m<T *>;
[[gnu::destructor]] static void balanced() { if (made != gone) _Exit(50); }
int main() {
  if (M::m<C *>.id != 7 || M::m<K *>.id != 5 || M::m<int *> != 0 || M::m<Plain *>.a != 0) return 2;
  if (M::array<C *>[1].id != 7 || M::array<K *>[1].id != 5) return 3;
  if (S<int>::m<C *>.id != 7 || S<int>::m<K *>.id != 5) return 4;
  return made == 4 ? 0 : 5;
}
