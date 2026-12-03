// The definition belongs to the concrete class-scope specialization.
template<class T> struct O {
  template<class U> struct I {};
  template<> struct I<int> {
    template<class V> int tm();
    template<class V> static int stv;
    template<class V> static int typed;
    template<class V> static int late;
    template<class V> static int zero;
    template<class V> struct MC { int f() { return sizeof(V); } };
    struct N { template<class V> static int n; };
  };
};

template<class V> int O<char>::I<int>::tm() { return 7; }
template<> int O<char>::I<int>::tm<long>() { return 8; }
template<class V> int O<char>::I<int>::stv = 3;
template<> int O<char>::I<int>::stv<long> = 4;

int early() { return O<char>::I<int>::typed<long>; }
template<class V> int O<char>::I<int>::typed = sizeof(V);
template<class V> int O<char>::I<int>::zero;
template<class V> int O<char>::I<int>::N::n = sizeof(V);
template int O<char>::I<int>::late<int>;
template<class V> int O<char>::I<int>::late = sizeof(V);

int use() {
  O<char>::I<int> a;
  O<char>::I<int>::MC<short> m;
  return a.tm<int>() + a.tm<long>() + m.f() + O<char>::I<int>::stv<int>
    + O<char>::I<int>::stv<long> + O<char>::I<int>::typed<int>
    + O<char>::I<int>::zero<int> + O<char>::I<int>::N::n<long>
    + O<char>::I<int>::late<int>;
}
