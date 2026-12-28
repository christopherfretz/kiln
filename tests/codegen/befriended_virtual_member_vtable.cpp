// [class.friend]/1, Itanium C++ ABI 5.2.3 (key functions), 2.5: a befriended
// virtual member function of another class is neither a slot of the
// befriending class's vtable nor its key function (WP-5993). P's key function
// is `f`, defined here: its vtable is emitted with `f` and `g`. K's is
// elsewhere, although the befriended M::m, first in K, is defined here: K's
// vtable is only declared. Q has none, and passes and returns in registers.
struct M { virtual int m(); virtual int pure() = 0; int x; };
struct P { friend int M::m(); virtual int f(); virtual int g(); int i; };
int P::f() { return 1; }
int M::m() { return 2; }
struct K { friend int M::m(); friend int M::pure(); virtual int k(); virtual int l() { return 3; } };
int call(K* k) { K* other = new K; return k->l() + other->l() + k->k(); }
struct Q { friend int M::m(); friend int M::pure(); int i; };
Q q{3};
Q id(Q a) { return a; }
int use(P* p) { return p->g() + id(q).i; }
struct D : M { int m() override; int pure() override; };
struct F final : M { friend int D::m(); int pure() override { return 4; } };
int through(F* f, D* d) { return f->m() + f->pure() + d->m(); }
