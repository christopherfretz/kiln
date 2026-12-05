// WP-4553, [temp.friend]/9: separate class instantiations define distinct
// friends when a constraint names an inherited type through a dependent base.
//@ std: c++20
//@ expect: compile-ok
template<class T, class U> concept Same = __is_same(T, U);
struct Base { using type = int; };
template<class T> struct D : Base, T {
  using Self = D;
  template<class U> friend int by_size(U) requires (sizeof(typename D::type) > 0) { return 1; }
  template<class U> friend int by_concept(U) requires Same<typename D::type, int> { return 2; }
  template<class U> friend int by_self(U) requires Same<typename Self::type, int> { return 3; }
};
struct A {};
struct B {};
D<A> a;
D<B> b;
