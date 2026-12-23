// Dependent alias template-ids and non-dependent class template-ids with an
// NTTP overload-set argument inside `decltype(...)` mangle the resolved target
// (`L_Z1fiE`), matching clang 19 (WP-3826).
int f(int);
int f(double);
template <int (*P)(int), class T> struct A {
  static constexpr int value = 0;
};
template <int (*P)(int), class T> using B = A<P, T>;
template <int (*P)(int)> struct NonDep {
  static constexpr int value = 0;
};

template <class T> auto h1(T) -> decltype(B<f, T>::value) { return 0; }
template <class T> auto h2(T) -> decltype(B<&f, T>::value) { return 0; }
template <class T> auto h3(T) -> decltype(NonDep<f>::value + T{}) { return 0; }
template <class T> auto h4(T) -> decltype(NonDep<&f>::value + T{}) { return 0; }

int use_all() { return h1(0) + h2(0) + h3(0) + h4(0); }
