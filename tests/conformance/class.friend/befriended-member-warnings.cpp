// [class.friend]/1, [class.virtual]/2, [depr.impldec]/1: a befriended member
// function of another class overrides and hides nothing in the befriending
// class, and is no copy operation of it: no -Winconsistent-missing-override,
// -Woverloaded-virtual or -Wdeprecated-copy for the class P..., and all three
// for the classes whose own members they are (WP-5993).
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wall -Wextra
//@ diag: 17:38 warning "'m' overrides a member function but is not marked 'override'"
//@ diag: 16:24 note "overridden virtual function is here"
//@ diag: 20:29 warning "'D2::m' hides overloaded virtual function"
//@ diag: 16:24 note "hidden overloaded virtual function 'B::m' declared here"
//@ diag: 23:15 warning "definition of implicit copy constructor for 'C' is deprecated"
//@ diag: 26:22 note "in implicit copy constructor for 'C' first required here"

struct B { virtual int m(); virtual int n(); };
struct D : B { int n() override; int m(); };
struct P : B { friend int D::m(); int n() override; };

struct D2 : B { virtual int m(int); };
struct P2 : B { friend int D2::m(int); };

struct C { C& operator=(const C&); int i; };
struct P3 { friend C& C::operator=(const C&); int i; };

void c(C& a) { C b = a; b = a; }
void p(P3& a) { P3 b = a; b = a; }
