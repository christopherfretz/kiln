// body ill-formed for the explicitly instantiated T: instantiated only where clang does
template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return T::x; }
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<int> = sizeof(T);
};
template struct O<int>;
