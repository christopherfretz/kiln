// A specialization formed from an in-class declaration uses d_
// ([basic.def.odr], Itanium 5.1.8). Formed from an out-of-line declaration
// of an inline member template, it uses the function's ordinary number.
struct C {
  template<class T> static inline int in(T x, int y = [] { return 3; }()) {
    return x + y;
  }
  template<class T> static constexpr int out(T x, int y = [] { return 5; }());
};
template<class T> constexpr int C::out(T x, int y) { return x + y; }
int use() { return C::in(1) + C::out(1); }
