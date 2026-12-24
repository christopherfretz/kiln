// [class.friend]/1, [except.spec]/4: an overrider with too lax an exception
// specification is reported once, in its own class, not again for a class
// that befriends it (WP-5993).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 9:20 error "exception specification of overriding function is more lax than base version"
//@ diag: 8:24 note "overridden virtual function is here"
struct B { virtual int m() noexcept; };
struct D : B { int m(); };
struct P { friend int D::m(); };
