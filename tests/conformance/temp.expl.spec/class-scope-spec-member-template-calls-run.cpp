//@ expect: run
//@ exit: 0
// [temp.expl.spec]/2-3 (CWG 727), [temp.dep.type]: member functions of a
// class-scope explicit specialization inside a class template must bind member
// template calls and variable templates to the enclosing specialization's
// instantiation rather than the pattern.
#include <cstdio>

template<class T> struct O {
  template<class U> struct I {};
  template<> struct I<int> {
    T pad;
    int x;
    I() : pad{}, x(static_cast<int>(sizeof(T))) {}
    I* self() { return this; }
    int helper() { return x; }

    template<class Q> int tm_const(Q) { return 3; }
    template<class Q> int tm(Q) { return static_cast<int>(sizeof(T) + sizeof(Q)); }
    template<class Q> T ret_t(Q q) { return static_cast<T>(sizeof(Q) + static_cast<int>(q)); }
    template<class Q> static int stm(Q) { return static_cast<int>(sizeof(T) * 10 + sizeof(Q)); }
    template<class Q> static constexpr int tv = static_cast<int>(sizeof(T) * 100 + sizeof(Q));
    template<class Q> static inline int ntv = static_cast<int>(sizeof(T) * 1000 + sizeof(Q));

    template<class V> struct J {};
    template<> struct J<double> {
      template<class Q> int jtm(Q) { return static_cast<int>(sizeof(T) * 2 + sizeof(Q)); }
      template<class Q> static int jstm(Q) { return static_cast<int>(sizeof(T) * 3 + sizeof(Q)); }
      template<class Q> static constexpr int jtv = static_cast<int>(sizeof(T) * 4 + sizeof(Q));
      template<class Q> struct Box { static constexpr int v = static_cast<int>(sizeof(T) + sizeof(Q)); };
      template<class Q> using Alias = Box<Q>;
      int juse() {
        return jtm(1) + this->jtm(1) + J::jtm(1) + jtm<short>(1) + this->template jtm<short>(1)
             + jstm(1) + J::jstm(1) + this->jstm(1)
             + jtv<short> + J::jtv<short> + this->jtv<short>
             + Alias<short>::v;
      }
    };

    int use_const() { return tm_const(1); }
    int use_unqual() { return tm(1) + tm<short>(1) + static_cast<int>(ret_t(1)); }
    int use_this() {
      return this->tm(1) + this->template tm<short>(1) + I::tm(1) + O<T>::I<int>::tm(1)
           + helper() + this->helper() + self()->x;
    }
    int use_static() { return stm(1) + I::stm(1) + this->stm(1); }
    int use_var() {
      return tv<short> + I::tv<short> + this->tv<short>
           + ntv<short> + I::ntv<short> + this->ntv<short>;
    }
    int use_nested() { return J<double>().juse(); }
  };

  template<class U> struct P {};
  template<class U> struct P<U*> {
    template<class Q> int ptm(Q) { return static_cast<int>(sizeof(T) + sizeof(U) + sizeof(Q)); }
    template<class Q> static int pstm(Q) { return static_cast<int>(sizeof(T) * 5 + sizeof(U) + sizeof(Q)); }
    template<class Q> static constexpr int ptv = static_cast<int>(sizeof(T) * 6 + sizeof(U) + sizeof(Q));
    int puse() {
      return ptm(1) + this->ptm(1) + pstm(1) + this->pstm(1) + ptv<short> + this->ptv<short>;
    }
  };
};

int main() {
  O<char>::I<int> a;
  O<long>::I<int> c;

  if (a.use_const() != 3 || c.use_const() != 3) return 1;

  // char (1) vs long (8), int (4), short (2)
  const int sc = static_cast<int>(sizeof(char));
  const int sl = static_cast<int>(sizeof(long));
  const int si = static_cast<int>(sizeof(int));
  const int ss = static_cast<int>(sizeof(short));

  if (a.use_unqual() != (sc + si) + (sc + ss) + (si + 1)) return 2;
  if (c.use_unqual() != (sl + si) + (sl + ss) + (si + 1)) return 3;
  if (a.use_unqual() == c.use_unqual()) return 4;

  if (a.use_this() != 3 * (sc + si) + (sc + ss) + 3 * sc) return 5;
  if (c.use_this() != 3 * (sl + si) + (sl + ss) + 3 * sl) return 6;
  if (a.use_this() == c.use_this()) return 7;

  if (a.use_static() != 3 * (sc * 10 + si)) return 8;
  if (c.use_static() != 3 * (sl * 10 + si)) return 9;
  if (O<char>::I<int>::stm(1) != sc * 10 + si) return 10;
  if (O<long>::I<int>::stm(1) != sl * 10 + si) return 11;

  if (a.use_var() != 3 * (sc * 100 + ss) + 3 * (sc * 1000 + ss)) return 12;
  if (c.use_var() != 3 * (sl * 100 + ss) + 3 * (sl * 1000 + ss)) return 13;
  if (O<char>::I<int>::tv<short> != sc * 100 + ss) return 14;
  if (O<long>::I<int>::tv<short> != sl * 100 + ss) return 15;
  if (O<char>::I<int>::ntv<short> != sc * 1000 + ss) return 16;
  if (O<long>::I<int>::ntv<short> != sl * 1000 + ss) return 17;

  auto expect_nested = [&](int s) {
    return 3 * (s * 2 + si) + 2 * (s * 2 + ss) + 3 * (s * 3 + si) + 3 * (s * 4 + ss) + (s + ss);
  };
  if (a.use_nested() != expect_nested(sc)) return 18;
  if (c.use_nested() != expect_nested(sl)) return 19;
  if (a.use_nested() == c.use_nested()) return 20;

  auto expect_partial = [&](int s) {
    return 2 * (s + si + si) + 2 * (s * 5 + si + si) + 2 * (s * 6 + si + ss);
  };
  if (O<char>::P<int*>().puse() != expect_partial(sc)) return 21;
  if (O<long>::P<int*>().puse() != expect_partial(sl)) return 22;

  std::printf("ok %d %d\n", a.use_unqual(), c.use_unqual());
  return 0;
}
