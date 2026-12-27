// [class.friend]/1, [class.copy.ctor]/6: the note that says why the implicit
// copy constructor is deleted points at the class's own move assignment
// operator, not at another class's that it befriends before it (WP-5993).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:18 error "call to implicitly-deleted copy constructor of 'Q'"
//@ diag: 11:6 note "copy constructor is implicitly deleted because 'Q' has a user-declared move assignment operator"
struct C { C& operator=(C&&); };
struct Q {
  friend C& C::operator=(C&&);
  Q& operator=(Q&&);
};
void f(Q& q) { Q c = q; }
