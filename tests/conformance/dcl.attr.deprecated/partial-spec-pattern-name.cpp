// [dcl.attr.deprecated]/4, [temp.spec.partial], [class.friend] (WP-4884):
// under clang < 22, an elaborated-type-specifier naming a partial
// specialization's injected-class-name emits no deprecation diagnostic.
// See partial-spec-pattern-name-clang22.cpp for clang >= 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang<22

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
