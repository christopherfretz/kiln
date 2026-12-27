//@ expect: run
//@ std: c++20
// WP-5674: [temp.inst]/7, [temp.point]/7: a static data member template used
// before its out-of-class definition, which has no initializer, is defined
// at the end of the translation unit and default-initialized there. The
// constructor was not called when the type depends on the arguments, so
// every `id` read 0.
extern "C" [[noreturn]] void _Exit(int);
int made, gone;
struct D { int id; D() : id(7) { ++made; } ~D() { ++gone; } };
template<class T> struct Pair { T a, b; };
struct M {
  template<class T> static T m;
  template<class T> static Pair<T> p;
  template<class T> static T a[2];
  template<class T> static inline T in;
  template<int I> static int i;
  template<class T> static T twice;
  template<class T> static T unused;
};
template<class U> struct C {
  static U m;
  template<class T> static T t;
};
int before() {
  return M::m<D>.id + M::p<D>.b.id + M::a<D>[1].id + M::in<D>.id + M::m<int> + M::p<int>.a + M::i<1> + C<D>::m.id + C<int>::t<D>.id;
}
int first() { return M::twice<D>.id++; }
// Named only: neither constructed nor destroyed.
unsigned long named = sizeof(M::unused<D>);
template<class T> T M::m;
template<class T> Pair<T> M::p;
template<class T> T M::a[2];
template<int I> int M::i;
template<class T> T M::twice;
template<class T> T M::unused;
template<class U> U C<U>::m;
template<class U> template<class T> T C<U>::t;
int second() { return M::twice<D>.id; }
[[gnu::destructor]] static void balanced() { if (made != gone) _Exit(50); }
int main() {
  if (before() != 42) return 1;
  // One object: the second use sees what the first one wrote.
  if (first() != 7 || second() != 8) return 2;
  // m, p.a, p.b, a[0], a[1], in, twice, C::m, C::t.
  return made == 9 ? 0 : 3;
}
