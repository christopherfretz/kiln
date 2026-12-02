// [expr.const]/7, [class.dtor]/9 (C++20+): an in-class defaulted virtual
// destructor is implicitly constexpr, so a local variable of that class (or of
// a derived class with a defaulted/implicit destructor, or an array of it) has
// constant destruction and emits no destructor call. Non-constexpr, out-of-line
// defaulted, non-trivial-member, virtual-call-on-non-const, and explicit
// pointer destructor calls still emit a call. WP-3940.
//@ expect: ir
//@ std: c++20

struct S {
  virtual ~S() = default;
};
struct Sc {
  constexpr virtual ~Sc() = default;
};
struct Su {
  virtual ~Su() {}
};
struct Suc {
  constexpr virtual ~Suc() {}
};
struct Out {
  virtual ~Out();
};
struct NT {
  ~NT() {}
};
struct WithNT {
  NT m;
  virtual ~WithNT() = default;
};
struct Derived : S {
  ~Derived() = default;
};
struct DerivedImp : S {};
struct VCall {
  constexpr virtual int g() const { return 1; }
  constexpr virtual ~VCall() { g(); }
};

void local_defaulted() { S s; }
void local_constexpr_defaulted() { Sc s; }
void local_user_empty() { Su s; }
void local_constexpr_user_empty() { Suc s; }
void local_out_of_line() { Out s; }
void local_with_nt() { WithNT s; }
void local_derived() { Derived d; }
void local_derived_imp() { DerivedImp d; }
void local_vcall_nc() { VCall x; }
void local_vcall_c() { const VCall x; }
void local_arr() { S a[2]; }
void explicit_ptr() {
  S s;
  S *p = &s;
  p->~S();
}
Out::~Out() = default;
