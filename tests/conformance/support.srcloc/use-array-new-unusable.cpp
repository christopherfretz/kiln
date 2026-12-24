// [expr.new]/9, [dcl.init.aggr]/5, spec/ast.md §5.8 "Position" (WP-6073):
// a list shorter than the bound of an array new-expression needs a default
// constructor for the elements it leaves out, also where the bound holds a
// source location. use-array-new-unusable-run.cpp has the full lists.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 17:62 error "calling a private constructor of class 'Private'"
//@ diag: 18:62 error "call to deleted constructor of 'Deleted'"
//@ diag: 19:64 error "chosen constructor is explicit in copy-initialization"
//@ diag: 20:58 error "calling a private constructor of class 'Private'"
//@ diag: 21:62 error "no matching constructor for initialization of 'Missing'"
constexpr int line(int l = __builtin_LINE()) { return l; }
class Private { Private(); public: Private(int); };
struct Deleted { Deleted(int); Deleted() = delete; };
struct Explicit { Explicit(int); explicit Explicit(); };
struct Missing { Missing(int); };
struct A { Private *p = new Private[line() < 50 ? 3 : 3]{1, 2}; };
struct B { Deleted *p = new Deleted[line() < 50 ? 3 : 3]{1, 2}; };
struct C { Explicit *p = new Explicit[line() < 50 ? 3 : 3]{1, 2}; };
void f(Private *p = new Private[line() < 50 ? 3 : 2]{1, 2});
struct D { Missing *p = new Missing[line() < 50 ? 3 : 3]{1, 2}; };
