module;
struct GE { friend int gmf(GE); };
inline int gmf(GE) { return 1; }
export module fne;
export import :part;
export using ::GE;

// Declared first without `export`, then as a friend of an exported class.
export namespace plain_first { struct E; }
namespace plain_first {
int g(E);
int h(E *);
struct Other;
}
export namespace plain_first {
struct E { friend int g(E); };
struct C { friend int h(E *); };
}
namespace plain_first {
int g(E) { return 1; }
int h(E *) { return 1; }
}
export int uses_plain_first(plain_first::E e) { return (plain_first::g)(e) + (plain_first::h)(&e); }

// The friend is the definition, in an `export` block.
namespace defined { export struct E; int g(E); export { struct E { friend int g(E) { return 1; } }; } }

// The friend declaration first.
namespace friend_first {
export struct E { friend int g(E); };
export struct C { friend int h(E *); };
int g(E) { return 1; }
int h(E *) { return 1; }
}

// Friends of two classes.
namespace two {
export struct E;
struct B { friend int g(E); };
export struct E { friend int g(E); };
int g(E) { return 1; }
}

// Friend function templates.
namespace tmpl {
template <class T> int g(T);
template <class T> int h(T);
export struct E { template <class T> friend int g(T); };
export struct C { template <class T> friend int h(T); };
template <class T> int g(T) { return 1; }
template <class T> int h(T) { return 1; }
}

// A friend an instantiation declares, inside an `export` and outside one.
namespace inst {
export template <class T> struct E;
int g(E<int>);
int g(E<long>);
export template <class T> struct E { friend int g(E); };
export constexpr int in = sizeof(E<int>);
constexpr int out = sizeof(E<long>);
int g(E<int>) { return 1; }
int g(E<long>) { return 1; }
export template <int N> struct Tag { friend auto flag(Tag); };
export template <class T, int N> struct X { T *p; friend auto flag(Tag<N>) { return 1; } };
constexpr int a = sizeof(X<int, 1>);
export constexpr int b = sizeof(Tag<1>);
constexpr int c = sizeof(Tag<2>);
export constexpr int d = sizeof(X<int, 2>);
}

// A friend of a class that is reachable and not exported.
namespace reach {
struct E { friend int g(E); };
int g(E) { return 1; }
export inline E make() { return {}; }
}

// Exported by a declaration at namespace scope: found by name.
namespace exported {
export struct E { friend int g(E); };
export int g(E);
int g(E) { return 1; }
export struct F;
export int h(F);
export struct F { friend int h(F); };
int h(F) { return 1; }
}

// An exported linkage specification: `g` is attached to the global module and
// was declared first without `export`.
extern "C++" { struct LE; int lg(LE); }
export extern "C++" { struct LE { friend int lg(LE); }; }
extern "C++" { int lg(LE) { return 1; } }

// A friend of a class that is not exported: not found, like any other function.
struct Inner { friend int inner(int); };
int inner(int) { return 1; }
