// WP-4553: a qualified inherited name can make a friend member-like.
struct Base {
  static constexpr int n = 1;
  struct Nested { static constexpr int n = 1; };
};
struct Empty {};

template<class T> struct D : Base, T {
  static constexpr int own = 1;
  template<class U> friend int fr(D*, U) requires (D::n > 0) { return n; }
  template<class U> friend int explicit_fr(D*, U) requires (D<T>::n > 0) { return n; }
  template<class U> friend int nested(D*, U) requires (D::Nested::n > 0) { return n; }
  template<class U> friend int direct(D*, U) requires (D::own > 0) { return own; }
};

template<class T> struct E : Base {
  template<class U> friend int control(E*, U) requires (E::n > 0) { return n; }
};

template<class T> struct WithUsing : Base, T {
  using Base::n;
  template<class U> friend int via_using(WithUsing*, U) requires (WithUsing::n > 0) { return n; }
};

int use(D<Empty>* d, E<Empty>* e, WithUsing<Empty>* w) {
  return fr(d, 0) + explicit_fr(d, 0) + nested(d, 0) + direct(d, 0) + control(e, 0) + via_using(w, 0);
}
