// [dcl.init.aggr]/7, [stmt.jump]/2, [expr.new]/20: an element that leaves a
// temporary with a destructor alive in the full-expression, then an element
// that can leave by a jump. The completed array is destroyed once, by its
// owner, and the path without the jump goes on after the array (WP-5995).
//@ expect: run
//@ std: c++20
//@ skip(clang): loses the path without the forward goto, and destroys the elements of new T[n] twice
//@ stdout: end of the block: +1+2-2-1e| +1-1|
//@ stdout: end of the block, constructor: +1+2-2-1e| +1-1|
//@ stdout: statement: +1+2s-2-1e| +1-1|
//@ stdout: statement, constructor: +1+2+3s-3-2-1e| +1-1|
//@ stdout: member: +1+2s-2-1e| +1-1|
//@ stdout: argument: +1+2-2-1se| +1-1|
//@ stdout: reference: +1+2s-2-1e| +1-1|
//@ stdout: goto and return: +1+2s-2-1e| +1-1|
//@ stdout: new[2]: +1+2-2-1e| +1-1|
//@ stdout: new[n]: +1+2-2-1se| +1-1|
//@ stdout: n elements: +1+2-2-1| +1-1|
//@ stdout: n elements, constructor: +1+2-2-1| +1-1|
//@ stdout: n rows: +1+2+3+4-4-3-2-1| +1+2+3-3-2-1|
//@ stdout: n classes: +1+2+3+4-4-3-2-1| +1+2+3-3-2-1|
//@ stdout: n elements in an arm: +1+2-2-1| +1-1|
//@ stdout: jump after new[n]: +1+2-2-1| +1+2-2-1|
//@ stdout: jump after new[0]: | |
//@ stdout: throw after new[n]: +1+2-2-1| +1+2c-2-1|
//@ stdout: throw after new[0]: | c|
//@ stdout: more elements: +1+2+3-3-2-1| +1-1|
//@ stdout: fewer: c|0
extern "C" int printf(const char*, ...);
int next, live;
struct M {
  int id;
  M() : id(++next) { ++live; printf("+%d", id); }
  M(const M&) : id(++next) { ++live; printf("+%d", id); }
  ~M() { --live; printf("-%d", id); id = 0; }
};
struct Tmp { ~Tmp() {} };
struct Y { M a; };
struct K { K() {} K(const K& o) : a(o.a) {} M a; };
struct A { Y a[2]; };
struct D { M m; D(const Tmp& = Tmp()) {} };
struct F { D d; int x; };
template <class T> T mk(const Tmp& = Tmp()) { return T{}; }
void fa(const A&) {}
int two = 2, three = 3;
int may_throw(bool k) { if (k) throw 1; return 0; }
#define E mk<Y>()
#define LEAVE(T, how) ({ if (k) how; T{}; })
// The array's block ends right after it.
void end(bool k) { { Y a[2] = {E, LEAVE(Y, goto out)}; } printf("e"); out:; }
void end_ctor(bool k) { { K a[2] = {mk<K>(), LEAVE(K, goto out)}; } printf("e"); out:; }
// A statement follows the array in its block.
void stmt(bool k) { { Y a[2] = {E, LEAVE(Y, goto out)}; printf("s"); } printf("e"); out:; }
void stmt_ctor(bool k) { { K a[3] = {mk<K>(), LEAVE(K, goto out)}; printf("s"); } printf("e"); out:; }
void member(bool k) { { A w{{E, LEAVE(Y, goto out)}}; printf("s"); } printf("e"); out:; }
void call(bool k) { { fa(A{{E, LEAVE(Y, goto out)}}); printf("s"); } printf("e"); out:; }
void reference(bool k) { { const Y(&r)[2] = {E, LEAVE(Y, goto out)}; printf("s"); } printf("e"); out:; }
void two_exits(bool k) { { Y a[2] = {E, ({ if (k) goto out; if (!two) return; Y{}; })}; printf("s"); } printf("e"); out:; }
void new_const(bool k) { { delete[] new Y[2]{E, LEAVE(Y, goto out)}; } printf("e"); out:; }
void new_goto(bool k) { { delete[] new Y[two]{E, LEAVE(Y, goto out)}; printf("s"); } printf("e"); out:; }
// As many elements as written: the loop over the rest does not run.
void new_full(bool k) { delete[] new Y[two]{E, LEAVE(Y, return)}; }
void new_full_ctor(bool k) { delete[] new K[two]{mk<K>(), LEAVE(K, return)}; }
void new_full_rows(bool k) { delete[] new Y[two][2]{{E, Y{}}, {Y{}, LEAVE(Y, return)}}; }
void new_full_class(bool k) { delete[] new A[two]{{{E, Y{}}}, {{Y{}, LEAVE(Y, return)}}}; }
void new_full_arm(bool k) { delete[] (two ? new Y[two]{E, LEAVE(Y, return)} : nullptr); }
// The jump comes after the complete new-expression.
void later_jump(bool k) {
  Y* p;
  (void)(p = new Y[two]{E, E}, ({ if (k) { delete[] p; return; } 0; }));
  delete[] p;
}
void later_jump_none(bool k) {
  F* p;
  (void)(p = new F[two - 2]{}, ({ if (k) { delete[] p; return; } 0; }));
  delete[] p;
}
void later_throw(bool k) {
  Y* p;
  try { (void)(p = new Y[two]{E, E}, may_throw(k)); } catch (int) { printf("c"); }
  delete[] p;
}
void later_throw_none(bool k) {
  F* p;
  try { (void)(p = new F[two - 2]{}, may_throw(k)); } catch (int) { printf("c"); }
  delete[] p;
}
// More elements than written.
void new_more(bool k) { delete[] new Y[three]{E, LEAVE(Y, return)}; }
// Fewer than written: nothing is constructed.
void new_few() { delete[] new Y[two - 1]{E, ({ if (!two) return; Y{}; })}; }
// Prints made (+) and destroyed (-) objects.
// The jump is not taken, then taken; `s`: the statement after the array ran,
// `e`: the statement after its block ran.
#define ROW(name, ...)                          \
  printf("%s: ", name);                         \
  for (int i = 0; i < 2; ++i) {                 \
    next = 0;                                   \
    __VA_ARGS__(i);                             \
    printf(i ? "|\n" : "| ");                   \
  }
int main() {
  ROW("end of the block", end)
  ROW("end of the block, constructor", end_ctor)
  ROW("statement", stmt)
  ROW("statement, constructor", stmt_ctor)
  ROW("member", member)
  ROW("argument", call)
  ROW("reference", reference)
  ROW("goto and return", two_exits)
  ROW("new[2]", new_const)
  ROW("new[n]", new_goto)
  ROW("n elements", new_full)
  ROW("n elements, constructor", new_full_ctor)
  ROW("n rows", new_full_rows)
  ROW("n classes", new_full_class)
  ROW("n elements in an arm", new_full_arm)
  ROW("jump after new[n]", later_jump)
  ROW("jump after new[0]", later_jump_none)
  ROW("throw after new[n]", later_throw)
  ROW("throw after new[0]", later_throw_none)
  ROW("more elements", new_more)
  printf("fewer: ");
  try { new_few(); } catch (...) { printf("c"); }
  printf("|%d\n", live);
}
