// Attributes of types that leave no trace but the type.
typedef float __attribute__((mode(TF))) TF; typedef float __attribute__((mode(XF))) XF;
typedef float __attribute__((mode(DF))) DF; typedef float __attribute__((mode(SF))) SF;
typedef int __attribute__((mode(QI))) QI; typedef int __attribute__((mode(HI))) HI;
typedef int __attribute__((mode(SI))) SI; typedef int __attribute__((mode(DI))) DI;
typedef int __attribute__((mode(TI))) TI;
typedef unsigned __attribute__((mode(QI))) UQI; typedef unsigned __attribute__((mode(HI))) UHI;
typedef unsigned __attribute__((mode(SI))) USI; typedef unsigned __attribute__((mode(DI))) UDI;
typedef unsigned __attribute__((mode(TI))) UTI;
typedef int __attribute__((mode(byte))) By; typedef int __attribute__((mode(word))) Wo;
typedef int __attribute__((mode(pointer))) Po;
typedef unsigned __attribute__((__mode__(__word__))) UWo;
typedef char __attribute__((mode(SI))) CSI; typedef long __attribute__((mode(DI))) LDI;
typedef long long __attribute__((mode(DI))) LLDI; typedef char __attribute__((mode(QI))) CQI;
typedef int __attribute__((aligned(16))) A16; struct Al { A16 x; };
typedef int __attribute__((may_alias)) MA; typedef struct Al __attribute__((may_alias)) MAl;
typedef int Vi __attribute__((vector_size(16)));
typedef float Vf __attribute__((vector_size(16)));
template <class T> struct W { void m(T) {} static T s; }; template <class T> T W<T>::s;
template <class T> void t(T) {}
void f1(TF) {} void f2(XF) {} void f3(DF) {} void f4(SF) {} void f1p(TF*) {}
void g1(QI) {} void g2(HI) {} void g3(SI) {} void g4(DI) {} void g5(TI) {} void h1(UQI) {}
void h2(UHI) {} void h3(USI) {} void h4(UDI) {} void h5(UTI) {}
void i1(By) {} void i2(Wo) {} void i3(Po) {} void i4(UWo) {} void j1(CSI) {} void j2(LDI) {}
void j3(LLDI) {} void j4(CQI) {}
void k1(A16*) {} void k2(Al*) {} void k3(MA*) {} void k4(MAl*) {}
void k5(int __attribute__((may_alias)) *) {} void l1(Vi) {} void l2(Vf*) {}
void m1(__float128) {} void m2(__float128*) {} void m3(int x __attribute__((mode(DI)))) {}
int m4(float x __attribute__((mode(TF)))) { return 1; }
int mv __attribute__((mode(DI))) = 1;
namespace n { float mf __attribute__((mode(TF))) = 1;
    struct S { int a __attribute__((mode(DI))); }; template <int S::*> void mp() {} }
template <class T> void ta(T*, __attribute__((mode(DI))) int) {}
void u1(_Complex float) {} void u2(_Complex double*) {} void u3(_Float16) {} void u4(__bf16) {}
void use() { W<TF>().m(1); W<XF>().m(1); W<DI>().m(1); t((A16)1); t((MA*)0); t((MAl*)0); t(Vi());
    W<Vi>().m(Vi()); W<A16>().m(1); t((UWo)1); ta((TF*)0, 1); }
