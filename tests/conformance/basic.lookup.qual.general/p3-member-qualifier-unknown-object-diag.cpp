// The counterparts of p3-member-qualifier-unknown-object.cpp: the object is known to be of
// the class `M` that is being defined, which has no base, so `A` is an error at the
// definition, for clang 19 and 22 and g++ 13, 14 and 16.1 (WP-5817).
//@ expect: compile-fail
//@ diag: 23 error "use of undeclared identifier 'A'"
//@ diag: 24 error "use of undeclared identifier 'A'"
//@ diag: 25 error "use of undeclared identifier 'A'"
//@ diag: 26 error "use of undeclared identifier 'A'"
//@ diag: 27 error "use of undeclared identifier 'A'"
//@ diag: 28 error "use of undeclared identifier 'A'"
//@ diag: 29 error "use of undeclared identifier 'A'"
//@ diag: 30 error "use of undeclared identifier 'A'"
//@ diag: 31 error "use of undeclared identifier 'A'"
//@ diag: 32 error "use of undeclared identifier 'A'"
//@ diag: 33 error "use of undeclared identifier 'A'"
//@ diag: 34 error "use of undeclared identifier 'A'"
//@ diag: 35 error "use of undeclared identifier 'A'"
//@ diag: 36 error "use of undeclared identifier 'A'"
template <class T> struct C {
  struct M {
    M *p;
    M &r;
    int member() { return p->A::m(); }
    int member_arrow(M *o) { return o->p->A::m(); }
    int reference_member() { return this->r.A::m(); }
    int this_() { return this->A::m(); }
    int paren(M *o) { return (o)->A::m(); }
    int deref(M *o) { return (*o).A::m(); }
    int data(M *o) { return o->A::d; }
    int two_names(M *o) { return o->A::X::m(); }
    int local(M *o) { M *q = o; return q->A::m(); }
    int local_reference(M &o) { M &q = o; return q.A::m(); }
    int var_typedef(M *o) { typedef M *Q; Q q = o; return q->A::m(); }
    int capture(M *o) { return [o] { return o->A::m(); }(); }
    int cast(void *o) { return ((M *)o)->A::m(); }
    int static_cast_(void *o) { return static_cast<M *>(o)->A::m(); }
  };
};
