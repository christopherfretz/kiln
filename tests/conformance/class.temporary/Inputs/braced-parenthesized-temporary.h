// The body of run-braced-parenthesized-temporary-destroyed-once-*.cpp: each
// line is a form, its value, the constructor and destructor calls it made,
// and the order of construction (+), copy (c), move (m) and destruction (-)
// around the form's own marks (|).
extern "C" int printf(const char *, ...);
int made, gone, at;
char order[64];
void mark(char c) { order[at++] = c; }
struct C {
  int n;
  C(int v = 1) : n(v) { ++made; mark('+'); }
  C(const C &o) : n(o.n) { ++made; mark('c'); }
  C(C &&o) : n(o.n) { ++made; mark('m'); }
  ~C() { ++gone; mark('-'); }
  int get() const { return n; }
};
struct D : C { D(int v) : C(v) {} };
struct Members {
  C a, b = C{(C{2})};
  C c[2] = {C{(C{3})}, C{C{4}}};
  Members() : a{C{(C{1})}} {}
};
int by_value(C c) { mark('|'); return c.n; }
int by_ref(const C &c) { mark('|'); return c.n; }
int by_rvalue(C &&c) { mark('|'); return c.n; }
C f() { return 6; }
C ret() { return C{(C{7})}; }
C ret_list() { return {C{(C{7})}}; }

#define FORM(name, ...) \
  { \
    made = gone = at = 0; \
    int r = 0; \
    { __VA_ARGS__; mark('|'); } \
    mark(0); \
    printf("%s: %d %d/%d %s\n", name, r, made, gone, order); \
  }

// `T` is `C`, dependent in the instantiation.
#define FORMS(T) \
  FORM("variable", T v = T{(T{1})}; r = v.n) \
  FORM("direct", T v(T{(T{1})}); r = v.n) \
  FORM("list", T v{T{(T{1})}}; r = v.n) \
  FORM("no parentheses", T v = T{T{1}}; r = v.n) \
  FORM("two pairs", T v = T{((T{1}))}; r = v.n) \
  FORM("nested", T v = T{(T{(T{1})})}; r = v.n) \
  FORM("conditional", T v = T{(k ? T{1} : T{2})}; r = v.n) \
  FORM("arms", T v = k ? T{(T{1})} : T{(T{2})}; r = v.n) \
  FORM("call", T v = T{(f())}; r = v.n) \
  FORM("comma", T v = T{(0, T{1})}; r = v.n) \
  FORM("cast", T v = T{static_cast<T>(T{1})}; r = v.n) \
  FORM("cast of it", T v = static_cast<T>(T{(T{1})}); r = v.n) \
  FORM("derived", T v = T{(D{1})}; r = v.n) \
  FORM("argument", r = by_value(T{(T{1})})) \
  FORM("const &", r = by_ref(T{(T{1})})) \
  FORM("&&", r = by_rvalue(T{(T{1})})) \
  FORM("return", r = ret().n) \
  FORM("return list", r = ret_list().n) \
  FORM("receiver", r = T{(T{1})}.get() + T{(T{2})}.n) \
  FORM("discarded", T{(T{1})}) \
  FORM("new", T *p = new T{T{(T{1})}}; r = p->n; delete p) \
  FORM("new array", T *p = new T[2]{T{(T{1})}, T{(T{2})}}; r = p[1].n; delete[] p) \
  FORM("array", T a[2] = {T{(T{1})}, T{(T{2})}}; r = a[1].n) \
  FORM("members", Members m; r = m.c[1].n) \
  FORM("throw", try { throw T{(T{1})}; } catch (const T &e) { r = e.n; }) \
  FORM("bound &&", T &&v = T{(T{1})}; mark('|'); r = v.n) \
  FORM("bound const &", const T &v = T{(T{1})}; mark('|'); r = v.n) \
  FORM("bound member", const int &v = T{(T{1})}.n; mark('|'); r = v) \
  FORM("capture", auto l = [v = T{(T{1})}] { return v.n; }; mark('|'); r = l())

template <class T> void dependent(bool k) { FORMS(T) }
int main() {
  bool k = at == 0;
  FORMS(C)
  printf("template\n");
  dependent<C>(k);
}
