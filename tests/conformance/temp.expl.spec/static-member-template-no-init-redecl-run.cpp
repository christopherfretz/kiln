// [temp.expl.spec]/14: an explicit specialization of a static data member
// template without an initializer is a declaration, not a definition, whether
// it appears before or after the defining specialization (WP-3892).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: 9 9 9 9 9 9 9 9
#include <cstdio>

struct S1 { template <class T> static inline int m = 1; };
template <> inline int S1::m<int> = 9;
template <> int S1::m<int>;

struct S2 { template <class T> static inline int m = 1; };
template <> int S2::m<int>;
template <> inline int S2::m<int> = 9;

struct S3 { template <class T> static int m; };
template <> int S3::m<int> = 9;
template <> int S3::m<int>;

struct S4 { template <class T> static int m; };
template <> int S4::m<int>;
template <> int S4::m<int> = 9;

struct S5 { template <class T> static constexpr int m = 1; };
template <> constexpr int S5::m<int> = 9;
template <> const int S5::m<int>;
static_assert(S5::m<int> == 9);

struct S6 { template <class T> static constexpr double m = 1.0; };
template <> const double S6::m<int>;
template <> constexpr double S6::m<int> = 9.0;
static_assert(S6::m<int> == 9.0);

struct S7 { template <class T> static inline int m = 1; };
template <> int S7::m<int>;
template <> int S7::m<int>;
template <> inline int S7::m<int> = 9;
template <> int S7::m<int>;

struct S8 { template <class T> static inline int m = 1; };
template <> inline int S8::m<int>;
template <> inline int S8::m<int> = 9;
template <> inline int S8::m<int>;

int main() {
  printf("%d %d %d %d %d %d %d %d\n", S1::m<int>, S2::m<int>, S3::m<int>,
         S4::m<int>, S5::m<int>, (int)S6::m<int>, S7::m<int>, S8::m<int>);
}
