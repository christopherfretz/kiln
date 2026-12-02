// [temp.expl.spec]/2-3 (CWG 727), [temp.dep.type]: a class-scope explicit
// specialization inside a class template lives in the enclosing template's
// dependent context, so member functions of it that call or access member
// templates (unqualified, via `this->`, qualified, static, variable templates,
// or in nested specializations) bind to the instantiated class's member
// templates rather than the pattern's.

template<class T> struct O {
  template<class U> struct I {};
  template<> struct I<int> {
    T pad;
    int x;
    I() : pad{}, x(sizeof(T)) {}
    I* self() { return this; }
    int helper() { return x; }

    template<class Q> int tm_const(Q) { return 3; }
    template<class Q> int tm(Q) { return sizeof(T) + sizeof(Q); }
    template<class Q> T ret_t(Q q) { return static_cast<T>(sizeof(Q) + static_cast<int>(q)); }
    template<class Q> static int stm(Q) { return sizeof(T) * 10 + sizeof(Q); }
    template<class Q> static constexpr int tv = sizeof(T) * 100 + sizeof(Q);
    template<class Q> static inline int ntv = sizeof(T) * 1000 + sizeof(Q);

    template<class V> struct J {};
    template<> struct J<double> {
      template<class Q> int jtm(Q) { return sizeof(T) * 2 + sizeof(Q); }
      template<class Q> static int jstm(Q) { return sizeof(T) * 3 + sizeof(Q); }
      template<class Q> static constexpr int jtv = sizeof(T) * 4 + sizeof(Q);
      template<class Q> struct Box { static constexpr int v = sizeof(T) + sizeof(Q); };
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
    template<class Q> int ptm(Q) { return sizeof(T) + sizeof(U) + sizeof(Q); }
    template<class Q> static int pstm(Q) { return sizeof(T) * 5 + sizeof(U) + sizeof(Q); }
    template<class Q> static constexpr int ptv = sizeof(T) * 6 + sizeof(U) + sizeof(Q);
    int puse() {
      return ptm(1) + this->ptm(1) + pstm(1) + this->pstm(1) + ptv<short> + this->ptv<short>;
    }
  };
};

int b() {
  O<char>::I<int> a;
  O<long>::I<int> c;
  return a.use_const() + c.use_const()
       + a.use_unqual() + c.use_unqual()
       + a.use_this() + c.use_this()
       + a.use_static() + c.use_static()
       + a.use_var() + c.use_var()
       + a.use_nested() + c.use_nested()
       + O<char>::I<int>::stm(1) + O<long>::I<int>::stm(1)
       + O<char>::I<int>::tv<short> + O<long>::I<int>::tv<short>
       + O<char>::I<int>::ntv<short> + O<long>::I<int>::ntv<short>
       + O<char>::P<int*>().puse() + O<long>::P<int*>().puse();
}
