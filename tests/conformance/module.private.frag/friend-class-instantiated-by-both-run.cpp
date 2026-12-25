// [temp.point]/7, [module.context]/1: the module's unit requires each of these
// specializations, through another one, so they have the meaning they have there,
// where the friend of a class of the private module fragment is found, also when
// the importer requires them too and has a function of its own; so are the unit's
// functions with internal linkage. What the importer required before the import
// is instantiated at the importer's end, and finds what is declared after the
// import (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: fcb=Inputs/friend-class-instantiated-by-both.cppm
struct Local {};
template <class T> int early(T t) { return after(t); }
int use() { return early(Local{}); }
import fcb;
int after(Local) { return 1; }

struct Any { template <class T> Any(T &) {} };
struct Nine { char c[9]; operator int() { return 9; } };
Nine g(Any) { return {}; }

template <class E> int test(E &e) {
  if (call(e) != 1) return 1;
  if (size<E>() != 1) return 2;
  if (deduced(e) != 1) return 3;
  if (by_default(e) != 1) return 4;
  if (Init<E>{}.x != 1) return 5;
  if (!noexcept(may_throw(e))) return 6;
  if (variable<E> != 1) return 7;
  Virtual<E> v;
  Virtual<E> *volatile p = &v;
  if (p->f() != 1) return 8;
  return 0;
}

int main() {
  if (int r = test(make())) return r;
  if (int r = test(make_f())) return 10 + r;
  return in() == 9 && in_f() == 9 && use() == 1 ? 0 : 9;
}
