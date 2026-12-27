// WP-5674, control: [temp.point]/7: a static data member template used before
// its out-of-class definition is defined at the end of the unit. Sema records
// no instantiation for a definition that runs no initializer or constructor,
// so these must not be taken for specializations that are only named.
struct Plain { int a; ~Plain(); };
template<class T> struct Pair { T a, b; };
struct M {
  template<int I> static int zero;
  template<int I> static Pair<int> pair;
  template<int I> static Plain plain;
  template<class T> static T typed;
  template<int I> static int value;
};
int used() { return M::zero<1> + M::pair<1>.a + M::plain<1>.a + M::typed<int> + M::typed<Plain>.a + M::value<1>; }
unsigned long named = sizeof(M::zero<2>) + sizeof(M::pair<2>) + sizeof(M::plain<2>) + sizeof(M::typed<long>) + sizeof(M::value<2>);
template<int I> int M::zero;
template<int I> Pair<int> M::pair;
template<int I> Plain M::plain;
template<class T> T M::typed;
template<int I> int M::value = I;
