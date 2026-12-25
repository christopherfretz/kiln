// [dcl.init.list]/3.9, [over.ics.list]: a braced argument `{x}` of a call
// or construction stays a braced-init-list when a template is instantiated,
// also when a reference parameter bound directly to `x`. `{{x}}` initializes
// a reference with a copy of `x`, and a deduced `T &&` has no conversion from
// `{x}`. Every statement gives in a function template, a member function of a
// class template and a generic lambda what it gives outside a template:
// the value read after `x` changed, and the copies, moves and destructions.
// All types are non-dependent. The first row is the code outside templates.
//@ expect: run
//@ std: c++14
//@ stdout: ok 41
extern "C" int printf(const char *, ...);
int copies, moves, dtors;
struct C {
  int v;
  C(int x) : v(x) {}
  C(const C &o) : v(o.v) { ++copies; }
  C(C &&o) : v(o.v) { ++moves; }
  ~C() { ++dtors; }
  C &operator=(const C &o) { v = o.v; copies += 10; return *this; }
  C &operator=(C &&o) { v = o.v; moves += 10; return *this; }
};
struct Copy {
  int v;
  Copy(int x) : v(x) {}
  Copy(const Copy &o) : v(o.v) { ++copies; }
  ~Copy() { ++dtors; }
};
struct Two {
  int v;
  Two(const C &c, int) : v(c.v) {}
  template <class T> Two(T &&, int) : v(77) {}
};
struct Pick {
  int v;
  Pick(const C &) : v(1) {}
  template <class T> Pick(T &&) : v(2) {}
};
struct Op {
  int k = 0;
  Op &operator=(const C &) { k = 1; return *this; }
  template <class T> Op &operator=(T &&) { k = 2; return *this; }
  int operator[](const C &) { return 1; }
  template <class T> int operator[](T &&) { return 2; }
  int operator()(const C &) { return 1; }
  template <class T> int operator()(T &&) { return 2; }
  int mem(const C &) { return 1; }
  template <class T> int mem(T &&) { return 2; }
};
struct Ref { const C &r; };
int pick(const C &) { return 1; }
template <class T> int pick(T &&) { return 2; }
int late(const C &r, C &l) { l.v = 9; return r.v; }
int taken(C &&r, C &l) { l.v = 9; return r.v; }
int value(C c) { return c.v; }
C &&mv(C &c) { return static_cast<C &&>(c); }
C glob(4);

struct Row { int v[6]; };
Row rows[64][4];
int at[4];
template <class F> void note(int ctx, F f) {
  copies = moves = dtors = 0;
  int v = f();
  rows[at[ctx]++][ctx] = {{v, copies, moves, dtors, 0, 0}};
}

#define BODIES(X)                                                             \
  X(const C &r = {{lv}}; lv.v = 9; return r.v;)                               \
  X(const C &r{{lv}}; lv.v = 9; return r.v;)                                  \
  X(const C &r = {lv}; lv.v = 9; return r.v;)                                 \
  X(const C &r = {{mv(lv)}}; lv.v = 9; return r.v;)                           \
  X(const C &r = {{C(1)}}; return r.v;)                                       \
  X(C &&r = {{lv}}; lv.v = 9; return r.v;)                                    \
  X(C &&r = {{mv(lv)}}; lv.v = 9; return r.v;)                                \
  X(C &&r = {mv(lv)}; lv.v = 9; return r.v;)                                  \
  X(C r = {{lv}}; lv.v = 9; return r.v;)                                      \
  X(C r{{lv}}; lv.v = 9; return r.v;)                                         \
  X(C r = {{C(1)}}; return r.v;)                                              \
  X(Copy a(2); const Copy &r = {{a}}; a.v = 9; return r.v;)                   \
  X(Copy a(2); Copy r = {{a}}; a.v = 9; return r.v;)                          \
  X(C c(5); c = {{lv}}; return c.v;)                                          \
  X(C c(5); c = {lv}; return c.v;)                                            \
  X(C c(5); c = {{C(1)}}; return c.v;)                                        \
  X(return late({{lv}}, lv);)                                                 \
  X(return late({lv}, lv);)                                                   \
  X(return late({{mv(lv)}}, lv);)                                             \
  X(return late({{C(1)}}, lv);)                                               \
  X(return taken({{lv}}, lv);)                                                \
  X(return taken({{mv(lv)}}, lv);)                                            \
  X(return value({{lv}});)                                                    \
  X(return value({{C(1)}});)                                                  \
  X(return [&]() -> C { return {{lv}}; }().v;)                                \
  X(return Two({{lv}}, 1).v;)                                                 \
  X(Two t{{lv}, 1}; return t.v;)                                              \
  X(Two t({lv}, 1); return t.v;)                                              \
  X(Two *t = new Two({{lv}}, 1); int v = t->v; delete t; return v;)           \
  X(Ref m = {{{lv}}}; lv.v = 9; return m.r.v;)                                \
  X(return pick({lv});)                                                       \
  X(return pick({mv(lv)});)                                                   \
  X(return pick({C(1)});)                                                     \
  X(return pick({glob});)                                                     \
  X(Pick p({lv}); return p.v;)                                                \
  X(Pick p{{lv}}; return p.v;)                                                \
  X(Op o; o = {lv}; return o.k;)                                              \
  X(Op o; return o[{lv}];)                                                    \
  X(Op o; return o({lv});)                                                    \
  X(Op o; return o.mem({lv});)                                                \
  X(struct M { Pick p; M(C &c) : p({c}) {} }; return M(lv).p.v;)

#define PLAIN(...) note(0, [] { C lv(2); __VA_ARGS__ });
#define IN_F(...) note(1, [] { C lv(2); __VA_ARGS__ });
#define IN_M(...) note(2, [] { C lv(2); __VA_ARGS__ });
#define IN_L(...) note(3, [] { C lv(2); __VA_ARGS__ });
void plain() { BODIES(PLAIN) }
template <class P> void in_function() { BODIES(IN_F) }
template <class P> struct S { void in_member() { BODIES(IN_M) } };

int main() {
  plain();
  in_function<int>();
  S<int>().in_member();
  [](auto) { BODIES(IN_L) }(0);
  bool ok = true;
  for (int i = 0; i < at[0]; ++i)
    for (int c = 1; c < 4; ++c)
      for (int k = 0; k < 4; ++k)
        if (rows[i][c].v[k] != rows[i][0].v[k]) {
          printf("statement %d context %d field %d: %d, outside a template %d\n", i, c, k,
                 rows[i][c].v[k], rows[i][0].v[k]);
          ok = false;
        }
  // Outside templates: an alias reads 9, a copy 2; `const C &` is chosen.
  int want[][3] = {{0, 2, 1}, {2, 9, 0}, {5, 2, 1}, {16, 2, 1}, {17, 9, 0}, {20, 2,
                   1}, {25, 2, 1}, {29, 2, 1}, {30, 1, 0}, {34, 1, 0}, {36, 1, 0},
                   {37, 1, 0}, {38, 1, 0}, {39, 1, 0}, {40, 1, 0}, {11, 2, 1}};
  for (auto &w : want)
    if (rows[w[0]][1].v[0] != w[1] || rows[w[0]][1].v[1] != w[2]) {
      printf("statement %d: %d, %d copies\n", w[0], rows[w[0]][1].v[0], rows[w[0]][1].v[1]);
      ok = false;
    }
  printf("%s %d\n", ok ? "ok" : "bad", at[1]);
  return !ok;
}
