// [class.abstract]/3: a cast to a reference that would bind a temporary of an
// abstract class is one error; the call on the result adds none.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 9:30 error "allocating an object of abstract class type 'const Y'"
//@ diag: 8:32 note "unimplemented pure virtual method 'f' in 'Y'"
struct Y { Y(int); virtual int f() = 0; };
int h() { return ((const Y &)1).f(); }
