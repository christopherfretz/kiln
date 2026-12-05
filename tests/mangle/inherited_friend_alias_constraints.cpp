// WP-4553, [temp.friend]/9: a type alias reached through an enclosing
// class with a dependent base contributes to friend classification.
template<class T, class U> concept Same = __is_same(T, U);
struct Base { using type = int; };
struct Empty {};

template<class T> struct D : Base, T {
  using Self = D;
  template<class U> friend int by_size(D*, U) requires (sizeof(typename D::type) > 0) { return 1; }
  template<class U> friend int by_concept(D*, U) requires Same<typename D::type, int> { return 2; }
  template<class U> friend int by_self(D*, U) requires Same<typename Self::type, int> { return 3; }
};

template<class T> struct E : Base {
  template<class U> friend int type_control(E*, U) requires (sizeof(typename E::type) > 0) { return 4; }
};

int consume(D<Empty>* d, E<Empty>* e) {
  return by_size(d, 0) + by_concept(d, 0) + by_self(d, 0) + type_control(e, 0);
}
