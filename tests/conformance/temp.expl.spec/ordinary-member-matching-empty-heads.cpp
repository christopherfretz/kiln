// [temp.expl.spec]/5, 17: instantiated enclosing class templates need
// empty heads, dependent templates need their parameter lists, and a
// qualifier naming an explicit specialization needs no head.
//@ strict-diags

template<class T> struct O {
  template<class U> struct I {
    static constexpr int g();
    static int m;
    struct N;
    enum E : int;
  };
  static int n;
};
template<class T> template<class U> constexpr int O<T>::I<U>::g() { return 1; }
template<> template<> constexpr int O<int>::I<int>::g() { return 2; }
template<> template<> int O<int>::I<int>::m = 1;
template<> template<> struct O<int>::I<int>::N { static constexpr int n = 3; };
template<> template<> enum O<int>::I<int>::E : int { V = 4 };
template<> int O<long>::n = 2;

static_assert(O<int>::I<int>::g() == 2);
static_assert(O<int>::I<char>::g() == 1);
static_assert(O<int>::I<int>::N::n == 3);
static_assert(O<int>::I<int>::V == 4);

template<> template<> struct O<char>::I<int> { static int m; };
int O<char>::I<int>::m = 3;

template<class A> struct L1 {
  template<class B> struct L2 {
    template<class C> struct L3 { static constexpr int k = 0; };
  };
};
template<> template<> template<class C> struct L1<char>::L2<short>::L3<C*> {
  static constexpr int k = 1;
};
static_assert(L1<char>::L2<short>::L3<int*>::k == 1);
static_assert(L1<char>::L2<int>::L3<int*>::k == 0);
