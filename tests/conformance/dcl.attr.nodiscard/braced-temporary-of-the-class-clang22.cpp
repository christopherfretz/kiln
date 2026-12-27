// [dcl.attr.nodiscard]/4: a discarded `T{y}` with a prvalue `y` of the class
// is reported at `T`, for the class's attribute as a value returned, not for
// that of `y`'s constructor or function (clang asks the braced list, which
// knows the class only; WP-6087).
//@ expect: compile-ok
//@ requires: clang>=22
//@ strict-diags
//@ diag: 35:3 warning "ignoring return value of type 'Type' declared with 'nodiscard' attribute: why"
//@ diag: 36:3 warning "ignoring return value of type 'Type' declared with 'nodiscard' attribute: why"
//@ diag: 37:3 warning "ignoring return value of type 'Type' declared with 'nodiscard' attribute: why"
//@ diag: 38:3 warning "ignoring return value of type 'Type' declared with 'nodiscard' attribute: why"
//@ diag: 39:3 warning "ignoring return value of type 'Bare' declared with 'nodiscard' attribute"
//@ diag: 40:3 warning "expression result unused"
//@ diag: 41:3 warning "expression result unused"
//@ diag: 42:3 warning "expression result unused"
struct [[nodiscard("why")]] Type {
  Type(int = 0);
  Type(const Type &);
  ~Type();
};
struct [[nodiscard]] Bare {
  Bare();
  Bare(const Bare &);
  ~Bare();
};
struct Ctor {
  [[nodiscard("ctor")]] Ctor(int = 0);
  Ctor(const Ctor &);
  ~Ctor();
};
[[nodiscard("fn")]] Type marked();
Type unmarked();
[[nodiscard("fn")]] Ctor made();
void f() {
  Type{Type{}};
  Type{(Type{})};
  Type{marked()};
  Type{unmarked()};
  Bare{Bare{}};
  Ctor{Ctor{}};
  Ctor{(Ctor{})};
  Ctor{made()};
  (void)Type{Type{}};
}
