// [EXT] `_Atomic(S)` of a class `S` with a pointer to a class that holds
// the `_Atomic(S)`: the atomic type is met while `S` is being laid out, and
// has the members of `S` all the same, in a constant and at run time.
//@ std: c++20
//@ expect: run
//@ stdout: 16 32 | 2 3 | 4 5
extern "C" int printf(const char *, ...);
template <class T> struct At {
  _Atomic(T) v;
  constexpr At(T t) : v(t) {}
};
template <class T> struct Row { _Atomic(T) v[2]; };
struct S { At<S> *p; int a, b; };
constexpr S one{nullptr, 2, 3};
constexpr At<S> x{one};
struct N { Row<N> *row; int a, b; };
constexpr N n{nullptr, 4, 5};
constexpr Row<N> row{{n, n}};
int main() {
  At<S> y{one};
  S s{};
  __builtin_memcpy(&s, &y.v, sizeof(s));
  Row<N> r{{n, n}};
  N m{};
  __builtin_memcpy(&m, &r.v[1], sizeof(m));
  printf("%zu %zu | %d %d | %d %d\n", sizeof(At<S>), sizeof(Row<N>), s.a, s.b, m.a, m.b);
}
