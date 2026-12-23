// [basic.lookup.qual.general]/2: names inside the template-argument list of a
// member-access qualifier are looked up in the enclosing context, not in the
// object's class; names present only in the object's class are rejected
// (WP-5523).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 15:24 error "use of undeclared identifier 'Zed'"
//@ diag: 20:54 error "no type named 'Arg' in 'NoArg'"

template<class U> struct X { int k() { return U::v; } };
struct Tag { static const int v = 1; };
struct D : X<Tag> { struct Zed { using Tg = Tag; }; };
int f(D* d) {
  return d->template X<Zed::Tg>::k();
}

struct NoArg {};
struct A : X<Tag> { struct NoArg { using Arg = Tag; }; };
int g(A* ap) { return ap->template X<typename NoArg::Arg>::k(); }
