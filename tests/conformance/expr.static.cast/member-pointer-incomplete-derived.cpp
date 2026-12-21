// [expr.static.cast]/12: static_cast between pointers to members when the
// derived class is incomplete (never defined) is diagnosed in both directions.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:39 error "static_cast from 'int Inc::*' to 'int Base::*' is not allowed"
//@ diag: 12:41 error "static_cast from 'int Base::*' to 'int Inc::*' is not allowed"
struct Base {
  int b;
};
struct Inc;
int Base::* up(int Inc::* p) { return static_cast<int Base::*>(p); }
int Inc::* down(int Base::* p) { return static_cast<int Inc::*>(p); }
