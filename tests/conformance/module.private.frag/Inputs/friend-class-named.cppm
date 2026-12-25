export module pvfm;

// Not exported; befriended where no `export` is involved.
export struct E;
int g(E &);
export E &make();

module :private;
struct E { friend int g(E &); int v = 0; };
int g(E &) { return 1; }
E e;
E &make() { return e; }
