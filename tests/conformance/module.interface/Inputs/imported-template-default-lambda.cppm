export module m;

export namespace N {
template <class T = decltype([] { return 3; })> struct C {
  int f() { return T{}(); }
};

template <class T = decltype([] { return 5; })> int fn() { return T{}(); }

template <class T = decltype([] { return 6; })> inline int vt = T{}();

template <class T = decltype([] { return 7; })> using LA_Def = T;

template <auto F = [] { return 8; }> struct NTTP {
  int f() { return F(); }
};

inline int g(int x = [] { return 9; }()) { return x; }
} // namespace N

export namespace NGM {
extern "C++" {
template <class T = decltype([] { return 4; })> struct GM {
  int f() { return T{}(); }
};
}
} // namespace NGM
