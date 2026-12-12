// [dcl.attr.deprecated]/4, [temp.spec.partial], [class.friend] (WP-4884):
// under clang >= 22, an elaborated-type-specifier naming a partial
// specialization's injected-class-name diagnoses deprecation naming the
// partial specialization with its written template arguments (preserving
// typedefs, qualifiers, written non-type expressions, and omitting defaults).
// See partial-spec-pattern-name.cpp for clang < 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ diag: 47:25 warning "'X<T *>' is deprecated: p"
//@ diag: 46:28 note "'X<T *>' has been explicitly marked deprecated here"
//@ diag: 52:31 warning "'XNoMsg<T *>' is deprecated"
//@ diag: 51:28 note "'XNoMsg<T *>' has been explicitly marked deprecated here"
//@ diag: 57:29 warning "'XGnu<T *>' is deprecated: g"
//@ diag: 56:41 note "'XGnu<T *>' has been explicitly marked deprecated here"
//@ diag: 69:28 warning "'PDef<T *>' is deprecated: d"
//@ diag: 68:28 note "'PDef<T *>' has been explicitly marked deprecated here"
//@ diag: 74:27 warning "'PTypedef<T *, I>' is deprecated: t"
//@ diag: 73:28 note "'PTypedef<T *, I>' has been explicitly marked deprecated here"
//@ diag: 79:29 warning "'PNttp<T *, 1 + 1>' is deprecated: n"
//@ diag: 78:28 note "'PNttp<T *, 1 + 1>' has been explicitly marked deprecated here"
//@ diag: 84:31 warning "'PAuto<T *, ns::A>' is deprecated: a"
//@ diag: 83:28 note "'PAuto<T *, ns::A>' has been explicitly marked deprecated here"
//@ diag: 87:31 warning "'PAuto<T *, true>' is deprecated: b"
//@ diag: 86:28 note "'PAuto<T *, true>' has been explicitly marked deprecated here"
//@ diag: 92:29 warning "'PPack<T *, Us...>' is deprecated: v"
//@ diag: 91:41 note "'PPack<T *, Us...>' has been explicitly marked deprecated here"
//@ diag: 97:28 warning "'PTtp<Box, T *>' is deprecated: tt"
//@ diag: 96:28 note "'PTtp<Box, T *>' has been explicitly marked deprecated here"
//@ diag: 102:29 warning "'PQual<T *, ns::S>' is deprecated: q"
//@ diag: 101:28 note "'PQual<T *, ns::S>' has been explicitly marked deprecated here"
//@ diag: 107:26 warning "'PDecl<const T *>' is deprecated: c"
//@ diag: 106:28 note "'PDecl<const T *>' has been explicitly marked deprecated here"
//@ diag: 110:28 warning "'PDecl<T (&)[4]>' is deprecated: arr"
//@ diag: 109:28 note "'PDecl<T (&)[4]>' has been explicitly marked deprecated here"
//@ diag: 113:27 warning "'PDecl<R (A)>' is deprecated: fn"
//@ diag: 112:37 note "'PDecl<R (A)>' has been explicitly marked deprecated here"
//@ diag: 119:32 warning "'PNested<T *>' is deprecated: nst"
//@ diag: 117:28 note "'PNested<T *>' has been explicitly marked deprecated here"
//@ diag: 126:27 warning "'Inner<U *>' is deprecated: i"
//@ diag: 125:30 note "'Inner<U *>' has been explicitly marked deprecated here"
//@ diag: 133:31 warning "'PRedecl<B *>' is deprecated: r"
//@ diag: 132:28 note "'PRedecl<B *>' has been explicitly marked deprecated here"

template<class T> struct X {};
template<class T> struct [[deprecated("p")]] X<T*> {
  friend void ge(struct X*);
};

template<class T> struct XNoMsg {};
template<class T> struct [[deprecated]] XNoMsg<T*> {
  friend void ge_nomsg(struct XNoMsg*);
};

template<class T> struct XGnu {};
template<class T> struct __attribute__((deprecated("g"))) XGnu<T*> {
  friend void ge_gnu(struct XGnu*);
};

using I = int;
namespace ns {
  struct S {};
  enum E { A = 5 };
}
template<class T> struct Box {};

template<class T, class U = int> struct PDef {};
template<class T> struct [[deprecated("d")]] PDef<T*> {
  friend void f_def(struct PDef*);
};

template<class T, class U> struct PTypedef {};
template<class T> struct [[deprecated("t")]] PTypedef<T*, I> {
  friend void f_td(struct PTypedef*);
};

template<class T, int N> struct PNttp {};
template<class T> struct [[deprecated("n")]] PNttp<T*, 1 + 1> {
  friend void f_nttp(struct PNttp*);
};

template<class T, auto V> struct PAuto {};
template<class T> struct [[deprecated("a")]] PAuto<T*, ns::A> {
  friend void f_auto_a(struct PAuto*);
};
template<class T> struct [[deprecated("b")]] PAuto<T*, true> {
  friend void f_auto_b(struct PAuto*);
};

template<class... Ts> struct PPack {};
template<class T, class... Us> struct [[deprecated("v")]] PPack<T*, Us...> {
  friend void f_pack(struct PPack*);
};

template<template<class> class TT, class T> struct PTtp {};
template<class T> struct [[deprecated("tt")]] PTtp<Box, T*> {
  friend void f_ttp(struct PTtp*);
};

template<class T, class U> struct PQual {};
template<class T> struct [[deprecated("q")]] PQual<T*, ns::S> {
  friend void f_qual(struct PQual*);
};

template<class T> struct PDecl {};
template<class T> struct [[deprecated("c")]] PDecl<const T*> {
  friend void f_c(struct PDecl*);
};
template<class T> struct [[deprecated("arr")]] PDecl<T(&)[4]> {
  friend void f_arr(struct PDecl*);
};
template<class R, class A> struct [[deprecated("fn")]] PDecl<R(A)> {
  friend void f_fn(struct PDecl*);
};

template<class T> struct PNested {};
template<class T> struct [[deprecated("nst")]] PNested<T*> {
  struct Child {
    friend void f_child(struct PNested*);
  };
};

template<class T> struct Outer {
  template<class U> struct Inner {};
  template<class U> struct [[deprecated("i")]] Inner<U*> {
    friend void fi(struct Inner*);
  };
};

template<class T> struct PRedecl {};
template<class A> struct PRedecl<A*>;
template<class B> struct [[deprecated("r")]] PRedecl<B*> {
  friend void f_redecl(struct PRedecl*);
};
