// [basic.lookup.qual.general]/2-3, [temp.dep.expr]/1: a member `h.z` of a member class `H`
// has no known type at the definition (a specialization of `H` can declare it differently),
// and so has every expression with such an operand, whatever the operator, the call, the
// builtin or the declared type that carries it. The object `a[E]` is then not known to be a
// `C`, and `N` in `a[E]->N::B::m()` is looked up again in its class at the instantiation: 50,
// as in clang 19 and 22. What ends it: p3-member-qualifier-settled-operand-run.cpp.
// GCC has not every form; it keeps the definition's: 4 (docs/status/deviations.md, WP-6021).
//@ expect: run
//@ std: c++20
//@ stdout: 199 rows
extern "C" int printf(const char *, ...);
namespace std { class type_info; }
void *operator new(decltype(sizeof 0), void *p) noexcept { return p; }
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
struct D {
  int i;
  int f() const { return i; }
  int operator[](int) const { return 0; }
  int operator+(int) const { return 0; }
};
struct Eq { bool operator==(const Eq &) const { return false; } };
struct Ptr {
  D *d;
  D *operator->() const { return d; }
  D &operator*() const { return *d; }
};
template <class U> struct Ded { int z; Ded(U) : z(0) {} };
template <int> struct Arr { int z = 0; static constexpr int s = 0; typedef int I; };
template <int> constexpr int vn = 0;
template <int> int fn() { return 0; }
template <class U> int ft(U) { return 0; }
inline int gi(int) { return 0; }
inline int gn(int) noexcept { return 0; }
inline int gd(const D &) { return 0; }
inline int gv(int, ...) { return 0; }
template <class> using Al = int;
template <int> using Al3 = int;
template <class U> using Id = U;
template <class U, class V = int> using Df = V;
template <class U, class V = Al<U>> using Dg = V;
template <class U, class V = Id<U>> using Dk = V;
template <int> struct Ic { using type = int; };
template <int I, int J = I> using Nd = typename Ic<J>::type;
template <class...> struct Pt { using type = int; };
template <class U, class... V> using Pf = U;
template <class U, class... V> using Pm = typename Pt<V...>::type;
template <template <class> class F, class U> using Tt = F<U>;
template <template <class> class F, class U> using Tt2 = Tt<F, U>;
template <template <class> class F, class U> using Tn = typename F<U>::type;
template <template <class...> class F, class... U> using Tp = F<U...>;
template <template <class, class, class> class F, class... V> using Tq = F<V..., int>;
template <template <class, class> class F, class U, class V> using Tr = F<V, U>;
template <template <int, int> class F, int... I> using Tv = F<I...>;
template <class U, template <class> class F = Id> using Td = F<U>;
template <class U, template <class> class F = Al> using Te = F<U>;
template <template <template <class> class, class> class F, template <class> class G, class U>
using Ty = F<G, U>;
template <class U> using Id2 = Id<U>;
template <class U> using Al2 = Al<Id<U>>;
template <class U> using Pti = Pt<int>;
template <class U, class V> using Snd = V;
template <int I, int> using Nf = typename Ic<I>::type;
template <class U, class V, class W> using Mid = V;
struct Gt { template <class> int gt() { return 0; } };
template <int> struct In0 { struct In { static constexpr int s = 0; }; };
typedef int V4 __attribute__((vector_size(16)));
template <class U> concept Any = true;
struct Conv { int z; Conv(int) : z(0) {} };
struct Bn { int n = 0; int fb() { return 0; } static int sb() { return 0; } };
template <class U, int N> using Un = U[N];
template <class U, class V = U *> using Dp = V;
// R(name, index, declarations before it)
#define ROWS(R)                                                                                \
  R(equal, h.z == 1, ) R(assign, h.z = 0, ) R(add, h.z + 0, ) R(comma, (h.z, 0), )             \
  R(comma_right, (0, h.z), ) R(logical, h.b && 0, ) R(compound, h.z += 0, )                    \
  R(compound_right, z += h.z, ) R(condition, h.b ? 0 : 0, ) R(second, z ? h.z : 0, )           \
  R(third, z ? 0 : h.z, ) R(elvis, h.z ?: 0, ) R(elvis_right, z ?: h.z, ) R(minus, -h.z, )     \
  R(no, !h.z * 0, ) R(increment, h.z++, ) R(star, *h.q, ) R(address, *&h.z, )                  \
  R(subscript, h.q[0], ) R(subscript_index, d3[h.z], ) R(real, __real__ h.z, )                 \
  R(extension, __extension__ h.z, ) R(call, gi(h.z), ) R(call_ref, gd(h.d), )                  \
  R(call_varargs, gv(0, h.z), ) R(call_template, ft(h.z), )                                    \
  R(call_pointer, (h.b ? gi : gi)(0), ) R(call_member, h.d.f(), ) R(call_static, si(h.z), )    \
  R(operator_plus, h.d + 0, ) R(operator_index, h.d[0], ) R(operator_equal, h.e == h.e, )      \
  R(operator_right, e == h.e, ) R(operator_arrow, h.r->i, ) R(operator_star, (*h.r).i, )       \
  R(operator_assign, (d = h.d).i, ) R(member_pointer, h.d.*pm, )                               \
  R(expect, __builtin_expect(h.z, 0), ) R(constant_p, __builtin_constant_p(h.z) * 0, )         \
  R(launder, *__builtin_launder(h.q), ) R(address_of, *__builtin_addressof(h.z), )             \
  R(overflow, __builtin_add_overflow(h.z, 0, &z), ) R(atomic, __atomic_load_n(h.q, 0), )       \
  R(sync, __sync_fetch_and_add(h.q, 0), ) R(c11_atomic, __c11_atomic_load(&h.t, 0), )          \
  R(shuffle, __builtin_shufflevector(h.v, h.v, 0, 1, 2, 3)[0], ) R(vector, (h.v + h.v)[0], )   \
  R(choose, __builtin_choose_expr(1, h.z, 0), )                                                \
  R(choose_condition, __builtin_choose_expr(sizeof(h.z) > 0, 0, 0), )                          \
  R(choose_constant, __builtin_choose_expr(k == 4, 0, 0), constexpr int k = sizeof(h.z))       \
  R(generic, _Generic(0, int: h.z, default: 0), )                                              \
  R(generic_control, _Generic(h.z, default: 0), ) R(statement, ({ h.z; }), )                   \
  R(statement_auto, ({ auto k = h.z; k; }), ) R(new_auto, *new auto(h.z), )                    \
  R(cast_deduced, Ded(h.z).z, ) R(list_deduced, Ded{h.z}.z, )                                  \
  R(cast_typeof, (__typeof__(h.z))0, ) R(cast_bound, Arr<sizeof(h.z)>{}.z, )                   \
  R(paren_bound, Arr<sizeof(h.z)>().z, ) R(qualifier_bound, Arr<sizeof(h.z)>::s, )             \
  R(variable_template, vn<sizeof(h.z)>, ) R(function_template, fn<sizeof(h.z)>(), )            \
  R(template_type, ft<__typeof__(h.z)>(0), ) R(auto_, k, auto k = h.z)                         \
  R(auto_ref, k, auto &k = h.z) R(auto_const, k, const auto k = h.z)                           \
  R(auto_pointer, *k, auto *k = h.q) R(auto_paren, k, auto k(h.z))                             \
  R(auto_list, k, auto k{h.z}) R(auto_chain, m, auto k = h.z; auto l = k; auto m = l)          \
  R(auto_class, k.i, auto k = h.d) R(auto_static, k, static auto k = h.z)                      \
  R(auto_concept, k, Any auto k = h.z) R(auto_condition, k, auto k = h.b ? 0 : 0)              \
  R(decltype_auto, k, decltype(auto) k = h.z) R(deduced, k.z, Ded k(h.z))                      \
  R(binding, k, auto [k] = h.d) R(binding_array, k, auto [k, l] = h.a)                         \
  R(type_of, k, __typeof__(h.z) k = 0)                                                         \
  R(type_of_typedef, k, typedef __typeof__(h.z) I; I k = 0)                                    \
  R(type_of_type, k, __typeof__(__typeof__(h.z)) k = 0)                                        \
  R(bound, k[0], int k[sizeof(h.z)] = {}) R(bound_inner, k[0][0], int k[1][sizeof(h.z)] = {})  \
  R(bound_pointer, (*k)[0], int l[4] = {}; int (*k)[sizeof(h.z)] = &l)                         \
  R(bound_constant, k[0], const int n = sizeof(h.z); int k[n] = {})                            \
  R(bound_type, k[0], int k[sizeof(__typeof__(h.z))] = {})                                     \
  R(bound_trait, k[0], int k[__is_same(__typeof__(h.z), int)] = {})                            \
  R(bound_initializer, k[0], int k[] = {h.z})                                                  \
  R(bound_concept, k[0], int k[Any<__typeof__(h.z)>] = {})                                     \
  R(bound_vector, k[0], int k __attribute__((vector_size(4 * sizeof(h.z)))) = {})              \
  R(except_, k(0), int (*k)(int) noexcept(sizeof(h.z) == 4) = gn)                              \
  R(qualifier_type, k, typename Arr<sizeof(h.z)>::I k = 0)                                     \
  R(argument, k.z, Arr<sizeof(h.z)> k) R(argument_alias, k.z, using A = Arr<sizeof(h.z)>; A k) \
  R(parameter, k(0), int (*k)(__typeof__(h.z)) = gi) R(base_member, this->n, )                 \
  R(base_member_star, (*this).n, ) R(base_member_self, self->n, )                              \
  R(base_member_cast, ((C *)h.p)->n, ) R(function, f0(), ) R(this_function, this->f0(), )      \
  R(this_static, this->si(0), ) R(base_function, fb(), ) R(own_type_of, ot, )                  \
  R(own_bound, ob[0], ) R(own_return, orr(), ) R(pointer_condition, p ? 0 : 0, )               \
  R(pointer_difference, p - p, ) R(index_first, 0[h.q], )                                      \
  R(ne_delete_member, k[0], int k[noexcept(delete h.q) + 1] = {})                              \
  R(ne_dynamic_pointer, k[0], int k[noexcept(dynamic_cast<B1 *>(h.p))] = {})                   \
  R(ne_cast, k[0], int k[noexcept((int)h.z)] = {})                                             \
  R(ne_test, k[0], int k[noexcept(h.z ? 0 : 0)] = {})                                          \
  R(ne_member, k[0], int k[noexcept(h.z)] = {})                                                \
  R(member_template_args, gt.gt<__typeof__(h.z)>(), Gt gt)                                     \
  R(cast_value, k[0], int k[(int)sizeof(h.z)] = {})                                            \
  R(trait_value, k[0], int k[__is_rvalue_expr(sizeof(h.z))] = {})                              \
  R(generic_type_control, _Generic(__typeof__(h.z), default: 0), )                             \
  R(generic_association, _Generic(0, int: 0, C *: 1), )                                        \
  R(generic_association_type, _Generic(0, int: 0, __typeof__(h.z) *: 1), )                     \
  R(qualifier_prefix, In0<sizeof(h.z)>::In::s, )                                               \
  R(remove_cvref, k, __remove_cvref(__typeof__(h.z)) k = 0)                                    \
  R(nonnull, *k, __typeof__(h.q) _Nonnull k = &z) R(rvalue_ref, k, __typeof__(h.z) &&k = 0)    \
  R(lvalue_ref, k, __typeof__(h.z) &k = z)                                                     \
  R(const_array, k[0], typedef int AA[sizeof(h.z)]; const AA k = {})                           \
  R(decltype_args, k, decltype(ft<__typeof__(h.z)>(0)) k = 0)                                  \
  R(member_alias, k, MA<int> k = 0)                                                            \
  R(literal_typedef, ((I[]){0})[0], typedef __typeof__(h.z) I)                                 \
  R(member_pointer_type, d3.*k, __typeof__(h.z) D::*k = &D::i)                                 \
  R(value_init, I(), typedef __typeof__(h.z) I) R(literal_bound, ((int[]){h.z})[0], )          \
  R(literal_bound_const, ((const int[]){h.z})[0], )                                            \
  R(local_static, L::f(), struct L { static int f() { return 0; } })                           \
  R(local_static_type, k(), struct L { static int f() { return 0; } }; auto k = &L::f)         \
  R(constant_ref, k[0], static constexpr int n = sizeof(h.z); constexpr const int &r = n; int k[r] = {}) \
  R(constant_ref_array, k[0], static constexpr int n[] = {(int)sizeof(h.z)}; constexpr const int (&r)[1] = n; int k[r[0]] = {}) \
  R(ne_call, k[0], int k[noexcept(h.zf()) + 1] = {})                                           \
  R(ne_this_call, k[0], int k[noexcept(this->f0()) + 1] = {})                                  \
  R(ne_operator, k[0], int k[noexcept(h.z + 0)] = {})                                          \
  R(ne_unary, k[0], int k[noexcept(-h.z)] = {})                                                \
  R(ne_subscript, k[0], int k[noexcept(h.q[0])] = {})                                          \
  R(ne_new_auto, k[0], int k[noexcept(new (&z) auto(h.z))] = {})                               \
  R(ne_argument, k[0], int k[noexcept(gn(h.z))] = {})                                          \
  R(ne_typeid, k[0], int k[noexcept(typeid(h.z))] = {})                                        \
  R(ne_dynamic_cast, k[0], int k[noexcept(dynamic_cast<B1 &>(*h.p)) + 1] = {})                 \
  R(ne_delete, k[0], int k[noexcept(delete p) + 1] = {})                                       \
  R(ne_choose, k[0], int k[noexcept(__builtin_choose_expr(sizeof(h.z) > 0, 0, 0))] = {})       \
  R(ne_generic, k[0], int k[noexcept(_Generic(0, int: h.zf(), default: 0)) + 1] = {})          \
  R(ne_capture, k[0], int k[noexcept([q = h.zf()] { return 0; }) + 1] = {})                    \
  R(ne_cast_typeof, k[0], int k[noexcept((__typeof__(h.z))0)] = {})                            \
  R(ne_condition, k[0], int k[noexcept(z ? h.z + 0 : 0)] = {})                                 \
  R(ne_default_argument, k[0], int k[noexcept(gn(gn(h.z)))] = {})                              \
  R(alias_kept, k, Id<__typeof__(h.z)> k = 0)                                                  \
  R(alias_second, k, Df<int, __typeof__(h.z)> k = 0)                                           \
  R(alias_default_kept, k, Dk<__typeof__(h.z)> k = 0)                                          \
  R(alias_default_value, k, Nd<sizeof(h.z)> k = 0)                                             \
  R(alias_pack, k, Pm<int, int, __typeof__(h.z)> k = 0)                                        \
  R(alias_nested, k, typename Pt<Id<__typeof__(h.z)>>::type k = 0)                             \
  R(given_alias, k, Tt<Id, __typeof__(h.z)> k = 0)                                             \
  R(given_second_alias, k, Tt<Id2, __typeof__(h.z)> k = 0)                                     \
  R(given_through_alias, k, Tt2<Id, __typeof__(h.z)> k = 0)                                    \
  R(given_class, k, Tn<Pt, __typeof__(h.z)> k = 0)                                             \
  R(given_pack_alias, k, Tp<Pm, int, __typeof__(h.z)> k = 0)                                   \
  R(given_pack_first, k, Tp<Pf, __typeof__(h.z), int> k = 0)                                   \
  R(given_pack_element, k, Tq<Mid, int, __typeof__(h.z)> k = 0)                                \
  R(given_default, k, Tt<Dk, __typeof__(h.z)> k = 0)                                           \
  R(given_by_default, k, Td<__typeof__(h.z)> k = 0)                                            \
  R(given_order, k, Tr<Snd, __typeof__(h.z), int> k = 0)                                       \
  R(given_template, k, Ty<Tt, Id, __typeof__(h.z)> k = 0)                                      \
  R(array_sizeof, j[0], int k[sizeof(h.z)] = {}; int j[sizeof(k)] = {})                           \
  R(function_noexcept, j[0], int (&k)(__typeof__(h.z)) = gi; int j[noexcept(!k)] = {})            \
  R(array_zero_of, 0[k], int k[sizeof(h.z)] = {})                                              \
  R(array_sum, *(k + 0), int k[sizeof(h.z)] = {})                                              \
  R(array_address, *&k[0], int k[sizeof(h.z)] = {})                                            \
  R(array_address_of, **&k, int k[sizeof(h.z)] = {})                                           \
  R(array_null, k == nullptr, int k[sizeof(h.z)] = {})                                         \
  R(array_condition, k ? 0 : 0, int k[sizeof(h.z)] = {})                                       \
  R(array_and, k && 0, int k[sizeof(h.z)] = {})                                                \
  R(array_conditional, *(z ? k : k), int k[sizeof(h.z)] = {})                                  \
  R(array_comma, *(0, k), int k[sizeof(h.z)] = {})                                             \
  R(array_cast, *(const int *)k * 0 + k[0], int k[sizeof(h.z)] = {})                           \
  R(array_subscripts, k[0][0], int k[2][sizeof(h.z)] = {})                                     \
  R(array_deref_subscript, (*k)[0], int k[2][sizeof(h.z)] = {}) R(array_member, ob[0], )       \
  R(array_member_this, this->ob[0], ) R(array_alias, k[0], Un<int, sizeof(h.z)> k = {})        \
  R(array_literal, ((int[sizeof(h.z)]){})[0], ) R(pointee_deref, *k, __typeof__(h.z) *k = os)  \
  R(pointee_deref_plus, *+k, __typeof__(h.z) *k = os)                                          \
  R(pointee_deref_element, *k, __typeof__(h.z) k[2] = {})                                      \
  R(pointee_deref_alias, *k, Un<__typeof__(h.z), 4> k = {})                                    \
  R(pointee_deref_default, *k, Dp<__typeof__(h.z)> k = os)                                     \
  R(pointee_deref_deduced, *k, int n[sizeof(h.z)] = {}; auto *k = n)                           \
  R(pointee_statement, *({ k; }), __typeof__(h.z) *k = os)                                     \
  R(pointee_noexcept, k[0], __typeof__(h.z) *n = os; int k[noexcept(!n)] = {})                 \
  R(pointee_generic, _Generic(k, int *: 0, default: 1), __typeof__(h.z) *k = os)               \
  R(pointee_new, *new auto(h.z), )
