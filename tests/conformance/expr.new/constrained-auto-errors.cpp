// [expr.new]/2, [dcl.type.auto.deduct]: constrained placeholders in
// new-expressions must satisfy their type-constraint against the deduced
// placeholder type (`auto`, braced `auto`, `const C auto`, `C auto*`,
// `C auto S::*`, `C decltype(auto)`, `C<Args...> auto`, placement and
// parenthesized type-ids, and deferred placeholder-return function
// template-ids).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 72:17 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 73:17 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 74:23 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 75:23 error "deduced type 'int' does not satisfy 'IsConstInt'"
//@ diag: 53:41 note "because '__is_same(int, const int)' evaluated to false"
//@ diag: 76:17 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 77:17 error "deduced type 'int' does not satisfy 'IsIntPtr'"
//@ diag: 54:39 note "because '__is_same(int, int *)' evaluated to false"
//@ diag: 78:17 error "deduced type 'const int' does not satisfy 'IsInt'"
//@ diag: 52:36 note "because '__is_same(const int, int)' evaluated to false"
//@ diag: 79:17 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 80:17 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 81:18 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 82:18 error "deduced type 'double' does not satisfy 'IsRef'"
//@ diag: 55:36 note "because '__is_same(double, double &)' evaluated to false"
//@ diag: 83:18 error "deduced type 'double &' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double &) <= 4' (8 <= 4) evaluated to false"
//@ diag: 84:18 error "cannot allocate reference type 'double &' with new"
//@ diag: 85:18 error "deduced type 'double' does not satisfy 'Same<int>'"
//@ diag: 56:44 note "because '__is_same(double, int)' evaluated to false"
//@ diag: 86:24 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 87:19 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 88:25 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 51:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 89:18 error "deduced type 'double (*)()' does not satisfy 'IsIntFnPtr'"
//@ diag: 57:41 note "because '__is_same(double (*)(), int (*)())' evaluated to false"

namespace std {
using size_t = decltype(sizeof(0));
}
void *operator new(std::size_t, void *p) noexcept { return p; }

template <class T> concept Small = sizeof(T) <= 4;
template <class T> concept IsInt = __is_same(T, int);
template <class T> concept IsConstInt = __is_same(T, const int);
template <class T> concept IsIntPtr = __is_same(T, int *);
template <class T> concept IsRef = __is_same(T, double &);
template <class T, class U> concept Same = __is_same(T, U);
template <class T> concept IsIntFnPtr = __is_same(T, int (*)());

struct S {
  double d;
  int i;
};

template <class T> auto h() { return T{}; }

void test_basic_and_compound() {
  double d = 1.0;
  int i = 1;
  const int ci = 1;
  alignas(double) char buf[16];

  auto a1 = new Small auto(1.0);
  auto a2 = new Small auto{1.0};
  auto a3 = new const Small auto(1.0);
  auto a4 = new const IsConstInt auto(1);
  auto a5 = new Small auto *(&d);
  auto a6 = new IsIntPtr auto *(&i);
  auto a7 = new IsInt auto *(&ci);
  auto a8 = new Small auto S::*(&S::d);
  auto a9 = new Small decltype(auto)(1.0);
  auto a10 = new Small decltype(auto)(d);
  auto a11 = new IsRef decltype(auto)(d);
  auto a12 = new Small decltype(auto)((d));
  auto a13 = new IsRef decltype(auto)((d));
  auto a14 = new Same<int> auto(1.0);
  auto a15 = new (buf) Small auto(1.0);
  auto a16 = new (Small auto)(1.0);
  auto a17 = new (const Small auto)(1.0);
  auto a18 = new IsIntFnPtr auto(&h<double>);
  (void)a1; (void)a2; (void)a3; (void)a4; (void)a5;
  (void)a6; (void)a7; (void)a8; (void)a9; (void)a10;
  (void)a11; (void)a12; (void)a13; (void)a14; (void)a15;
  (void)a16; (void)a17; (void)a18;
}
