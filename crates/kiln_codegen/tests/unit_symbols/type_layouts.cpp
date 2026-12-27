// More attributes of types, alone and together.
#define A(...) __attribute__((__VA_ARGS__))
template <class T> void t(T) {} template <class T> struct W { void m(T) {} };
typedef float A(mode(HF)) HF; typedef int E1D; typedef int A(mode(__DI__)) UDI;
typedef char A(mode(HI)) CHI; typedef unsigned char A(mode(TI)) UCTI; using UM A(mode(DI)) = int;
typedef int V8x A(vector_size(16)); void a1(HF*) {} void a2(E1D) {} void a3(UDI) {}
void a4(CHI) {} void a5(UCTI) {} void a6(UM) {}
typedef int A(vector_size(8)) V8; typedef float A(vector_size(32)) V32;
using VU A(vector_size(16)) = short; void b1(V8) {} void b2(const V32&) {} void b3(VU*) {}
void b4(int A(vector_size(16)) x) {} int A(vector_size(16)) b5() { return V8x(); } V8 bv;
typedef int A(aligned(64)) Al; typedef double A(aligned(4)) Ad; using Au A(aligned(32)) = int;
struct A(aligned(64)) Sa { int a; }; void c1(Al*) {} void c2(Ad&) {} void c3(Au*) {}
void c4(Sa) {} Al cv; W<Sa> cw; Al* c5() { return 0; }
typedef int A(may_alias) Ma; typedef struct Q { int a; } A(may_alias) Mq;
struct A(may_alias) Ms {}; void d1(Ma*) {} void d2(Mq*) {} void d3(Ms*) {} typedef Ma Ma2;
void d4(Ma2&) {}
typedef int A(aligned(1), may_alias, mode(SI)) Mix; void e1f(Mix*) {}
typedef union { int a; float b; } Tu A(transparent_union); void f1(Tu) {}
typedef int A(warn_if_not_aligned(8)) Wi; void f2(Wi*) {}
typedef void Fn(int); typedef void A(noreturn) Fnr(int); typedef void (*Pf)(int) A(nonnull);
typedef int (*Pc)(int) A(const); void g1(Fn*) {} void g2(Fnr*) {}
void g4(int (*)(int) A(const)) {} void g5(Pc) {}
typedef const char* Fm(const char*, ...) A(format(printf, 1, 2)); void h1(Fm*) {}
struct A(packed) Pk { char c; int i; }; enum A(packed) Ep { x1 }; void i1(Pk*) {} void i2(Ep) {}
typedef int Pc2 A(aligned(2)); template <class T> struct Z { typedef T A(aligned(32)) type;
    typedef T A(vector_size(16)) vt; }; void j1(Z<int>::type*) {} void j2(Z<int>::vt) {}
void k1(_Complex int) {} void k2(__int128*) {}
// idle _ZN1WI2SaE{C1,C2,C5,D1,D2,D5}Ev _ZN1WI2SaE1mES0_
// left _Z2a1PDF16_
// left _Z2b1Dv2_i
// left _Z2b2RKDv8_f
// left _Z2b3PDv8_s
// left _Z2b4Dv4_i
// left _Z2b5v
// left _Z2j2Dv4_i
// left _Z2k1Ci
