template <class T> struct O {
  template <class U> struct I {};
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<int> = 2;
};
template <> template <> struct O<char>::I<short> {};
