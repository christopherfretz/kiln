export module m;
export template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
};
export template <class T> struct V {
  template <class U> struct I {};
  template <> struct I<int> { virtual int vf() { return 10; } int mf() { return 11; } };
};
