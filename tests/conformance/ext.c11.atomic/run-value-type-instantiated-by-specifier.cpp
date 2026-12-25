// clang extension: `_Atomic(T)` requires `T` complete, so it instantiates a
// class template specialization ([temp.inst]/2), also when nothing else
// does. The size and alignment of the atomic type, of arrays of it and of a
// class with such a member follow from the complete `T`.
//@ std: c++20
//@ expect: run
//@ stdout: 16 8 5 1 2 | 8 8 24 8 | 32 16 | 16 16 | 16 8 2 1
#include <cstdio>
template <class T> struct S { T a, b; };
struct H { _Atomic(S<int>) a; char z; };
H h;
void layout() { std::printf("%zu %zu ", sizeof(H), __builtin_offsetof(H, z)); }

static_assert(sizeof(_Atomic(S<short>)) == 4);
template <class T> using Atomic = _Atomic(T);
using Row = Atomic<S<unsigned>>[3];
constexpr Atomic<S<long double>> *null = nullptr;

struct Constant { _Atomic(S<float>) a; char z; };
static_assert(sizeof(Constant) == 16);

struct Outer { template <class T> struct In { T v[3]; }; };
template <class T> struct Dependent { _Atomic(typename Outer::In<T>) value; };

struct Never;
template <class T, class = void> struct Sized { static constexpr int value = 1; };
template <class T> struct Sized<T, decltype(void(sizeof(_Atomic(T))))> {
  static constexpr int value = 2;
};

int main() {
  layout();
  h.z = 5;
  __c11_atomic_store(&h.a, (S<int>{1, 2}), 5);
  S<int> r = __c11_atomic_load(&h.a, 5);
  std::printf("%d %d %d | ", h.z, r.a, r.b);
  std::printf("%zu %zu %zu %zu | ", sizeof(Atomic<S<signed>>), alignof(_Atomic(S<int>)),
              sizeof(Row), alignof(Row));
  std::printf("%zu %zu | ", sizeof(*null), alignof(Atomic<S<long double>>));
  std::printf("%zu %zu | ", sizeof(Dependent<int>), alignof(Dependent<int>));
  std::printf("%zu %zu %d %d\n", sizeof(Constant), __builtin_offsetof(Constant, z),
              Sized<S<char>>::value, Sized<Never>::value);
}
