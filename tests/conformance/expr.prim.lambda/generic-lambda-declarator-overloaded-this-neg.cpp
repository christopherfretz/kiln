// [expr.prim.this]/2-3 (WP-4814): negative controls verifying that static
// member function declarators, generic lambdas inside static member functions
// or static data member initializers, and const-qualified member functions
// calling non-const overloads in generic lambda declarators remain rejected.
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 24:34 error "no matching function for call to object of type"
//@ diag: 25 error "call to"
//@ diag: 26:45 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 27 error "call to"
//@ diag: 31:45 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 32 error "call to"
//@ diag: 33:38 error "no matching function for call to object of type"

struct Base {
  long ov(int) { return 2; }
  char ov(double) { return 3; }
};

struct NonConst {
  int nc(int) { return 1; }
  int nc(double) { return 2; }
  int bad_const() const { return [this](auto x) -> decltype(nc(x)) { return 0; }(1); }
  static int bad_static_lam() { return [](auto x) -> decltype(nc(x)) { return 0; }(1); }
  static auto bad_static_decl() -> decltype(nc(1));
  static inline int bad_static_var = [](auto x) -> decltype(nc(x)) { return 0; }(1);
};

template <class T> struct TNeg : Base {
  static auto bad_static_decl() -> decltype(ov(1));
  static int bad_static_lam() { return [](auto x) -> decltype(ov(x)) { return 0; }(1); }
  int bad_const_lam() const { return [this](auto x) -> decltype(ov(x)) { return 0; }(1); }
};

void trigger() {
  TNeg<int> tn;
  (void)tn.bad_static_lam();
  (void)tn.bad_const_lam();
}
