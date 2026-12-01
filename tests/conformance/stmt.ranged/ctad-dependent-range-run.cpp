// [stmt.ranged]/1, [dcl.type.class.deduct]/1, [temp.dep.type]/7 (WP-3916):
// in a range-based for with a class-template placeholder loop variable, a
// dependent range (type-dependent element, dependent-sized array, dependent
// braced-init-list) or a template template parameter placeholder marks the
// loop variable's type as the dependent placeholder so calls taking it resolve
// at instantiation (late ADL overload wins). A non-dependent range (including
// one whose element initializers are only value-dependent) deduces eagerly at
// template definition and binds early. Found by a tooling client.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 10 20 30 40 50 1 1 1 9
extern "C" int printf(const char *, ...);

namespace std {
template <class T> class initializer_list {
  const T *p;
  __SIZE_TYPE__ n;
  constexpr initializer_list(const T *p, __SIZE_TYPE__ n) : p(p), n(n) {}
public:
  constexpr initializer_list() : p(nullptr), n(0) {}
  constexpr const T *begin() const { return p; }
  constexpr const T *end() const { return p + n; }
};
} // namespace std

template <class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};

struct Pair {
  int x;
};

long pick(const void *) { return 1L; }

template <class T> auto dep_arr(T t) {
  T a[1] = {t};
  for (H2 h : a)
    return pick(&h);
  return 0;
}

template <class T> auto dep_const(T t) {
  T a[1] = {t};
  for (const H2 h : a)
    return pick(&h);
  return 0;
}

template <int N> auto dep_bound() {
  int a[N] = {30};
  for (H2 h : a)
    return pick(&h);
  return 0;
}

template <template <class> class TT> auto dep_ttp() {
  int a[1] = {40};
  for (TT h : a)
    return pick(&h);
  return 0;
}

template <class T> auto dep_braced(T t) {
  for (H2 h : {t})
    return pick(&h);
  return 0;
}

// Non-dependent ranges deduce eagerly and bind to `long pick(const void *)`.
template <class T> auto eager_arr(T) {
  int a[1] = {7};
  for (H2 h : a)
    return pick(&h);
  return 0L;
}

template <int N> auto eager_valdep() {
  int a[1] = {N};
  for (H2 h : a)
    return pick(&h);
  return 0L;
}

template <int N> auto eager_braced() {
  for (H2 h : {N})
    return pick(&h);
  return 0L;
}

// Structured bindings over a dependent range still work.
template <class T> int sb_dep(T t) {
  T a[1] = {t};
  for (auto [x] : a)
    return x;
  return 0;
}

int pick(H2<int> *p) { return p->t; }
int pick(const H2<int> *p) { return p->t; }

static_assert(__is_same(decltype(dep_arr(10)), int));
static_assert(__is_same(decltype(dep_const(20)), int));
static_assert(__is_same(decltype(dep_bound<1>()), int));
static_assert(__is_same(decltype(dep_ttp<H2>()), int));
static_assert(__is_same(decltype(dep_braced(50)), int));
static_assert(__is_same(decltype(eager_arr(1)), long));
static_assert(__is_same(decltype(eager_valdep<1>()), long));
static_assert(__is_same(decltype(eager_braced<1>()), long));

int main() {
  printf("%d %d %d %d %d %ld %ld %ld %d\n",
         dep_arr(10), dep_const(20), dep_bound<1>(), dep_ttp<H2>(),
         dep_braced(50), eager_arr(1), eager_valdep<1>(), eager_braced<1>(),
         sb_dep(Pair{9}));
}
