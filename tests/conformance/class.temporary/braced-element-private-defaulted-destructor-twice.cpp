// [class.temporary]/4, [class.dtor]/15: a braced element that initializes the
// object itself is one temporary, so its private destructor is one error, as
// in clang and GCC. Kiln gives it twice where the element is in parentheses,
// after a comma or an arm of `?:` and the destructor is defaulted: it is
// trivial, so nothing marks the element as checked. This test pins the two
// errors until WP-6476 removes the second one.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): gives each error once; the second one is a known fault (WP-6476)
//@ diag: 26:31 error "temporary of type 'E' has private destructor"
//@ diag: 23:3 note "declared private here"
//@ diag: 26:30 error "temporary of type 'E' has private destructor"
//@ diag: 23:3 note "declared private here"
//@ diag: 27:30 error "temporary of type 'E' has private destructor"
//@ diag: 23:3 note "declared private here"
//@ diag: 27:24 error "temporary of type 'E' has private destructor"
//@ diag: 23:3 note "declared private here"
struct E {
  E();

private:
  ~E() = default;
};
void g();
void parentheses() { (void)E{(E{})}; }
void comma() { (void)E{(g(), E{})}; }
