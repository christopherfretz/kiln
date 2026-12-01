// [expr.new]/2, [dcl.type.class.deduct]/2, [temp.dep.expr]/3 (WP-3917):
// a parenthesised class-template placeholder `new (H2)(t)` / `new (H2){t}` /
// `new (TT)(1.5)` / `new (buf) (H2)(t)` takes the same CTAD path and
// dependence rule as the unparenthesised form: type-dependent initializers and
// template template parameters defer deduction and bind late, while
// non-dependent and value-dependent-only initializers (`new (H2)(N)`) deduce
// eagerly and bind early. Placement arguments that are CTAD expressions
// (`new (H2(1)) int`, `new (H2{1}) int`) are still parsed as placement
// arguments. Found by a tooling client.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 11 12 13 14 15 16 17 1 1 1 21 22 23 31 32
extern "C" int printf(const char *, ...);
inline void *operator new(__SIZE_TYPE__, void *p) noexcept { return p; }

template <class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};

alignas(int) unsigned char int_buf[2][sizeof(int)];
void *operator new(__SIZE_TYPE__, H2<int> tag) { return int_buf[tag.t]; }

long pick(const void *p) {
  delete static_cast<const H2<int> *>(p);
  return 1L;
}

// Type-dependent and TTP forms defer to instantiation (late ADL wins).
template <class T> auto dep_paren(T t) { return pick(new (H2)(t)); }
template <class T> auto dep_list(T t) { return pick(new (H2){t}); }
template <class T> auto dep_const_l(T t) { return pick(new (const H2)(t)); }
template <class T> auto dep_const_r(T t) { return pick(new (H2 const)(t)); }
template <template <class> class TT> auto dep_ttp_paren() { return pick(new (TT)(1.5)); }
template <template <class> class TT> auto dep_ttp_list() { return pick(new (TT){1.5}); }

// Placement + parenthesised CTAD new-type.
template <class T> auto dep_placement(void *buf, T t) { return new (buf) (H2)(t); }

// Value-dependent-only and non-dependent forms deduce eagerly and bind early.
template <int N> auto eager_valdep_paren() { return pick(new (H2)(N)); }
template <int N> auto eager_valdep_list() { return pick(new (H2){N}); }
template <class T> auto eager_nondep(T) { return pick(new (H2)(1)); }

int pick(const H2<int> *p) {
  int r = p->t;
  delete p;
  return r;
}
int pick(const H2<double> *p) {
  int r = static_cast<int>(p->t * 10);
  delete p;
  return r;
}

static_assert(__is_same(decltype(dep_paren(11)), int));
static_assert(__is_same(decltype(dep_list(12)), int));
static_assert(__is_same(decltype(dep_const_l(13)), int));
static_assert(__is_same(decltype(dep_const_r(14)), int));
static_assert(__is_same(decltype(dep_ttp_paren<H2>()), int));
static_assert(__is_same(decltype(dep_ttp_list<H2>()), int));
static_assert(__is_same(decltype(dep_placement(nullptr, 17)), H2<int> *));
static_assert(__is_same(decltype(eager_valdep_paren<1>()), long));
static_assert(__is_same(decltype(eager_valdep_list<1>()), long));
static_assert(__is_same(decltype(eager_nondep(1)), long));

alignas(H2<int>) unsigned char h2_buf[sizeof(H2<int>)];

int main() {
  int r1 = dep_paren(11);
  int r2 = dep_list(12);
  int r3 = dep_const_l(13);
  int r4 = dep_const_r(14);
  int r5 = dep_ttp_paren<H2>();
  int r6 = dep_ttp_list<H2>() + 1;
  H2<int> *r7p = dep_placement(h2_buf, 17);
  long e1 = eager_valdep_paren<1>();
  long e2 = eager_valdep_list<1>();
  long e3 = eager_nondep(1);
  // Non-template forms.
  auto *n1 = new (H2)(21);
  auto *n2 = new (H2){22};
  auto *n3 = new (const H2)(23);
  static_assert(__is_same(decltype(n1), H2<int> *));
  static_assert(__is_same(decltype(n2), H2<int> *));
  static_assert(__is_same(decltype(n3), const H2<int> *));
  // Placement arguments that are CTAD expressions.
  int *p1 = new (H2(0)) int(31);
  int *p2 = new (H2{1}) int(32);
  printf("%d %d %d %d %d %d %d %ld %ld %ld %d %d %d %d %d\n",
         r1, r2, r3, r4, r5, r6, r7p->t, e1, e2, e3, n1->t, n2->t, n3->t,
         *p1, *p2);
  delete n1;
  delete n2;
  delete n3;
}
