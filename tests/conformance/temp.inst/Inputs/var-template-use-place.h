#pragma once
extern "C" [[noreturn]] void _Exit(int);
// `T<N>` counts its own constructions, so that each use place has a cell.
inline int made[100], gone[100];
template<int N> struct T { int id; T() : id(N) { ++made[N]; } ~T() { ++gone[N]; } };
// No default constructor: a definition that should not be instantiated is an error.
template<int N> struct ND { int id; ND(int); };
// `m`, `i` are defined after the uses, `b`, `d` before them.
struct M {
  template<class X> static X m;
  template<class X> static X i;
  template<class X> static X b;
};
template<class X> X M::b;
template<class X> X d = X();
template<class X> X *address_of(X &x) { return &x; }
template<auto *P> struct A { static int f() { return P->id; } };
template<auto *P> int fa() { return P->id; }
