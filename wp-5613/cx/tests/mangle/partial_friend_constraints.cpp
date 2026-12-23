// WP-4561: preserve the written dependent qualifier in a friend constraint
// of a partial specialization. Direct members and inheritance without a
// dependent base still encode the resolved declaration.
struct Base { static constexpr int n = 1; };
struct Empty {};
template<class T> struct D;
template<class T> struct D<T*> : Base, T {
  static constexpr int own = 1;
  template<class U> friend int pf2(D*, U) requires (D<T*>::n > 0) { return 2; }
  template<class U> friend int own_member(D*, U) requires (D<T*>::own > 0) { return 3; }
};
template<class T> struct D<const T*> : Base {
  template<class U> friend int nondependent_base(D*, U) requires (D<const T*>::n > 0) {
    return 4;
  }
};

int use(D<Empty*>* d, D<const Empty*>* c) {
  return pf2(d, 0) + own_member(d, 0) + nondependent_base(c, 0);
}
