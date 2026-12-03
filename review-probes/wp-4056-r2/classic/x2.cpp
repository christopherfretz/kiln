template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
};
template struct O<unsigned>;
