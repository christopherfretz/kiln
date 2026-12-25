// [expr.sizeof], [basic.types.general]/5: an array type first evaluated
// (here only as the pointee of a constant) while its class is incomplete
// has the size, the alignment and the members of the complete class
// afterwards: as a constant, a template argument and at run time, and for
// reading, copying, comparing and stepping over such arrays in constant
// evaluation. The class is completed by its definition, by an explicit
// specialization or by implicit instantiation, also of a member class.
//@ std: c++20
//@ expect: run
//@ stdout: 24 8 48 24 144 | 48 4 96 | 16 4 32 | 24 8 | 12 4 | 40 8
//@ stdout: 12 7 1 21 41 | 24 24 48 24 | 24 7 72 8
#include <cstdio>
#include <new>
struct S;
extern S g[2][3];
constexpr S (*null)[3] = nullptr;
constexpr S (*rows)[3] = g;
constexpr S (*deep)[2][3] = &g;
constexpr const S (*cq)[4] = nullptr;
template <S (*P)[3]> struct Arg { static constexpr bool null = P == nullptr; };
static_assert(!Arg<g>::null);
struct Holder { S (*p)[3]; int n; };
constexpr Holder holder{g, 2};
static_assert(holder.n == 2);
constexpr bool is_null(S (*p)[3]) { return p == nullptr; }
static_assert(is_null(nullptr));

template <class T> struct V { T a[4]; };       // instantiated by sizeof
constexpr V<int> (*vp)[3] = nullptr;
template <class T> struct X;                   // specialized below
constexpr X<int> (*xp)[2] = nullptr;
struct Outer {
  struct Inner;
  static constexpr Inner (*ip)[3] = nullptr;
  int before;
  static constexpr Outer (*op)[3] = nullptr;
  static constexpr bool both = ip == nullptr && op == nullptr;
  int after[2];
};
union U;
constexpr U (*up)[5] = nullptr;

struct alignas(8) S { int a, b; };
template <> struct X<int> { int a[4]; };
struct Outer::Inner { long l; };
union U { char c; double d; };
S g[2][3];

constexpr S k[2][3] = {{{1, 2}, {3, 4}, {5, 6}}, {{7, 8}, {9, 10}, {11, 12}}};
constexpr const S (*kp)[3] = k;
static_assert(kp + 1 == &k[1] && &k[2] - &k[0] == 2);
constexpr int copies() {
  struct W { S a[3]; } w{{{1, 2}, {3, 4}, {5, 7}}}, copy = w;
  return copy.a[2].b;
}
constexpr int ranges() {
  int r = 0;
  for (auto &row : k)
    for (auto &e : row) r += e.b - e.a;
  return r / 6;
}
constexpr int allocated() {
  S(*p)[3] = new S[2][3]{{{1, 2}, {3, 4}, {5, 6}}, {{7, 8}, {9, 10}, {11, 12}}};
  int r = p[1][2].b + p[1][1].a;
  delete[] p;
  return r;
}
constexpr U u[5] = {{'a'}, {'b'}, {'c'}, {'d'}, {')'}};
constexpr const U (*uk)[5] = &u;
static_assert((*uk)[4].c == ')');

template <class T> constexpr unsigned long size = sizeof(T);
template <unsigned long N> struct Num { static unsigned long get() { return N; } };
template <class T> unsigned long run() { return sizeof(T); }
struct Last { S a[3]; char tail[3]; };

int main() {
  std::printf("%zu %zu %zu %zu %zu | ", sizeof(S[3]), alignof(S[3]), sizeof(S[2][3]),
              sizeof(*holder.p), sizeof(S[3][2][3]));
  std::printf("%zu %zu %zu | ", sizeof(V<int>[3]), alignof(V<int>[3]), sizeof(V<int>[2][3]));
  std::printf("%zu %zu %zu | ", sizeof(X<int>) , alignof(X<int>[2]), sizeof(X<int>[2]));
  std::printf("%zu %zu | ", sizeof(Outer::Inner[3]), alignof(Outer::Inner[3]));
  std::printf("%zu %zu | ", sizeof(Outer), alignof(Outer[3]));
  std::printf("%zu %zu\n", sizeof(U[5]), alignof(U[5]));
  constexpr int d = kp[1][2].b, c = copies(), r = ranges(), a = allocated();
  std::printf("%d %d %d %d %d | ", d, c, r, a, int((*uk)[4].c));
  std::printf("%lu %lu %lu %lu | ", size<S[3]>, Num<sizeof(S[3])>::get(), run<S[2][3]>(),
              (unsigned long)((char *)(rows + 1) - (char *)rows));
  std::printf("%zu %d %zu %zu\n", __builtin_offsetof(Last, tail), copies(), sizeof(S[9]),
              alignof(Last));
}
