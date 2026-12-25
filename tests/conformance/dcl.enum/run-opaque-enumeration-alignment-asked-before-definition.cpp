// [EXT] An `alignof` whose operand is written before the definition of an
// opaque enumeration and evaluated after it (here a default argument) has the
// alignment of the definition (8), unless something asked for the alignment
// before the definition: then it keeps that of the declaration (1). clang 19
// and 22 and kiln agree on what asks, by the form of the code; GCC gives 1 for
// each (spec/sema.md §4.2). One enumeration per form.
//@ std: c++20
//@ expect: run
//@ stdout: nothing 8
//@ stdout: constant 1 1 1 1 1 1
//@ stdout: emitted 1 1 1 1 1 1 1
//@ stdout: operand 1 1 1 1 1 1 1
//@ stdout: converted 1 1 1 1 1 1
//@ stdout: pointer 1 1 1 1 1
//@ stdout: type 1 1 1 1 1 1 1
//@ stdout: variable 1 1 1 1 1
//@ stdout: returned 1 1 1 1
//@ stdout: compound 1 1 1 1
//@ stdout: cast 8 8 1
//@ stdout: no object 8 8 8 8 8 8 8 8
//@ stdout: not asked 8 8 8 8 8 8 8 8 8 8
//@ stdout: condition 8 8 8 8
//@ stdout: declared 8 8 8 8 8 8 8 8 8
extern "C" int printf(const char *, ...);
using Long = unsigned long;
#define FORM(E) \
  enum E : char; \
  Long of##E(Long n = alignof(E)) { return n; }

FORM(None)

// A constant expression.
FORM(C1) constexpr int c1 = alignof(C1);
FORM(C2) constexpr int c2 = sizeof(C2);
FORM(C3) static_assert(alignof(C3) == 1);
FORM(C4) struct C4Holder { char c; C4 e; }; constexpr int c4 = sizeof(C4Holder);
FORM(C5) struct alignas(C5) C5Aligned { char c; };
FORM(C6) void c6() noexcept(alignof(C6) == 1);

// Code emitted where it is written.
FORM(G1) Long g1() { return alignof(G1); }
FORM(G2) Long g2 = alignof(G2);
FORM(G3) G3 g3;
FORM(G4) int g4(G4 e) { return e; }
FORM(G5) extern "C" Long g5() { return alignof(G5); }
FORM(G6) constexpr Long g6() { return alignof(G6); }
FORM(G7) int g7() { return (int)ofG7(); }

// An operand of an operator, in a function that is not emitted here.
FORM(O1) inline Long o1(Long n) { return n + alignof(O1); }
FORM(O2) inline bool o2() { return alignof(O2) == 8; }
FORM(O3) inline int o3(Long n) { if (n > alignof(O3)) return 1; return 0; }
FORM(O4) inline Long o4() { return alignof(O4) ? 1ul : 2ul; }
FORM(O5) inline char o5(char *p) { return p[alignof(O5)]; }
FORM(O6) inline Long o6() { return -alignof(O6); }
FORM(O7) inline Long o7(Long n) { return n + sizeof(O7); }

// An implicit conversion to another type.
FORM(V1) inline long long v1() { return alignof(V1); }
FORM(V2) inline double v2() { return alignof(V2); }
FORM(V3) void v3(int n = alignof(V3));
FORM(V4) struct V4Member { int n = alignof(V4); };
FORM(V5) inline void v5() { const Long n = alignof(V5); (void)n; }
FORM(V6) inline char *v6() { return new char[alignof(V6)]; }

// Pointer arithmetic.
FORM(P1) inline P1 *p1(P1 *e) { return e + 1; }
FORM(P2) inline P2 p2(P2 *e) { return e[1]; }
FORM(P3) inline long p3(P3 *a, P3 *b) { return a - b; }
FORM(P4) inline P4 *p4() { return new P4; }
FORM(P5) P5 *p5(P5 *e) { return e + 1; }

// An array of the type.
FORM(T1) extern T1 t1[2];
FORM(T2) typedef T2 T2Array[2];
FORM(T3) inline Long t3() { return alignof(T3[2]); }

FORM(T4) void t4(T4 a[2]);
FORM(T5) extern T5 t5[];
FORM(T6) template <class T> struct T6Member { T6 a[2]; };
FORM(T7) template <int N> void t7(T7 (&a)[N]);

// A variable that is emitted here.
FORM(W1) struct W1Holder { char c; W1 e; }; W1Holder w1;
FORM(W2) struct W2Class { static W2 e; }; W2 W2Class::e;
FORM(W3) thread_local W3 w3;
FORM(W4) extern "C" { W4 w4; }
FORM(W5) extern const W5 w5 = W5();

// `return e;` of a local variable or parameter; a function's result.
FORM(R1) inline int r1(R1 e) { return e; }
FORM(R2) inline R2 r2() { R2 e{}; return (e); }
FORM(R3) template <class T> R3 r3(R3 e) { return e; }
FORM(R4) R4 r4() { return R4(); }

// Compound assignment.
FORM(M1) inline void m1(Long n) { n += alignof(M1); }
FORM(M2) inline void m2(Long n) { n -= alignof(M2); }
FORM(M3) inline void m3(char *p) { p += alignof(M3); }
FORM(M4) inline void m4(M4 *p) { p += 1; }

// An explicit cast asks only if it makes a pointer.
FORM(K1) inline int k1() { return (int)alignof(K1); }
FORM(K2) inline char k2() { return char(alignof(K2)); }
FORM(K3) inline void *k3() { return (void *)alignof(K3); }

