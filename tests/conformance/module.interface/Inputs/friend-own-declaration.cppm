export module foe;
export struct E {};
export struct C { friend int g(E &); };

// Declared first at namespace scope, the class reachable and not exported.
export namespace reachable { struct E; E &make(); }
namespace reachable { int g(E &); struct E { friend int g(E &); int v = 0; }; int g(E &) { return 1; } E e; E &make() { return e; } }
