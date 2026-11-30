// [expr.new]/8: second and later array bounds of a new-expression are
// converted constant expressions of type std::size_t.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 39:20 error "conversion from 'Amb' to "
//@ diag: 25:13 note "candidate function"
//@ diag: 26:13 note "candidate function"
//@ diag: 40:20 error "value of type 'Exp' is not implicitly convertible to "
//@ diag: 41:20 error "value of type 'Empty' is not implicitly convertible to "
//@ diag: 42:20 error "conversion from 'Dbl' to "
//@ diag: 43:20 error "no viable conversion from 'Ptr' to "
//@ diag: 31:24 note "candidate function"
//@ diag: 44:20 error "no viable conversion from 'CSE' to "
//@ diag: 33:24 note "candidate function"
//@ diag: 45:20 error "attempt to use a deleted function"
//@ diag: 34:24 note "'operator int' has been explicitly marked deleted here"
//@ diag: 46:20 error "array is too large ("
//@ diag: 47:20 error "array size is not a constant expression"
//@ diag: 47:20 note "non-constexpr function 'operator int' cannot be used in a constant expression"
//@ diag: 36:16 note "declared here"
struct CI { constexpr operator int() const { return 2; } };
struct TC { template <class T> constexpr operator T() const { return 2; } };
struct Amb {
  constexpr operator int() const { return 2; }
  constexpr operator long() const { return 2; }
};
struct Exp { explicit constexpr operator int() const { return 2; } };
struct Empty {};
struct Dbl { constexpr operator double() const { return 2.0; } };
struct Ptr { constexpr operator int*() const { return nullptr; } };
enum class SE { Two = 2 };
struct CSE { constexpr operator SE() const { return SE::Two; } };
struct Del { constexpr operator int() const = delete; };
struct Neg { constexpr operator int() const { return -1; } };
struct RunCI { operator int() const; };

void f() {
  (void)new int[1][Amb{}];
  (void)new int[1][Exp{}];
  (void)new int[1][Empty{}];
  (void)new int[1][Dbl{}];
  (void)new int[1][Ptr{}];
  (void)new int[1][CSE{}];
  (void)new int[1][Del{}];
  (void)new int[1][Neg{}];
  (void)new int[1][RunCI{}];

  auto p1 = new int[CI{}][CI{}];
  auto p2 = new int[RunCI{}][CI{}];
  auto p3 = new int[RunCI{}][TC{}];
  delete[] p1;
  delete[] p2;
  delete[] p3;
}
