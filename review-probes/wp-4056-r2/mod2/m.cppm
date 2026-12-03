export module m;
export template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> { int k() { return 5; } virtual int vf() { return 1; }
    template <class U2> struct J {}; template <> struct J<double> { int nk() { return 8; } }; };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { static int s = 2; return ++s; }
};
export O<short> opre;
export O<short>::I<int> ipre;
export O<short>::I<int>::J<double> jpre;
export int in_module() { return opre.mt<int>() + ipre.k() + ipre.vf() + jpre.nk(); }
