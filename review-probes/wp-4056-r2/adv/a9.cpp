// WP-4061 interaction: var spec replay + later user-written member class spec, with emission
template <class T> struct O {
  template <class U> static inline int v = 1;
  template <> inline int v<int> = 7;
  template <class U> static constexpr int c = 1;
  template <> constexpr int c<int> = sizeof(T);
  template <class U> struct I { int g() { return 0; } };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return v<int>; }
};
template <> template <> struct O<char>::I<short> { int h() { return O<char>::v<int> + O<char>::c<int>; } };
template struct O<long>;
int use() { return O<char>::I<short>().h() + *&O<char>::v<int> + *&O<long>::c<int> + O<char>().mt<int>(); }
