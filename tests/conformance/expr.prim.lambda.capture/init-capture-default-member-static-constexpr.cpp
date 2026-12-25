// [class.temporary]/6, [expr.const]: a constexpr closure of static storage
// duration that captures `E(1)` refers to a temporary that its
// initializer destroys: not a constant expression.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13:16 error "constexpr variable 'a' must be initialized by a constant expression"
//@ diag: 14:16 error "constexpr variable 'b' must be initialized by a constant expression"
//@ diag: 15:16 error "variable does not have a constant initializer"
//@ diag: 17:25 error "constexpr variable 'd' must be initialized by a constant expression"
struct Z { int v; };
constexpr Z mz(int i) { return Z{i}; }
struct E { int k; const Z &r = mz(1); };
constexpr auto a = [a = E(1)] {};
constexpr auto b = [&a = static_cast<const E &>(E(1))] {};
constinit auto c = [a = E(1)] {};
template <class T> int f() {
  static constexpr auto d = [a = T(1)] {};
  return d(), 0;
}
int x = f<E>();
