// [stmt.expand]/5.2: promoting the iterator's deprecation still
// permits expansion of the body and diagnostics within it.
//@ expect: compile-fail
//@ args: -Werror=deprecated-declarations
//@ skip(clang): Clang lacks expansion statements
//@ strict-diags
//@ diag: 19:33 error "'begin' is deprecated: begin"
//@ diag: 13:5 note "'begin' has been explicitly marked deprecated here"
//@ diag: 20:19 error "static assertion failed due to requirement 'n == 2'"
//@ diag: 20:21 note "expression evaluates to '1 == 2'"

struct Range {
  [[deprecated("begin")]] constexpr int const* begin() const { return &value; }
  constexpr int const* end() const { return &value + 1; }
  int value = 1;
};

void check() {
  template for (constexpr int n : Range{}) {
    static_assert(n == 2);
  }
}
