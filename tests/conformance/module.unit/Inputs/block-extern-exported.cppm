module;
void fragment() { long gm(int); extern long gv; }
export module be_e;
export void plain() { int h1(int); extern int v1; extern int v2; int kind(int); int fr(int); int same(int); int blk(int); int blkfr(int); }
export namespace ns { inline void f() { int g1(int); }
template <class T> constexpr int exported(T) { extern int qv; return 1; }
template <class T> constexpr int in_lambda = [] { extern int lv; return 1; }();
template <class T> constexpr int specialized(T) { extern int sv; return 1; } }
export template <class T> constexpr int f(T) { long t1(T); extern int tv; return 1; }
export template <class T> struct Ok { friend int ok(T); };
namespace ns { template <class T> constexpr int hidden(T) { int hi(int); return 1; } }
export template <class T> constexpr int user(T t) { return ns::hidden(t); }
export template <class T> constexpr int lambda(T) { return [] { extern int lv; return 1; }(); }
export template <class T> constexpr int in_var = [] { extern int iv; return 1; }();
export constexpr int here = in_var<char>;
export template <class T> struct Explicit { void f() { int ex(int); extern int xv; } };
export template <class T> struct Twice { void f() { int tw(int); extern int tx; } void g() { extern int tx; } };
