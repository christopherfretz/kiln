export module pvfo;
export struct E;
export E &make();
export int from_unit();

module :private;
struct E { friend int g(E &) { return 1; } int v = 0; };
E e;
E &make() { return e; }
