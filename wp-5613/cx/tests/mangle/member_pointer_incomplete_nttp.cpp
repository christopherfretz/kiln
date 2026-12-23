// Mangling of member-pointer non-type template parameters declared while
// the class is incomplete and later defined, plus a never-defined class
// (WP-3931).
template <class> struct E;
template <int E<int>::*> int m();
template <void (E<int>::*)()> int mf();
template <class T, int E<T>::*> int mt();

struct Inc;
template <int Inc::*> int mn();

template <class> struct NeverDef;
template <int NeverDef<int>::*> int mb() { return 1; }

template <class T> struct E {
  T x;
  void g();
};
struct Inc {
  int x;
};

template <int E<int>::*P> int m() { return 1; }
template <void (E<int>::*P)()> int mf() { return 2; }
template <class T, int E<T>::*P> int mt() { return 3; }
template <int Inc::*P> int mn() { return 4; }

int use() {
  return m<&E<int>::x>() + mf<&E<int>::g>() + mt<int, &E<int>::x>() +
         mn<&Inc::x>() + mb<nullptr>();
}
