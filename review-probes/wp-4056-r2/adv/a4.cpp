// explicit instantiation naming the class-scope spec directly
template <class T> struct O {
  template <class U> struct I { int g() { return 0; } };
  template <> struct I<int> { int k() { return 5; } virtual int v() { return 6; } };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
  template <class U> static constexpr int cv = 1;
  template <> constexpr int cv<int> = 2;
};
template struct O<long>::I<int>;
template int O<long>::mt<int>();
extern template struct O<short>::I<int>;
int use() { O<short>::I<int> s; return s.k() + s.v() + O<long>::cv<int> + O<short>().mt<int>(); }
