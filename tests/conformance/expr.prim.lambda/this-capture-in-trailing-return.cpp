// [expr.prim.lambda.capture]/7, WP-3974: the nested use in the trailing return type captures this
// before the outer lambda body. Both captures warn at the same use.
//@ expect: compile-ok
//@ std: c++23
//@ strict-diags
//@ args: -Wdeprecated-this-capture
//@ diag: 19:45 warning "implicit capture of 'this' with a capture default of '=' is deprecated"
//@ diag: 19:33 note "add an explicit capture of 'this' to capture '*this' by reference"
//@ diag: 19:45 warning "implicit capture of 'this' with a capture default of '=' is deprecated"
//@ diag: 19:15 note "add an explicit capture of 'this' to capture '*this' by reference"
//@ diag: 19:45 warning "implicit capture of 'this' with a capture default of '=' is deprecated"
//@ diag: 23:17 note "in instantiation of member function 'S<int>::f' requested here"
//@ diag: 19:33 note "add an explicit capture of 'this' to capture '*this' by reference"
//@ diag: 19:45 warning "implicit capture of 'this' with a capture default of '=' is deprecated"
//@ diag: 19:15 note "add an explicit capture of 'this' to capture '*this' by reference"
template<class T> struct S {
  T m;
  T f() {
    auto q = [=]() -> decltype([=] { return m; }()) { return m; };
    return q();
  }
};
template struct S<int>;
