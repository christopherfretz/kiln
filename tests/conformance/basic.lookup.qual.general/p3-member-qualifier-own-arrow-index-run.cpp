// [basic.lookup.qual.general]/2: `A` of `a[i]->A::m()`, a class template where the
// expression is, and `a` an array of the class itself with an own `operator->`: with a
// member of an object of dependent type anywhere in `i`, clang 19 and 22 do not know the
// type of `a[i]`, and look `A` up in the instantiation (WP-5817). `...-index-diag.cpp`
// beside this has the indices whose type is known. g++ 13, 14 and 16.1 reject every line.
//@ expect: run
//@ stdout: 23 times 50
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 49; } };
struct B2 { int m() { return 50; } };
struct X : B1, B2 { using A = B2; };
template <class U> struct A;
template <class T> struct C : T {
  C *operator->() { return this; }
  C &r = *this;
  C *p = this - 1;
  int n = 0;
  struct H { int z; bool b; int ar[1]; C &r; };
  int assign(C *a, H h) { return a[h.z += 0]->A::m(); }
  int condition(C *a, H h) { return a[h.b ? 0 : 0]->A::m(); }
  int condition_of_names(C *a, H h, int z) { return a[h.b ? z : z]->A::m(); }
  int comparison(C *a, H h, int z) { return a[z == h.z ? 0 : 0]->A::m(); }
  int gnu_condition(C *a, H h) { return a[h.z ?: 0]->A::m(); }
  int gnu_second(C *a, H h, int z) { return a[z ?: h.z]->A::m(); }
  int statement(C *a, H h) { return a[({ h.z; })]->A::m(); }
  int element(C *a, H h) { return a[h.ar[0]]->A::m(); }
  int selected(C *a, H h) { return a[_Generic(0, int: h.z)]->A::m(); }
  int chosen(C *a, H h) { return a[__builtin_choose_expr(1, h.z, 0)]->A::m(); }
  int of_other(C *a, H h) { return a[h.r.n]->A::m(); }
  int index_in_index(C *a, H h, int *zz) { return a[zz[h.z]]->A::m(); }
  int control(C *a, H h) { return a[_Generic(h.z, int: 0)]->A::m(); }
  int comma(C *a, H h, int z) { return a[(z, h.z)]->A::m(); }
  int minus(C *a, H h) { return a[-(h.z ? 0 : 0)]->A::m(); }
  int nested(C *a, H h, int z, int *zz) { return a[z + ({ zz[h.b ? 0 : 0]; })]->A::m(); }
  int element_of_element(C *a, H h) { return a[a[h.z].n]->A::m(); }
  int deduced(C *a, H h) { auto deduced = h.z; return a[deduced]->A::m(); }
  int member_of_member(C *a, H h) { return a[h.ar[0]].r.r->A::m(); }
  int incremented(C *a, H h) { return (*++(a[h.z += 0].p))->A::m(); }
  int in_statement(C *a, H h) { return ({ a[h.b ? 0 : 0]; })->A::m(); }
  int member_of(C *a, H h) { return a[h.z ?: 0].r->A::m(); }
  int selected_object(H h) { return _Generic(h.z, int: r)->A::m(); }
  int all() {
    H h{0, true, {0}, *this};
    int zz[] = {0};
    int v[] = {assign(this, h), condition(this, h), condition_of_names(this, h, 0),
               comparison(this, h, 0), gnu_condition(this, h), gnu_second(this, h, 0),
               statement(this, h), element(this, h), selected(this, h), chosen(this, h),
               of_other(this, h), index_in_index(this, h, zz), control(this, h),
               comma(this, h, 0), minus(this, h), nested(this, h, 0, zz),
               element_of_element(this, h), deduced(this, h), member_of_member(this, h),
               incremented(this, h), in_statement(this, h), member_of(this, h),
               selected_object(h)};
    int n = 0;
    for (int i : v) n += i == 50;
    return n;
  }
};
int main() { printf("%d times 50\n", C<X>().all()); }
