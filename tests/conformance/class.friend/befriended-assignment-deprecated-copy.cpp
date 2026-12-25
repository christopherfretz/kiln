// [class.friend]/1, [depr.impldec]/1: the deprecated implicit copy is
// reported at the class's own copy assignment operator, not at another
// class's that it befriends before it. Its own is defaulted, so the warning is
// -Wdeprecated-copy, not -Wdeprecated-copy-with-user-provided-copy (WP-5993).
//@ expect: compile-fail
//@ strict-diags
//@ args: -Werror=deprecated-copy -Wdeprecated-copy-with-user-provided-copy
//@ diag: 13:6 error "definition of implicit copy constructor for 'Q' is deprecated because it has a user-declared copy assignment operator"
//@ diag: 16:22 note "in implicit copy constructor for 'Q' first required here"
struct C { C& operator=(const C&); int i; };
struct Q {
  friend C& C::operator=(const C&);
  Q& operator=(const Q&) = default;
  int i;
};
void f(Q& q) { Q c = q; }
