// WP-5909: operands of `__builtin_constant_p` with a side effect that is not in
// an expression of the operand itself: the destructor of a temporary
// ([class.temporary]/4), the bound of a variable length array declared in a
// statement expression and the destructors of its elements, `__builtin_va_arg`.
extern "C" int printf(const char *, ...);
int calls;
int call(int i) { ++calls; return i; }
struct D { int k; ~D() { ++calls; } };
struct Base : D { int j; };
struct Member { D d; int j; };
struct Default { int j = D{3}.k; };

// Nothing here is evaluated that destroys or calls anything.
int unselected(int a) { return __builtin_constant_p(_Generic(1, int: a, default: D{3}.k)); }
int unevaluated(int a) { return __builtin_constant_p(noexcept(D{3}) + a); }
int plain_bound(int a) { return __builtin_constant_p(({ int v[a]; a; })); }
int outer_bound(int a) {
  typedef int V[call(a)];
  --calls;
  return __builtin_constant_p(({ V v; a; }));
}
int literal(int a) { return __builtin_constant_p(((int[2]){a, a})[0]); }

int plain() { return __builtin_constant_p(D{3}.k); }
int conditional(int a) { return __builtin_constant_p((a > 5 ? D{1} : D{2}).k); }
int base() { return __builtin_constant_p(Base{{3}, 1}.j); }
int member() { return __builtin_constant_p(Member{{3}, 1}.j); }
int array() { return __builtin_constant_p(((D[2]){{1}, {2}})[0].k); }
int in_default() { return __builtin_constant_p(Default{}.j); }
int generic(int a) { return __builtin_constant_p(_Generic(1, int: D{3}.k, default: a)); }
int chosen(int a) { return __builtin_constant_p(__builtin_choose_expr(1, D{3}.k, a)); }

int variable(int a) { return __builtin_constant_p(({ int v[call(a)]; a; })); }
int inner(int a) { return __builtin_constant_p(({ int v[2][call(a)]; a; })); }
int type_definition(int a) { return __builtin_constant_p(({ typedef int V[call(a)]; a; })); }
int alias(int a) { return __builtin_constant_p(({ using V = int[call(a)]; a; })); }
int unknown_bound(int a) { return __builtin_constant_p(({ typedef int V[][call(a)]; a; })); }
template <class T> int in_template(T a) {
  return __builtin_constant_p(({ int v[2][call(a)]; a; }));
}
auto in_lambda = [](auto a) { return __builtin_constant_p(({ int v[2][call(a)]; a; })); };
int in_loop(int a) { return __builtin_constant_p(({ for (int v[call(a)]; a > 5;) ; a; })); }

int destroyed(int a) { return __builtin_constant_p(({ D v[a]; a; })); }
int destroyed_rows(int a) { return __builtin_constant_p(({ D v[a][2]; a; })); }
int destroyed_columns(int a) { return __builtin_constant_p(({ D v[2][a]; a; })); }
int destroyed_alias(int a) { return __builtin_constant_p(({ typedef Base V[a]; V v; a; })); }
int destroyed_in_loop(int a) { return __builtin_constant_p(({ for (Member v[a]; a > 5;) ; a; })); }

// The next argument is still the first one.
int argument(int count, ...) {
  __builtin_va_list list;
  __builtin_va_start(list, count);
  int answer = __builtin_constant_p(({ __builtin_va_arg(list, int); }));
  int next = __builtin_va_arg(list, int);
  __builtin_va_end(list);
  return 10 * answer + next;
}

int main() {
  printf("%d%d%d%d%d %d ", unselected(3), unevaluated(3), plain_bound(3), outer_bound(3),
         literal(3), calls);
  printf("%d%d%d%d%d%d%d%d ", plain(), conditional(3), base(), member(), array(), in_default(),
         generic(3), chosen(3));
  printf("%d%d%d%d%d%d%d%d ", variable(3), inner(3), type_definition(3), alias(3),
         unknown_bound(3), in_template(3), in_lambda(3), in_loop(3));
  printf("%d%d%d%d%d ", destroyed(3), destroyed_rows(3), destroyed_columns(3),
         destroyed_alias(3), destroyed_in_loop(3));
  printf("%d %d\n", argument(2, 1, 2), calls);
}