// No object of the type is emitted here.
FORM(Q1) inline Q1 q1;
FORM(Q2) static Q2 q2;
FORM(Q3) namespace { Q3 q3; }
FORM(Q4) void q4(Q4 &) {}
FORM(Q5) inline Q5 q5(Q5 &e) { return e; }
FORM(Q6) inline void q6(Q6 *p) { p -= 1; ++p; }
FORM(Q7) extern Q7 q7; extern const Q7 q7c;
FORM(Q8) template <class T> struct Q8Array { T a[2]; }; inline void q8(Q8Array<Q8> *) {}

// No question: evaluated later, or not at all.
FORM(N1) inline Long n1() { return alignof(N1); }
FORM(N2) inline int n2() { return static_cast<int>(alignof(N2)); }
FORM(N3) inline Long n3() { return alignof(N3 &); }
FORM(N4) extern N4 n4o; inline Long n4() { return __alignof__(n4o); }
FORM(N5) static Long n5() { return alignof(N5); } int n5_user() { return (int)n5(); }
FORM(N6) struct N6Member { Long n = alignof(N6); };
FORM(N7) template <class T> Long n7() { return alignof(N7); }
FORM(N8) auto n8 = [] { return alignof(N8); };
FORM(N9) constexpr int n9 = sizeof(alignof(N9));
FORM(N10) decltype(alignof(N10)) n10;

// The bare condition of a statement, and `bool`.
FORM(B1) inline void b1() { if (alignof(B1)) return; }
FORM(B2) inline void b2() { while (alignof(B2)) return; }
FORM(B3) inline void b3() { switch (alignof(B3)) { default: return; } }
FORM(B4) inline bool b4() { return alignof(B4); }

// A declaration whose layout nothing asks for.
FORM(D1) extern D1 d1;
FORM(D2) void d2(D2);
FORM(D3) D3 d3();
FORM(D4) int d4(D4 *e) { return e != nullptr; }
FORM(D5) constexpr D5 *d5 = nullptr;
FORM(D6) template <class T> struct D6Pointer { T *p; }; D6Pointer<D6> d6;
FORM(D7) struct D7Holder { char c; D7 e; };
FORM(D8) inline void d8() { D8 e; (void)e; }
FORM(D9) constexpr D9 d9 = (D9)1;

#define DEFINE(E) enum __attribute__((aligned(8))) E : char { value##E };
#define DEFINE4(E) DEFINE(E##1) DEFINE(E##2) DEFINE(E##3) DEFINE(E##4)
DEFINE(None)
DEFINE4(C) DEFINE(C5) DEFINE(C6)
DEFINE4(G) DEFINE(G5) DEFINE(G6) DEFINE(G7)
DEFINE4(O) DEFINE(O5) DEFINE(O6) DEFINE(O7)
DEFINE4(V) DEFINE(V5) DEFINE(V6)
DEFINE4(P) DEFINE(P5)
DEFINE4(T) DEFINE(T5) DEFINE(T6) DEFINE(T7)
DEFINE4(W) DEFINE(W5)
DEFINE4(R)
DEFINE4(M)
DEFINE(K1) DEFINE(K2) DEFINE(K3)
DEFINE4(Q) DEFINE(Q5) DEFINE(Q6) DEFINE(Q7) DEFINE(Q8)
DEFINE4(N) DEFINE(N5) DEFINE(N6) DEFINE(N7) DEFINE(N8) DEFINE(N9) DEFINE(N10)
DEFINE4(B)
DEFINE4(D) DEFINE(D5) DEFINE(D6) DEFINE(D7) DEFINE(D8) DEFINE(D9)

#define V(E) (int)of##E()
int main() {
  printf("nothing %d\n", V(None));
  printf("constant %d %d %d %d %d %d\n", V(C1), V(C2), V(C3), V(C4), V(C5), V(C6));
  printf("emitted %d %d %d %d %d %d %d\n", V(G1), V(G2), V(G3), V(G4), V(G5), V(G6), V(G7));
  printf("operand %d %d %d %d %d %d %d\n", V(O1), V(O2), V(O3), V(O4), V(O5), V(O6), V(O7));
  printf("converted %d %d %d %d %d %d\n", V(V1), V(V2), V(V3), V(V4), V(V5), V(V6));
  printf("pointer %d %d %d %d %d\n", V(P1), V(P2), V(P3), V(P4), V(P5));
  printf("type %d %d %d %d %d %d %d\n", V(T1), V(T2), V(T3), V(T4), V(T5), V(T6), V(T7));
  printf("variable %d %d %d %d %d\n", V(W1), V(W2), V(W3), V(W4), V(W5));
  printf("returned %d %d %d %d\n", V(R1), V(R2), V(R3), V(R4));
  printf("compound %d %d %d %d\n", V(M1), V(M2), V(M3), V(M4));
  printf("cast %d %d %d\n", V(K1), V(K2), V(K3));
  printf("no object %d %d %d %d %d %d %d %d\n", V(Q1), V(Q2), V(Q3), V(Q4), V(Q5), V(Q6), V(Q7),
         V(Q8));
  printf("not asked %d %d %d %d %d %d %d %d %d %d\n", V(N1), V(N2), V(N3), V(N4), V(N5), V(N6), V(N7),
         V(N8), V(N9), V(N10));
  printf("condition %d %d %d %d\n", V(B1), V(B2), V(B3), V(B4));
  printf("declared %d %d %d %d %d %d %d %d %d\n", V(D1), V(D2), V(D3), V(D4), V(D5), V(D6), V(D7),
         V(D8), V(D9));
}
