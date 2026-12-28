// [expr.static.cast]/2, [temp.inst]/2: the class a `static_cast` completes in
// a requirement defines a friend that a later lookup finds: the two programs
// WP-6353 was found with, and the pair with a class nothing completes.
//@ std: c++20
//@ expect: run
//@ exit: 50
template <int N> struct Tag {
  friend auto flag(Tag);
};
template <class T, int N> struct X {
  T *p;
  friend auto flag(Tag<N>) { return 0; }
};
int g(int *);
template <class T, class U> concept Alone = requires(T t, U &u) { static_cast<U &>(u); };
template <class T, class U> concept Comma = requires(T t, U &u) { (void)static_cast<U &>(u), g(t); };
template <class T, class U> concept None = requires(T t, U &u) { (U &)u; g(t); };
constexpr bool a = Alone<int *, X<int, 1>>;
constexpr bool b = Comma<int *, X<int, 2>>;
constexpr bool c = None<int *, X<int, 3>>;
template <int N> concept Seen = requires { flag(Tag<N>{}); };
int main() {
  if (!a || !b || !c || Seen<3>)
    return 1;
  return (Seen<1> ? 20 : 0) + (Seen<2> ? 30 : 0);
}
