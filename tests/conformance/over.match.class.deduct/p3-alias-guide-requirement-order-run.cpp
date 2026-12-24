// [over.match.class.deduct]/3: a requires-expression as the argument of a
// `bool` parameter, written in a member alias template or as the default
// argument of the member class template. The deduced type is the written
// one: `O` is the class's argument and `T` the alias's.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y { char c[1]; int size() const; };
struct Z { char c[2]; int len() const; };
template <class O> struct M {
  template <class T, bool B> struct G { G(T) {} static constexpr bool v = B; };
  template <class T> using B = G<T, requires { requires sizeof(O) == 1; requires sizeof(T) == 2; }>;
  template <class T> using D = G<T, requires { requires sizeof(O) == 1; requires sizeof(T) == 1; }>;
  template <class T, bool F = requires(T t, O o) { t.size(); o.len(); }>
  struct E { E(T) {} static constexpr bool v = F; };
  template <class T, bool B2 = requires(T t, O o) { o.len(); t.size(); }>
  struct F { F(T) {} static constexpr bool v = B2; };
  template <class T> using AF = F<T>;
};
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

#define CHECK(name, O, T, value)                    \
  {                                                 \
    M<O>::name g(T{});                              \
    static_assert(same<decltype(g), M<O>::name<T>>); \
    if (g.v != value) return __LINE__;              \
  }
int main() {
  CHECK(B, Y, Z, true)
  CHECK(B, Z, Y, false)
  CHECK(D, Z, Y, false)
  CHECK(D, Y, Y, true)
  CHECK(E, Z, Y, true)
  CHECK(E, Y, Z, false)
  CHECK(AF, Z, Y, true)
  CHECK(AF, Y, Z, false)
}
