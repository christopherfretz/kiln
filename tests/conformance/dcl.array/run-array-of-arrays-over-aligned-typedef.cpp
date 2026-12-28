// [dcl.array]/1, [EXT]: arrays of arrays over a typedef that an `aligned` attribute
// aligns above its size are accepted when the inner array was written before its
// element type was known (WP-6345): in a class template (`Mesh`), and before the
// class is complete with the typedef innermost (`WW`), between two levels of arrays
// (`Rows`), through an alias template (`SW`) and as an alias template (`AL2`); also
// with an enumeration aligned later as the innermost element (`Typedef`). A requirement
// and a default template argument see that, so the overload does not change.
//@ std: c++20
//@ skip(gcc): rejects an array of a 12-byte type aligned to 16 bytes
//@ expect: run
//@ stdout: requires 1 1 1 1 1 1
//@ stdout: enumeration 1 1
//@ stdout: overload 1 1 1 1 1 1
extern "C" int printf(const char *, ...);
template <class T, int N> struct Mesh {
  using Point __attribute__((aligned(16))) = T[3];
  typedef Point Edge[2];
  Point tri[N][2];
};
Mesh<float, 4> mesh;
struct S;
typedef S W[3] __attribute__((aligned(16)));
typedef W WW[2];
typedef S S3[3];
typedef S3 Row[1] __attribute__((aligned(16)));
typedef Row Rows[2];
template <class T> using Same = T;
typedef Same<W> SW[2];
template <class T> using Al __attribute__((aligned(16))) = T[3];
typedef Al<S> AL2[2];
struct S { float x; };
enum E : char;
template <class T> using Al8 __attribute__((aligned(8))) = T[3];
template <class T> struct Typedef {
  typedef T V[3] __attribute__((aligned(8)));
  typedef V VV[2];
  typedef T T3[3];
  typedef T3 Between[1] __attribute__((aligned(8)));
  typedef Between BB[2];
  typedef Al8<T> AA[2];
};
typedef Typedef<E>::VV Early;
typedef Typedef<E>::BB EarlyBetween;
typedef Typedef<E>::AA EarlyAlias;
enum __attribute__((aligned(8))) E : char { X };
WW a[3];
Rows b[3];
SW c[3];
AL2 d[3];
Early e[3];
EarlyBetween g[3];
EarlyAlias h[3];

template <int N> concept C1 = requires { sizeof(Mesh<float, 1>::Edge[N]); };
template <int N> concept C2 = requires { sizeof(WW[N]); };
template <int N> concept C3 = requires { sizeof(Rows[N]); };
template <int N> concept C4 = requires { sizeof(SW[N]); };
template <int N> concept C5 = requires { sizeof(AL2[N]); };
template <int N> concept C6 = requires { sizeof(Early[N]); };
template <int N> concept C7 = requires { sizeof(EarlyBetween[N]); };
template <int N> concept C8 = requires { sizeof(EarlyAlias[N]); };
template <int N, int = sizeof(Mesh<float, 1>::Edge[N])> int f1(int) { return 1; }
template <int N> int f1(...) { return 2; }
template <int N, int = sizeof(WW[N])> int f2(int) { return 1; }
template <int N> int f2(...) { return 2; }
template <int N, int = sizeof(Rows[N])> int f3(int) { return 1; }
template <int N> int f3(...) { return 2; }
template <int N> int f4(SW (*)[N]) { return 1; }
template <int N> int f4(...) { return 2; }
template <int N> int f5(AL2 (*)[N]) { return 1; }
template <int N> int f5(...) { return 2; }
template <int N> int f6(Early (*)[N]) { return 1; }
template <int N> int f6(...) { return 2; }
int main() {
  printf("requires %d %d %d %d %d %d\n", C1<3>, C2<3>, C3<3>, C4<3>, C5<3>, C6<3>);
  printf("enumeration %d %d\n", C7<3>, C8<3>);
  printf("overload %d %d %d %d %d %d\n", f1<3>(0), f2<3>(0), f3<3>(0), f4<3>(nullptr), f5<3>(nullptr),
         f6<3>(nullptr));
}
