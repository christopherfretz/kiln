// [stmt.jump]/2, [dcl.init.aggr]/7: when a later element of a braced array
// leaves by a jump out of a statement expression, the elements initialized
// so far are destroyed, once each, in reverse order. When the array
// completes, its owner destroys it (WP-5995).
//@ expect: run
//@ std: c++20
//@ stdout: return: +1-1| +1+2-2-1|
//@ stdout: break: +1-1| +1+2-2-1|
//@ stdout: goto: +1+2-2-1| +1+2+3-3-2-1|
//@ stdout: call: +1-1| +1+2-2-1|
//@ stdout: conditional: +1-1| +1+2-2-1|
//@ stdout: compound literal: +1-1| +1+2-2-1|
//@ stdout: plain element: +1-1| +1+2-2-1|
//@ stdout: filler: +1-1| +1+2+3+4-4-3-2-1|
//@ stdout: nested array: +1+2+3-3-2-1| +1+2+3+4-4-3-2-1|
//@ stdout: member: +1-1| +1+2-2-1|
//@ stdout: reference: +1-1| +1+2-2-1|
//@ stdout: range-for: +1-1| +1+2-2-1|
//@ stdout: in a conditional arm: +1-1| +1+2-2-1|
//@ stdout: new: +1-1| +1+2-2-1|
//@ stdout: new, run-time bound: +1-1| +1+2+3-3-2-1|
extern "C" int printf(const char*, ...);
namespace std {
template <class E> class initializer_list {
  const E* b;
  unsigned long n;
 public:
  const E* begin() const { return b; }
  const E* end() const { return b + n; }
};
}
int next;
struct M {
  int id;
  M() : id(++next) { printf("+%d", id); }
  M(const M&) : id(++next) { printf("+%d", id); }
  ~M() { printf("-%d", id); id = -id; }
};
struct Y { M a; };
struct A { Y a[2]; };
Y mk() { return Y{}; }
void f(const A&) {}
bool q = true;
int three = 3;
#define LEAVE(how) ({ if (k) how; Y{}; })
void by_return(bool k) { Y a[2] = {Y{Y{}}, LEAVE(return)}; }
void by_break(bool k) { do { Y a[2] = {Y{Y{}}, LEAVE(break)}; } while (0); }
void by_goto(bool k) {
  { Y a[3] = {Y{Y{}}, Y{(mk())}, LEAVE(goto out)}; }
out:;
}
void call(bool k) { Y a[2] = {Y{(mk())}, LEAVE(return)}; }
void conditional(bool k) { Y a[2] = {Y{q ? Y{} : mk()}, LEAVE(return)}; }
void literal(bool k) { Y a[2] = {(Y){Y{}}, LEAVE(return)}; }
void plain(bool k) { Y a[2] = {mk(), LEAVE(return)}; }
void filler(bool k) { Y a[4] = {Y{}, LEAVE(return)}; }
void nested(bool k) { Y a[2][2] = {{Y{Y{}}, mk()}, {Y{}, LEAVE(return)}}; }
void member(bool k) { A a{{Y{Y{}}, LEAVE(return)}}; }
void reference(bool k) { const A& r = A{{Y{Y{}}, LEAVE(return)}}; }
void range(bool k) { for (const Y& y : {Y{Y{}}, LEAVE(return)}) (void)y; }
void arm(bool k) { if (q) f(q ? A{{Y{Y{}}, LEAVE(return)}} : A{}); }
void new_array(bool k) { delete[] new Y[2]{Y{Y{}}, LEAVE(return)}; }
void new_bound(bool k) { delete[] new Y[three]{Y{Y{}}, LEAVE(return)}; }
// Leaves first, then completes the array.
void run(const char* name, void (*p)(bool)) {
  printf("%s: ", name);
  next = 0;
  p(true);
  printf("| ");
  next = 0;
  p(false);
  printf("|\n");
}
int main() {
  run("return", by_return);
  run("break", by_break);
  run("goto", by_goto);
  run("call", call);
  run("conditional", conditional);
  run("compound literal", literal);
  run("plain element", plain);
  run("filler", filler);
  run("nested array", nested);
  run("member", member);
  run("reference", reference);
  run("range-for", range);
  run("in a conditional arm", arm);
  run("new", new_array);
  run("new, run-time bound", new_bound);
}
