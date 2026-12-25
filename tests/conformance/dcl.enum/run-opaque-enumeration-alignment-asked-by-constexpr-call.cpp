// [EXT] A call of a `constexpr` function asks for the alignment of an opaque
// enumeration where the call is evaluated: as an operand, converted
// implicitly, in the initializer of a static variable, as the value a function
// that is not inline returns, or as a condition there. Then an `alignof`
// written before the definition keeps the declaration's alignment (1).
// From C++23 the definition of a `constexpr` function alone does not ask. clang
// 19 and 22 and kiln agree (spec/sema.md §4.2). One enumeration per form.
//@ std: c++23
//@ expect: run
//@ stdout: function 8
//@ stdout: operand 1 1 1 1 1 1
//@ stdout: converted 1 1 1
//@ stdout: static 1 1 1 1 1
//@ stdout: emitted 1 1 1 1
//@ stdout: not evaluated 8 8 8 8 8 8 8 8
//@ stdout: other branch 8 8
//@ stdout: object 8 8 8 1
extern "C" int printf(const char *, ...);
using Long = unsigned long;
#define FORM(E) \
  enum E : char; \
  Long of##E(Long n = alignof(E)) { return n; } \
  constexpr Long f##E() { return alignof(E); }

FORM(None)

// An operand.
FORM(O1) inline bool o1() { return fO1() == 1; }
FORM(O2) inline char o2(char *p) { return p[fO2()]; }
FORM(O3) inline bool o3(bool b) { return b && fO3(); }
FORM(O4) inline bool o4() { return !fO4(); }
enum O5 : char; Long ofO5(Long n = alignof(O5)) { return n; }
constexpr Long fO5() { return sizeof(O5); }
inline bool o5() { return fO5() == 1; }
enum O6 : char; Long ofO6(Long n = alignof(O6)) { return n; }
template <class T> constexpr Long fO6() { return alignof(O6); }
inline bool o6() { return fO6<int>() == 1; }

// An implicit conversion.
FORM(V1) inline int v1() { return fV1(); }
FORM(V2) void v2(int n = fV2());
FORM(V3) inline char *v3() { return new char[fV3()]; }

// The initializer of a variable with static storage duration.
FORM(S1) Long s1 = fS1();
FORM(S2) inline Long s2 = fS2();
FORM(S3) inline Long s3() { static Long n = fS3(); return n; }
FORM(S4) struct S4Class { Long n; constexpr S4Class() : n(alignof(S4)) {} }; S4Class s4;
FORM(S5) struct S5Class { Long n = alignof(S5); }; S5Class s5;

// Code emitted where it is written: a returned value, a condition.
FORM(G1) Long g1() { return fG1(); }
FORM(G2) int g2() { if (fG2()) return 1; return 0; }
enum G3 : char; Long ofG3(Long n = alignof(G3)) { return n; }
struct G3Class { constexpr Long f() const { return alignof(G3); } };
Long g3(G3Class s) { return s.f(); }
enum G4 : char; Long ofG4(Long n = alignof(G4)) { return n; }
template <class T> constexpr Long fG4() { return alignof(G4); }
Long g4() { return fG4<int>(); }

// Not evaluated there.
FORM(N1) inline Long n1() { return fN1(); }
FORM(N2) inline int n2() { return (int)fN2(); }
FORM(N3) inline Long n3() { Long n = fN3(); return n; }
FORM(N4) inline int n4() { if (fN4()) return 1; return 0; }
FORM(N5) void sink(Long) {} void n5() { sink(fN5()); }
FORM(N6) Long n6() { Long n = fN6(); return n; }
FORM(N7) struct N7Class { Long n = fN7(); };
FORM(N8) inline Long n8() { return sizeof(fN8()); }

// The evaluation does not reach the `alignof`.
enum R1 : char; Long ofR1(Long n = alignof(R1)) { return n; }
constexpr Long fR1(Long b) { return b ? 1 : alignof(R1); }
inline bool r1() { return fR1(1) == 1; }
enum R2 : char; Long ofR2(Long n = alignof(R2)) { return n; }
constexpr Long fR2(Long b) { return b ? 1 : alignof(R2); }
Long r2() { return fR2(1); }

// `__alignof__` of an object of the type.
enum A1 : char; extern A1 a1; inline Long ofA1() { return __alignof__(a1); }
enum A2 : char; extern A2 a2; template <class T> Long ofA2() { return __alignof__(a2); }
enum A3 : char; inline Long ofA3(A3 x) { return __alignof__(x); }
enum A4 : char; extern A4 a4; constexpr int a4_size = sizeof(A4);
inline Long ofA4() { return __alignof__(a4); }

#define DEFINE(E) enum __attribute__((aligned(8))) E : char { value##E };
#define DEFINE4(E) DEFINE(E##1) DEFINE(E##2) DEFINE(E##3) DEFINE(E##4)
DEFINE(None)
DEFINE4(O) DEFINE(O5) DEFINE(O6)
DEFINE(V1) DEFINE(V2) DEFINE(V3)
DEFINE4(S) DEFINE(S5)
DEFINE4(G)
DEFINE4(N) DEFINE(N5) DEFINE(N6) DEFINE(N7) DEFINE(N8)
DEFINE(R1) DEFINE(R2)
DEFINE4(A)

#define V(E) (int)of##E()
int main() {
  printf("function %d\n", V(None));
  printf("operand %d %d %d %d %d %d\n", V(O1), V(O2), V(O3), V(O4), V(O5), V(O6));
  printf("converted %d %d %d\n", V(V1), V(V2), V(V3));
  printf("static %d %d %d %d %d\n", V(S1), V(S2), V(S3), V(S4), V(S5));
  printf("emitted %d %d %d %d\n", V(G1), V(G2), V(G3), V(G4));
  printf("not evaluated %d %d %d %d %d %d %d %d\n", V(N1), V(N2), V(N3), V(N4), V(N5), V(N6), V(N7),
         V(N8));
  printf("other branch %d %d\n", V(R1), V(R2));
  printf("object %d %d %d %d\n", V(A1), (int)ofA2<int>(), (int)ofA3(valueA3), V(A4));
}
