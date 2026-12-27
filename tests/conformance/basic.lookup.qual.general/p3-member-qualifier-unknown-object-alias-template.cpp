// [temp.dep.type]/5, [temp.res.general]/6: `M` has no base, so no instantiation finds an `A`
// in it (ill-formed, no diagnostic required). The lines are accepted until they are
// instantiated all the same when the object's type is written with an alias template or
// `__typeof__`. The same objects with the type written `M *` are an error, in
// p3-member-qualifier-unknown-object-diag.cpp (WP-5817).
//@ skip(clang): clang 19 and 22 reject every line at the definition
//@ expect: compile-ok
template <class U> using Id = U;
template <class T> struct C {
  struct M {
    template <class U> using Ptr = M *;
    int cast() { return ((Id<M> *)0)->A::m(); }
    int cast_static() { return static_cast<Id<M *>>(0)->A::m(); }
    int cast_member_alias() { return ((Ptr<int>)0)->A::m(); }
    int cast_typeof() { return ((__typeof__(M) *)0)->A::m(); }
    int param(Id<M> *q) { return q->A::m(); }
    int var() { Id<M *> q = 0; return q->A::m(); }
    int var_typeof() { __typeof__(M) *q = 0; return q->A::m(); }
    Id<M> *p;
    int member() { return p->A::m(); }
  };
};
