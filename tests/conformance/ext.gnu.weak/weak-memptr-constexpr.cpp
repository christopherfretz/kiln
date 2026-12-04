// [expr.const]/10, GNU `weak`, clang `weak_import` (WP-4376): a pointer to a
// weak member function may resolve to null at link time, so equality
// comparisons involving it fail constant evaluation with clang's
// `note_constexpr_mem_pointer_weak_comparison`, and boolean conversions fail
// quietly (`EvalMemberPointerAsBool`), matching clang 19 and 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 54:16 error "constexpr variable 'c1' must be initialized by a constant expression"
//@ diag: 54:31 note "comparison against pointer to weak member 'ns::S::a' can only be performed at runtime"
//@ diag: 55:16 error "constexpr variable 'c2' must be initialized by a constant expression"
//@ diag: 55:31 note "comparison against pointer to weak member 'ns::S::a' can only be performed at runtime"
//@ diag: 56:16 error "constexpr variable 'c3' must be initialized by a constant expression"
//@ diag: 56:31 note "comparison against pointer to weak member 'ns::S::a' can only be performed at runtime"
//@ diag: 57:16 error "constexpr variable 'c4' must be initialized by a constant expression"
//@ diag: 57:31 note "comparison against pointer to weak member 'ns::S::a' can only be performed at runtime"
//@ diag: 58:16 error "constexpr variable 'c5' must be initialized by a constant expression"
//@ diag: 58:31 note "comparison against pointer to weak member 'ns::S::v' can only be performed at runtime"
//@ diag: 59:16 error "constexpr variable 'c6' must be initialized by a constant expression"
//@ diag: 59:31 note "comparison against pointer to weak member 'ns::S::v' can only be performed at runtime"
//@ diag: 60:16 error "constexpr variable 'c7' must be initialized by a constant expression"
//@ diag: 61:16 error "constexpr variable 'c8' must be initialized by a constant expression"
//@ diag: 62:16 error "constexpr variable 'c9' must be initialized by a constant expression"
//@ diag: 62:63 note "comparison against pointer to weak member 'ns::S::a' can only be performed at runtime"
//@ diag: 63:16 error "constexpr variable 'c10' must be initialized by a constant expression"
//@ diag: 64:16 error "constexpr variable 'c11' must be initialized by a constant expression"
//@ diag: 64:33 note "comparison against pointer to weak member 'ns::S::a' can only be performed at runtime"
//@ diag: 65:16 error "constexpr variable 'c12' must be initialized by a constant expression"
//@ diag: 65:30 note "comparison against pointer to weak member 'ns::S::wi' can only be performed at runtime"
//@ diag: 66:16 error "constexpr variable 'c13' must be initialized by a constant expression"
//@ diag: 66:37 note "comparison against pointer to weak member 'ns::E<int>::m' can only be performed at runtime"
//@ diag: 67:16 error "constexpr variable 'c14' must be initialized by a constant expression"
//@ diag: 67:38 note "comparison against pointer to weak member 'ns::E<int>::wi' can only be performed at runtime"
//@ diag: 68:16 error "constexpr variable 'c15' must be initialized by a constant expression"
//@ diag: 68:38 note "comparison against pointer to weak member 'ns::S::tm<int>' can only be performed at runtime"
//@ diag: 70:15 error "constexpr variable 'c16' must be initialized by a constant expression"

namespace ns {
struct S {
  void a() __attribute__((weak));
  void b();
  void wi() __attribute__((weak_import));
  virtual void v() __attribute__((weak));
  virtual void v2();
  template <class T> void tm() __attribute__((weak));
};
struct D : S {};
template <class T> struct E {
  void m() __attribute__((weak));
  void wi() __attribute__((weak_import));
};
extern template struct E<int>;
}  // namespace ns

constexpr bool c1 = &ns::S::a != nullptr;
constexpr bool c2 = &ns::S::a == nullptr;
constexpr bool c3 = &ns::S::a == &ns::S::a;
constexpr bool c4 = &ns::S::a == &ns::S::b;
constexpr bool c5 = &ns::S::v != nullptr;
constexpr bool c6 = &ns::S::v == &ns::S::v;
constexpr bool c7 = static_cast<bool>(&ns::S::a);
constexpr bool c8 = static_cast<bool>(&ns::S::v);
constexpr bool c9 = static_cast<void (ns::D::*)()>(&ns::S::a) != nullptr;
constexpr bool c10 = static_cast<bool>(static_cast<void (ns::D::*)()>(&ns::S::a));
constexpr bool c11 = &ns::S::v2 == &ns::S::a;
constexpr bool c12 = nullptr != &ns::S::wi;
constexpr bool c13 = &ns::E<int>::m != nullptr;
constexpr bool c14 = &ns::E<int>::wi != nullptr;
constexpr bool c15 = &ns::S::tm<int> != nullptr;
constexpr int if_weak() { if (&ns::S::a) return 1; return 0; }
constexpr int c16 = if_weak();

constexpr void (ns::S::*pm)() = &ns::S::a;
constexpr bool ok1 = &ns::S::b != nullptr;
constexpr bool ok2 = static_cast<bool>(&ns::S::b);
constexpr bool ok3 = &ns::S::v2 != nullptr;
static_assert(ok1 && ok2 && ok3);
