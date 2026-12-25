// The template of inst-dependent-value-pack-constant-mixed-link-run.cpp.
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
constexpr unsigned long pointer_size = 8;
template <class... T> struct O {
  template <class... U> static int g(Ct<(sizeof(V<decltype(T::x)> *) == pointer_size), U, char>... v);
};
