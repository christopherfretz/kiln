export module fbe;

// A friend declaration first, then a block-scope `extern`: neither is a
// declaration at namespace scope without `export`.
export struct E { friend int g(E &); int v = 0; };
int f(E &e) { extern int g(E &); return g(e); }
export int g(E &);
int g(E &) { return 1; }

export namespace n { struct E { friend int g(E &); int v = 0; }; }
namespace n { int f(E &e) { extern int g(E &); return g(e); } }
export namespace n { int g(E &); }
int n::g(E &) { return 2; }
export int in(E &e, n::E &o) { return f(e) * 10 + f(o); }
