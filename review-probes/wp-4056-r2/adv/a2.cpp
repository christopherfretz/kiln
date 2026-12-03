// EI before use; EI declaration only + use; nested spec of member class spec
template <class T> struct O {
  template <class U> struct I { int g() { return 0; } };
  template <> struct I<int> {
    template <class V> int h() { return 1; }
    template <> int h<int>() { return 2; }
    static inline int s = 4;
    int defd() { return 9; }
  };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
};
template struct O<long>;
extern template struct O<short>;
int use() {
  O<long>::I<int> a; O<short>::I<int> b; O<char>::I<int> c;
  return a.h<int>() + b.h<int>() + c.h<int>() + a.s + b.s + c.s + a.defd() + b.defd() + c.defd()
    + O<long>().mt<int>() + O<short>().mt<int>();
}
