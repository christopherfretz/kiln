// [basic.lookup.qual.general]/2-3, [temp.dep.expr]/3-4: the expressions whose type is known at
// the definition although an operand's is not (as `h.z` in
// p3-member-qualifier-unsettled-operand-run.cpp): the type is written (a cast, `new`, a compound
// literal, a declared variable), is that of the operator (`sizeof`, `noexcept`, `typeid`,
// `requires`, a trait), or is another operand's (the selected one of `_Generic`, the last of a
// statement expression). The object `a[E]` is a `C`, and `N` in `a[E]->N::B::m()` is the
// definition's: 4, as in clang 19 and 22 (WP-6021). GCC has not every form.
//@ expect: run
//@ std: c++20
//@ stdout: 159 rows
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
  R(size_of, sizeof(h.z) * 0, ) R(size_of_deref, sizeof *h.q * 0, )                            \
  R(size_of_type, sizeof(__typeof__(h.z)) * 0, ) R(align_of, alignof(h.z) * 0, )               \
  R(no_except, noexcept(h.z) * 0, ) R(c_cast, (int)h.z, ) R(c_cast_void, ((void)h.z, 0), )     \
  R(functional, int(h.z), ) R(functional_list, int{h.z}, )                                     \
  R(functional_typedef, V(h.q)[0], typedef int *V) R(functional_class, Conv(h.z).z, )          \
  R(functional_aggregate, D(h.z).i, ) R(list_aggregate, D{h.z}.i, )                            \
  R(list_designated, D{.i = h.z}.i, ) R(cast_class, ((Conv)h.z).z, )                           \
  R(cast_written, Ded<int>(h.z).z, ) R(cast_static, static_cast<int>(h.z), )                   \
  R(cast_const, const_cast<int &>(h.z), ) R(cast_reinterpret, *reinterpret_cast<int *>(h.q), ) \
  R(cast_dynamic, dynamic_cast<const D &>(h.d).i, )                                            \
  R(cast_bit, __builtin_bit_cast(int, h.z), ) R(literal, (int){h.z}, )                         \
  R(literal_class, (D){h.z}.i, ) R(new_, *new int(h.z), ) R(new_list, *new int{h.z}, )         \
  R(new_bound, *new int[1 + h.z]{}, ) R(new_placement, *new (h.q) int(0), )                    \
  R(delete_, (z ? delete h.q : (void)0, 0), ) R(throw_, z ? throw h.z : 0, )                   \
  R(type_id, (typeid(h.z), 0), ) R(requires_, requires { h.z; } * 0, )                         \
  R(concept_, Any<decltype(h.z)> * 0, ) R(trait, __is_same(__typeof__(h.z), int) * 0, )        \
  R(trait_expression, __is_lvalue_expr(h.z) * 0, )                                             \
  R(trait_array, __array_rank(__typeof__(h.z)) * 0, )                                          \
  R(offset, __builtin_offsetof(A, a[h.z]) * 0, struct A { int a[2]; })                         \
  R(convert, __builtin_convertvector(h.v, V4)[0], )                                            \
  R(generic, _Generic(0, int: 0, default: h.z), )                                              \
  R(choose, __builtin_choose_expr(1, 0, h.z), ) R(statement, ({ (void)h.z; 0; }), )            \
  R(statement_variable, ({ int k = h.z; k; }), ) R(not_pointer, !p, ) R(not_this, !this, )     \
  R(variable, k, int k = h.z) R(variable_const, k, const int k = h.z)                          \
  R(variable_ref, k, int &k = h.z) R(variable_class, k.i, D k = h.d)                           \
  R(variable_array, k[0], int k[1] = {h.z}) R(auto_cast, k, auto k = (int)h.z)                 \
  R(auto_size, k, auto k = sizeof(h.z) * 0) R(type_of_cast, k, __typeof__((int)h.z) k = 0)     \
  R(type_of_size, k, __typeof__(sizeof(h.z)) k = 0)                                            \
  R(bound_size, k[0], int k[sizeof(sizeof(h.z))] = {})                                         \
  R(bound_cast, k[0], int k[sizeof((int)h.z)] = {}) R(bound_literal, k[0], int k[] = {0})      \
  R(temporary, C().own, ) R(own_, own, ) R(own_this, this->own, ) R(own_self, self->own, )     \
  R(own_cast, ((C *)h.p)->own, ) R(base_name, n, ) R(base_qualified, this->Bn::n, )            \
  R(base_static, sb(), ) R(static_, si(0), ) R(default_argument, sd(0), )                      \
  R(own_bound, os[0], ) R(index_first, 0[k], int k[1] = {})                                    \
  R(given_alias, k, Tt<Al, __typeof__(h.z)> k = 0)                                             \
  R(given_second_alias, k, Tt<Al2, __typeof__(h.z)> k = 0)                                     \
  R(given_through_alias, k, Tt2<Al, __typeof__(h.z)> k = 0)                                    \
  R(given_class, k, Tn<Pti, __typeof__(h.z)> k = 0)                                            \
  R(given_pack_alias, k, Tp<Pf, int, __typeof__(h.z)> k = 0)                                   \
  R(given_pack_element, k, Tq<Mid, __typeof__(h.z), int> k = 0)                                \
  R(given_default, k, Tt<Dg, __typeof__(h.z)> k = 0)                                           \
  R(given_default_type, k, Tt<Df, __typeof__(h.z)> k = 0)                                      \
  R(given_by_default, k, Te<__typeof__(h.z)> k = 0)                                            \
  R(given_order, k, Tr<Snd, int, __typeof__(h.z)> k = 0)                                       \
  R(given_template, k, Ty<Tt, Al, __typeof__(h.z)> k = 0)                                      \
  R(given_value_pack, k, Tv<Nf, 0, sizeof(h.z)> k = 0)                                         \
  R(alias_default, k, Df<__typeof__(h.z)> k = 0)                                               \
  R(alias_default_alias, k, Dg<__typeof__(h.z)> k = 0)                                         \
  R(alias_default_given, k, Nd<sizeof(h.z), 1> k = 0)                                          \
  R(alias_pack_dropped, k, Pf<int, __typeof__(h.z)> k = 0)                                     \
  R(alias_dropped_nested, k, Al<Id<__typeof__(h.z)>> k = 0)                                    \
  R(noexcept_throws, k[0], int k[noexcept(gi(sizeof(h.z))) + 1] = {})                          \
  R(noexcept_reinterpret, k[0], int k[noexcept(reinterpret_cast<__typeof__(h.z) *>(0))] = {})  \
  R(noexcept_size_of, k[0], int k[noexcept(alignof(h.z))] = {})                                \
  R(noexcept_generic, k[0], int k[noexcept(_Generic(0, int: 0, default: h.zf()))] = {})        \
  R(noexcept_choose, k[0], int k[noexcept(__builtin_choose_expr(1, 0, h.zf()))] = {})          \
  R(noexcept_nothrow, k[0], int k[noexcept(gn(0))] = {})                                       \
  R(noexcept_argument, Arr<noexcept(sizeof(h.z))>().z, )                                       \
  R(noexcept_operand, k[0], int k[noexcept(sizeof(h.z))] = {})                                 \
  R(alias_dropped, k, Al<__typeof__(h.z)> k = 0)                                               \
  R(alias_dropped_value, k, Al3<sizeof(h.z)> k = 0)                                            \
  R(alias_dropped_template, ft<Al<__typeof__(h.z)>>(0), )                                      \
  R(alias_dropped_bound, k[0], int k[sizeof(Al<__typeof__(h.z)>)] = {})                        \
  R(parameter_function_type, k == 0, int (*k)(int *) = 0)                                      \
  R(variable_value, k[0], int n = sizeof(h.z); int k[!__is_rvalue_expr(n)] = {})               \
  R(variable_volatile, k * 0, const volatile int n = sizeof(h.z); int k = __is_rvalue_expr(n)) \
  R(generic_associations, _Generic(0, int: 0, char: h.z), )                                    \
  R(value_init_int, V(), typedef int V) R(literal_bound, ((int[]){(int)h.z})[0], )             \
  R(constant_ref, k[0], static constexpr int n = 4; constexpr const int &r = n; int k[r] = {}) \
  R(array_deref, *k, int k[sizeof(h.z)] = {})                                                  \
  R(array_deref_paren, *(k), int k[sizeof(h.z)] = {})                                          \
  R(array_not, !k, int k[sizeof(h.z)] = {}) R(array_not_not, !!k - 1, int k[sizeof(h.z)] = {}) \
  R(array_plus, +*+k, int k[sizeof(h.z)] = {})                                                 \
  R(array_comma, (0, *k), int k[sizeof(h.z)] = {})                                             \
  R(array_increment, (*k)++, int k[sizeof(h.z)] = {})                                          \
  R(array_arithmetic, ~*k + 1, int k[sizeof(h.z)] = {})                                        \
  R(array_extension, *__extension__ k, int k[sizeof(h.z)] = {})                                \
  R(array_statement, *({ k; }), int k[sizeof(h.z)] = {})                                       \
  R(array_statement_subscript, ({ k; })[0], int k[sizeof(h.z)] = {})                           \
  R(array_statement_not, !({ k; }), int k[sizeof(h.z)] = {})                                   \
  R(array_selected, *_Generic(0, int: k), int k[sizeof(h.z)] = {})                             \
  R(array_generic, _Generic(k, int *: 0, default: 1), int k[sizeof(h.z)] = {})                 \
  R(array_choose, *__builtin_choose_expr(1, k, 0), int k[sizeof(h.z)] = {})                    \
  R(array_of_element, **k, int k[2][sizeof(h.z)] = {})                                         \
  R(array_of_subscript, *k[0], int k[2][sizeof(h.z)] = {})                                     \
  R(array_of_pointee, **k, int (*k)[sizeof(h.z)] = (int (*)[sizeof(h.z)])os)                   \
  R(array_not_deref, !*k * 0, int k[2][sizeof(h.z)] = {})                                      \
  R(array_element_known, (*k)[0], int k[sizeof(h.z)][2] = {})                                  \
  R(array_typedef, *k, typedef int V[sizeof(h.z)]; const V k = {})                             \
  R(array_alias, *k, Un<int, sizeof(h.z)> k = {})                                              \
  R(array_alias_argument, *k, Id<int[sizeof(h.z)]> k = {})                                     \
  R(array_reference, *k, int (&k)[sizeof(h.z)] = (int (&)[sizeof(h.z)])os)                     \
  R(array_static, *k, static int k[sizeof(h.z)])                                               \
  R(array_constexpr, *k, static constexpr int k[sizeof(h.z)] = {})                             \
  R(array_initializer, *k, int k[] = {h.z}) R(array_member, *ob, )                             \
  R(array_member_this, *this->ob, ) R(array_member_not, !ob, )                                 \
  R(array_cast, **(int (*)[sizeof(h.z)])os, ) R(array_literal, *((int[sizeof(h.z)]){}), )      \
  R(array_size_of, k[0], int n[sizeof(h.z)] = {}; int k[sizeof(*n)] = {})                      \
  R(array_noexcept, k[0], int n[sizeof(h.z)] = {}; int k[noexcept(!n)] = {})                   \
  R(array_deduced, k, int n[sizeof(h.z)] = {}; auto k = *n)                                    \
  R(pointee_not, !k, __typeof__(h.z) *k = os)                                                  \
  R(pointee_not_plus, !+k, __typeof__(h.z) *k = os)                                            \
  R(pointee_not_member, !k, __typeof__(h.z) H::*k = &H::z)                                     \
  R(pointee_not_element, !k, __typeof__(h.z) k[2] = {})                                        \
  R(pointee_not_alias, !k, Dp<__typeof__(h.z)> k = os)                                         \
  R(pointee_not_deduced, !k, int n[sizeof(h.z)] = {}; auto *k = n)                             \
  R(pointee_not_new, !new auto(h.z), )                                                         \
  R(pointee_dropped, *k, Un<Al<__typeof__(h.z)>, 4> k = {})                                       \
  R(function_not, !sf, )                                                                          \
  R(function_result_not, !orr, )                                                                  \
  R(function_reference_not, !k, int (&k)(__typeof__(h.z)) = gi)                                   \
  R(function_reference_deref_not, !*k, int (&k)(__typeof__(h.z)) = gi)                            \
  R(function_pointer_deref_not, !*k, int (*k)(__typeof__(h.z)) = gi)                              \
  R(function_statement_not, !({ k; }), int (&k)(__typeof__(h.z)) = gi)                            \
  R(array_arrow, k->i, D k[sizeof(h.z)] = {})                                                     \
  R(array_arrow_call, k->f(), D k[sizeof(h.z)] = {})                                              \
  R(pointee_increment, !k++, __typeof__(h.z) *k = os)                                             \
  R(pointee_decrement, !--k, __typeof__(h.z) *k = os + 1)                                         \
  R(pointee_value, !Q() - 1, typedef __typeof__(h.z) *Q)                                          \
  R(pointee_bit_cast, !__builtin_bit_cast(Q, k), typedef __typeof__(h.z) *Q; int *k = os)         \
  R(pointee_bit_cast_noexcept, k[0],                                                              \
    typedef __typeof__(h.z) *Q; int *j = 0; int k[noexcept(!__builtin_bit_cast(Q, j))] = {})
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
  static int sf(int (*)[sizeof(((H *)0)->z)]) { return 0; }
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
  if (int r = c.name(h, &c); ++rows, r != 4)          \
    printf(#name " %d\n", r);
  ROWS(RUN)
  printf("%d rows\n", rows);
}
