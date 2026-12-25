export module fef;

// Internal linkage: no importer finds it ([basic.link]/14).
export namespace internal { struct E; E &make(); int use(E &); }
namespace internal {
static int g(E &);
export struct E { friend int g(E &); int v = 0; };
static int g(E &) { return 1; }
int use(E &e) { return g(e); }
E e;
E &make() { return e; }
}

// The friend first, then `export`: exported ([module.interface]/6), also for
// a using-declaration (/5).
namespace exported { export struct E { friend int g(E); }; export int g(E); int g(E) { return 1; } }
export using exported::g;
