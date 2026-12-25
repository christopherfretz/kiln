export module fcb;

struct Result { char c; operator int() { return c; } };
template <class T> T &object();
export template <class T> int call(T &t) { return g(t); }
export template <class T> constexpr int size() { return sizeof(g(object<T>())); }
export template <class T> auto deduced(T &t) { return g(t); }
export template <class T> int by_default(T &t, int x = sizeof(g(object<T>()))) { return x; }
export template <class T> struct Init { int x = sizeof(g(object<T>())); };
template <class T> concept one = sizeof(g(object<T>())) == 1;
export template <class T> void may_throw(T &) noexcept(sizeof(g(object<T>())) == 1) {}
export template <class T> int variable = sizeof(g(object<T>()));
export template <class T> struct Virtual { virtual int f() { return sizeof(g(object<T>())); } virtual ~Virtual() {} };

// What the unit requires of the templates above, it requires through this one.
template <class T> int all(T &t) {
  Virtual<T> v;
  Virtual<T> *volatile p = &v;
  return (call(t) == 1) + (size<T>() == 1) + (deduced(t) == 1) + (by_default(t) == 1) + (Init<T>{}.x == 1) +
         one<T> + noexcept(may_throw(t)) + (variable<T> == 1) + (p->f() == 1);
}
export struct E;
export E &make();
export int in();
export struct F;
export F &make_f();
export int in_f();

module :private;
struct E { friend Result g(E &) { return {1}; } } e;
E &make() { return e; }
int in() { return all(e); }

// Such a unit's functions with internal linkage are found as well.
struct F {} f;
static Result g(F &) { return {1}; }
F &make_f() { return f; }
int in_f() { return all(f); }
