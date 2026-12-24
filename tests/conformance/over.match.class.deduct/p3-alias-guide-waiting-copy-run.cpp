// [over.match.class.deduct]/3: a member alias template whose
// requires-expression waits for `T` in `M<Y>` ([expr.prim.req.general]/5),
// where the chosen guide's type does not need the enclosing argument: the
// first requirement fails for `T`, a written guide is chosen, or only the
// type of a constant template parameter names it. (The other cases:
// p3-alias-guide-waiting-copy-wp5676b.cpp.)
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y { char c[1]; using y = int; };
struct Z { char c[2]; using z = int; };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

template <class T, bool B> struct Box { Box(T) {} static constexpr bool v = B; };
template <class O> struct Fails {
  template <class T> using Size = Box<T, requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
  template <class T> using Name = Box<T, requires { typename T::z; requires sizeof(O) == 1; }>;
  template <class T> using None = Box<T, requires { typename T::nope; requires sizeof(O) == 1; }>;
  template <class T> using Both = Box<T, requires { typename T::nope; requires sizeof(O) == 9; }>;
  template <class T> using Names = Box<T, requires { typename T::nope; typename O::y; }>;
};

template <class O> struct Written {
  template <class T, bool B> struct G { G(T) {} G(T, int) {} static constexpr bool v = B; };
  template <class T> G(T, long) -> G<T, true>;
  template <class T> using A = G<T, requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
template <class T, bool B> struct Aggregate { T t; static constexpr bool v = B; };
template <class T> Aggregate(T) -> Aggregate<T, true>;
template <class O> struct WrittenAggregate {
  template <class T> using A = Aggregate<T, requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};

template <bool B> struct Select { using type = int; };
template <> struct Select<false> { using type = void *; };
template <class T, int N> struct Array { Array(T, char (*)[N]) {} static constexpr int v = N; };
template <class O> struct Constant {
  template <class T, class U = int,
            typename Select<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>::type N = 1>
  using A = Array<T, N>;
};

// Not instantiated: nothing asks for the type.
template <class T> int unused() {
  Fails<Y>::Size a(Z{});
  return a.v;
}

int main() {
  Fails<Y>::Size a(Y{});
  static_assert(same<decltype(a), Box<Y, false>>);
  Fails<Y>::Name b(Y{});
  static_assert(same<decltype(b), Box<Y, false>>);
  Fails<Y>::None c(Z{});
  static_assert(same<decltype(c), Box<Z, false>>);
  Fails<Y>::Both d(Y{});
  static_assert(same<decltype(d), Box<Y, false>>);
  Fails<Y>::Names e(Y{});
  static_assert(same<decltype(e), Box<Y, false>>);
  Written<Y>::A f(Z{}, 1L);
  static_assert(same<decltype(f), Written<Y>::A<Z>>);
  static_assert(same<decltype(f), Written<Y>::G<Z, true>>);
  WrittenAggregate<Y>::A g{Z{}};
  static_assert(same<decltype(g), Aggregate<Z, true>>);
  char h3[3];
  Constant<Y>::A h(Z{}, &h3);
  static_assert(same<decltype(h), Array<Z, 3>>);
  return a.v || b.v || c.v || d.v || e.v || !f.v || !g.v || h.v != 3;
}