template <class T> struct C : T, B1, Bn {
  struct H {
    int z; bool b; int *q; C *p; D d; Eq e; Ptr r; V4 v; int a[2]; _Atomic(int) t; __builtin_va_list l;
    int zf() { return z; }
  };
  template <class U> using MA = __typeof__(((H *)0)->z);
  C *self = this;
  int own = 0;
  __typeof__(((H *)0)->z) ot = 0;
  int ob[sizeof(((H *)0)->z)] = {}, os[sizeof(int)] = {};
  static __typeof__(((H *)0)->z) orr() { return 0; }
  static int si(int) { return 0; }
  static int sd(int, int = sizeof(((H *)0)->z)) { return 0; }
  int f0() { return 0; }
#define DEFINE(name, index, ...)                      \
  int name(H h, C *p) {                               \
    C *a[2] = {this, this};                           \
    int z = 0, D::*pm = &D::i;                        \
    D d{0}, d3{0};                                    \
    Eq e;                                             \
    __VA_ARGS__;                                      \
    return a[index]->N::B::m();                       \
  }
  ROWS(DEFINE)
};
int main() {
  static C<X> c;
  static C<X>::H h{};
  D d{0};
  h.b = true;
  h.q = h.a;
  h.p = &c;
  h.r.d = &d;
  int rows = 0;
#define RUN(name, ...)                                \
  if (int r = c.name(h, &c); ++rows, r != 50)          \
    printf(#name " %d\n", r);
  ROWS(RUN)
  printf("%d rows\n", rows);
}
