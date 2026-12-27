// GNU: in C++ an array compound literal in a function is a temporary. Its
// elements are destroyed in reverse order at the end of the full-expression
// ([class.temporary]/4), or with the reference it is bound to (/6). They
// leaked where nothing materialized the literal, as when it is discarded (WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: literal of a construction: +2 -2
//@ stdout: list of a construction: +2 -2 +2 -2 +2 -2
//@ stdout: construction: +2 -2
//@ stdout: conversions: +7 +8 -8 -7 +7 +8 -8 -7 +5 +8 -8 -5
//@ stdout: unknown bound: +7 +8 +9 -9 -8 -7
//@ stdout: two dimensions: +1 +2 +3 +4 -4 -3 -2 -1 +1 +2 +3 +4 -4 -3 -2 -1
//@ stdout: aggregates: +1 +2 +3 +4 -4 -3 -2 -1
//@ stdout: no written element: +9 +9 -9 -9
//@ stdout: full-expression: +7 +8 -8 -7 | +7 +8 -8 -7 |
//@ stdout: comma: +7 +8 -8 -7 |
//@ stdout: statement expression: +7 +8 -8 -7 |
//@ stdout: pointer argument: +7 +8 [7] -8 -7 |
//@ stdout: reference argument: +7 +8 [7 8] -8 -7 +7 +8 [7 8] -8 -7
//@ stdout: conditional: +7 +8 [7] -8 -7 |
//@ stdout: index: +7 +8 [8] -8 -7 |
//@ stdout: two in one expression: +1 +2 [3] -2 -1
//@ stdout: temporaries in the list: +1 +1 +2 +2 -2 -1 -2 -1
//@ stdout: reference: +7 +8 [8] -8 -7
//@ stdout: rvalue reference: +7 +8 [8] -8 -7
//@ stdout: reference to an element: +7 +8 [8] -8 -7
//@ stdout: temporaries of members: +1 +2 -2 -1 |
//@ stdout: range: +7 +8 [7] [8] -8 -7
//@ stdout: loops: +0 -0 +1 -1 +0 -0 +1 -1
//@ stdout: member initializer: +1 +2 m1002 -2 -1 [1002] -1002
//@ stdout: an element throws: +7 +8 -8 -7 caught
//@ stdout: a later operand throws: +7 +8 -8 -7 caught
//@ stdout: in a template, dependent: +1 +2 -2 -1 +3 [3] -3 +4 [4] -4
//@ stdout: in a template, not dependent: +1 +2 -2 -1
//@ stdout: pack: +1 +2 +3 -3 -2 -1
//@ stdout: static reference: +7 +8 [8] -8 -7
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
struct Conv {
  operator C() const { return C(5); }
};
struct Pair {
  C a, b;
};
struct Filled {
  C c = 9;
};
struct Ref {
  const C &r;
};
struct Member {
  C c;
  Member() : c(((C[2]){1, 2})[1]) {}
};
struct Newline {
  ~Newline() { printf("\n"); }
} after_the_statics;
typedef C Two[2];
int k = 1;
int thrower() { throw 1; }
void pointer(const C *p) { printf(" [%d]", p->v); }
void by_ref(const C (&a)[2]) { printf(" [%d %d]", a[0].v, a[1].v); }
void by_rvalue_ref(C (&&a)[2]) { printf(" [%d %d]", a[0].v, a[1].v); }
template <class T> void dependent() {
  (T[2]){1, 2};
  pointer((T[1]){(T){T(3)}});
  const T(&r)[1] = (T[1]){4};
  printf(" [%d]", r[0].v);
}
template <class T> void nondependent() { (C[2]){1, C(2)}; }
template <class... T> void pack(T... x) { (C[]){x...}; }
#define FORM(name, ...) \
  { \
    printf("%s:", name); \
    { __VA_ARGS__; } \
    printf("\n"); \
  }
int main() {
  FORM("literal of a construction", (C[1]){(C){C(2)}})
  FORM("list of a construction", (C[1]){C{C(2)}}; (C[1]){C{(C(2))}}; (C[1]){{(C){C(2)}}})
  FORM("construction", (C[1]){C(2)})
  FORM("conversions", (C[2]){7, 8}; (Two){7, 8}; (C[2]){Conv(), 8})
  FORM("unknown bound", (C[]){7, 8, 9})
  FORM("two dimensions", (C[2][2]){{1, 2}, {3, 4}}; (C[2][2]){1, 2, 3, 4})
  FORM("aggregates", (Pair[2]){{1, 2}, {3, 4}})
  FORM("no written element", (Filled[2]){})
  FORM("full-expression", (C[2]){7, 8}; printf(" |"); (void)(C[2]){7, 8}; printf(" |"))
  FORM("comma", (void(), (C[2]){7, 8}); printf(" |"))
  FORM("statement expression", ({ (C[2]){7, 8}; }); printf(" |"))
  FORM("pointer argument", pointer((C[2]){7, 8}); printf(" |"))
  FORM("reference argument", by_ref((C[2]){7, 8}); by_rvalue_ref((C[2]){7, 8}))
  FORM("conditional", pointer(k ? (C[2]){7, 8} : (C[2]){3, 4}); printf(" |"))
  FORM("index", printf(" [%d]", ((C[2]){7, 8})[k].v); printf(" |"))
  FORM("two in one expression", printf(" [%d]", ((C[1]){1})[0].v + ((C[1]){2})[0].v))
  FORM("temporaries in the list", (C[2]){C(1).v, C(2).v})
  FORM("reference", const C(&r)[2] = (C[2]){7, 8}; printf(" [%d]", r[1].v))
  FORM("rvalue reference", auto &&r = ((C[2]){7, 8}); printf(" [%d]", r[1].v))
  FORM("reference to an element", const C &r = ((C[2]){7, 8})[1]; printf(" [%d]", r.v))
  FORM("temporaries of members", (Ref[2]){{C(1)}, {C(2)}}; printf(" |"))
  FORM("range", for (const C &c : (C[2]){7, 8}) printf(" [%d]", c.v))
  FORM("loops", for (int i = 0; i < 2; ++i)(C[1]){i}; int n = 0; while (((C[1]){n})[0].v < 1) ++n)
  FORM("member initializer", Member m; printf(" [%d]", m.c.v))
  FORM("an element throws", try { (C[3]){7, 8, thrower()}; } catch (int) { printf(" caught"); })
  FORM("a later operand throws", try { ((C[2]){7, 8})[0].v + thrower(); } catch (int) { printf(" caught"); })
  FORM("in a template, dependent", dependent<C>())
  FORM("in a template, not dependent", nondependent<int>())
  FORM("pack", pack(1, 2, 3))
  printf("static reference:");
  static const C(&r)[2] = (C[2]){7, 8};
  printf(" [%d]", r[1].v);
}
