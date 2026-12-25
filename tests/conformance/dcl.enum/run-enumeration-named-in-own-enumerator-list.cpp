// [dcl.enum]/5: until the closing brace of an enumeration without a fixed
// underlying type, its size is not known. A pointer or an array type over
// it that an enumerator's value names does not settle the size: the `}`
// does (here `long`, for an enumerator that needs it), for the type, its
// arrays, and constants of the type in every scope.
//@ std: c++20
//@ expect: run
//@ stdout: 8 24 8 16 | 8 24 | 1 1 1 1 1 24 | 1 1 8 | 24
#include <cstdio>
enum E { A, B = ((E *)0 == nullptr), C = 1LL << 40 };
enum F { FA, FB = ((F(*)[3])0 == nullptr), FC = 1LL << 40 };
struct S { char c; E e; };
struct Host { enum M { MA, MB = ((M *)0 == nullptr), MC = 1LL << 40 }; };

constexpr E x = C;
static_assert(x == C && (long long)x == 1LL << 40);
constexpr E both[2] = {C, A};
static_assert(both[0] == C && both[1] == A && &both[1] - &both[0] == 1);
template <E V> constexpr long long value = V;
static_assert(value<C> == 1LL << 40);

int main() {
  std::printf("%zu %zu %zu %zu | ", sizeof(E), sizeof(E[3]), alignof(E[3]), sizeof(S));
  std::printf("%zu %zu | ", sizeof(F), sizeof(F[3]));
  constexpr E l = C;
  constexpr E y[2] = {C, A};
  E arr[3] = {C, C, C};
  E *p = new E[3]{C, C, C};
  std::printf("%d %d %d %d %d %d | ", l == C, (long long)l == 1LL << 40, y[0] == C, arr[1] == C,
              p[2] == C, int((char *)(arr + 3) - (char *)arr));
  delete[] p;
  constexpr F m = FC;
  constexpr Host::M h = Host::MC;
  std::printf("%d %d %zu | ", m == FC, h == Host::MC, sizeof(h));
  std::printf("%zu\n", sizeof(Host::M[3]));
}
