// A delayed noexcept specifier shares the inline function's numbering
// context. A noexcept nested in a parameter's function type keeps the
// enclosing declarator context instead.
template<class F, class... A>
constexpr int call(F f, A... a) { return f(a...); }

struct Member {
  void m() noexcept(noexcept(call([] { return 1; }))) { call([] { return 2; }); }
};
struct N3 {
  N3() noexcept(noexcept(call([] { return 1; }))) { call([] { return 2; }); }
};
struct N4 {
  friend void ff(N4) noexcept(noexcept(call([] { return 1; }))) { call([] { return 2; }); }
};
struct O {
  struct I {
    void m() noexcept(noexcept(call([] { return 1; }))) { call([] { return 2; }); }
  };
};
struct N5 {
  void m(void (*)() noexcept(noexcept(call([] { return 1; })))) { call([] { return 2; }); }
};
inline void nf(void (*)() noexcept(noexcept(call([] { return 1; })))) {
  call([] { return 2; });
}
template<class T> struct TS {
  struct I {
    void m() noexcept(noexcept(call([] { return T{}; }))) { call([] { return 2; }); }
  };
};
template<class T> struct TF {
  friend void tff(TF) noexcept(noexcept(call([] { return T{}; }))) { call([] { return 2; }); }
};
template<class T> struct TC {
  TC() noexcept(noexcept(call([] { return T{}; }))) { call([] { return 2; }); }
};
template<class T> struct TV {
  void m() noexcept(noexcept(call([] { return 1; }))) { call([] { return 2; }); }
};
struct N6 {
  int x;
  void m() noexcept(noexcept(call([this] { return x; }))) { call([] { return 2; }); }
};
inline int loc() {
  struct L {
    void m() noexcept(noexcept(call([] { return 1; }))) { call([] { return 2; }); }
  };
  L{}.m();
  return 0;
}
template<class T> struct TT {
  template<class U>
  void m() noexcept(noexcept(call([] { return T{} + U{}; }))) { call([] { return 9; }); }
};

int use() {
  Member{}.m(); N3{}; ff(N4{}); O::I{}.m(); N5{}.m(nullptr); nf(nullptr);
  TS<int>::I{}.m(); tff(TF<int>{}); TC<int>{}; TV<int>{}.m(); N6{}.m(); loc();
  TT<int>{}.m<long>();
  return 0;
}
