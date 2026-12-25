// [basic.lookup.qual.general]/2-3, [temp.dep.constexpr]/2, [expr.unary.noexcept]/3: the value of
// `noexcept(e)` is known at the definition unless it is open whether `e` can throw. Something in
// `e` that throws for certain settles it; what is not known (`gn(i)`, `Q(i)`, `h.z` with a member
// `z` of a member class `H`) leaves it open, together with what the operands are converted to and
// the default arguments, which nothing has chosen yet. In `a[E]->N::B::m()` with an array bound of
// `noexcept(e)` in the declared type of `E`, `N` is then looked up again at the instantiation (50);
// otherwise it is the definition's (4), as in clang 19 and 22 (`Sema::canThrow`; WP-6021).
//@ expect: run
//@ skip(gcc): keeps the definition's `N` in most rows
//@ std: c++20
//@ stdout: 54 open, 37 settled
extern "C" int printf(const char *, ...);
namespace std { class type_info; }
void *operator new(decltype(sizeof 0), void *p) noexcept { return p; }
struct B1 { int m() { return 4; } virtual ~B1() {} };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
inline int gi(int) { return 0; }
inline int gn(int) noexcept { return 0; }
struct O {
  int operator()(int) const noexcept { return 0; }
  int m(int) const noexcept { return 0; }
  operator int() const noexcept { return 0; }
  friend int operator+(O, int) noexcept { return 0; }
};
struct Ot { operator int() const { return 0; } };
struct Q { Q(int) noexcept {} Q(int, int) noexcept {} };
struct Th { Th(int) {} };
struct Td { Td(int) noexcept {} ~Td() noexcept(false) {} };
struct X0 { virtual ~X0() {} };
struct X1 : X0 {};
inline int gq2(int, Th) noexcept { return 0; }
inline int gd(int, int = gi(0)) noexcept { return 0; }
inline Td gtd(int) noexcept { return 0; }
inline int gthd(Td) noexcept { return 0; }
inline int gt(int) noexcept { return 0; }
// R(name, operand)
#define OPEN(R)                                                                               \
  R(member, h.z) R(member_call, h.mn()) R(static_name, L::f) R(call, gn(i))                   \
  R(call_operator, o(i)) R(method, o.m(i)) R(method_unknown, h.o.m(0)) R(binary, i + 0)       \
  R(overloaded, o + i) R(compound, j += i) R(unary, -i) R(not_pointer, !p)                    \
  R(not_nested, gn(!p)) R(arrow, p->own) R(arrow_cast, (int)!p) R(star, &*p) R(equal, p == p) \
  R(subscript, q[i]) R(subscript_of, j2[!p]) R(functional, int(i)) R(list_, int{i})           \
  R(class_, Q(i)) R(class_two, Q(i, 0)) R(class_throws, Q(i, gi(0)))                          \
  R(class_converts, Q(gt(i))) R(value_init, I()) R(c_cast, (I)0)                              \
  R(static_cast_, static_cast<I>(0))                                                          \
  R(choose, __builtin_choose_expr(sizeof(i) == 4, gi(0), 0))                                  \
  R(choose_value, __builtin_choose_expr(1, sizeof(i), 0))                                     \
  R(generic, _Generic(i, default: gi(0))) R(generic_type, _Generic(0, int: gi(0), I *: 0))    \
  R(type_id, typeid(i)) R(dynamic, dynamic_cast<X0 &>(x[i])) R(delete_, delete p)             \
  R(delete_member, delete &i) R(atomic, __c11_atomic_load(&at, i))                            \
  R(atomic_throws, gn(i) + __c11_atomic_load((gn(0), &at), 0)) R(destructor, j.~I())          \
  R(written_argument, gq2(i, 0)) R(written_default, gd(i)) R(written_temporary, gtd(i))       \
  R(written_temporary_argument, gthd(i)) R(written_conversion, gn(i) + (0, ot))               \
  R(conversion, gn(oo)) R(conversion_cast, int(oo)) R(nested, noexcept(gn(i)) + gn(i))        \
  R(argument_of, gn(0) + gn(gn(i))) R(selected, _Generic(0, int: gn(i), default: gi(0)))      \
  R(chosen, __builtin_choose_expr(1, gn(i), gi(0))) R(new_type, new (np) I(0))                \
  R(new_size, new (np) int(gn(i))) R(throws_unevaluated, gn(i) + sizeof(gi(0)))               \
  R(conditional, j ? gn(i) : 0)
#define SETTLED(R)                                                                            \
  R(name, i) R(size, sizeof(i)) R(size_call, gn(sizeof(i))) R(throws, gi(sizeof(i)))          \
  R(throws_before, gi(0) + gn(i)) R(throws_after, gn(i) + gi(0))                              \
  R(throw_, j ? i + 0 : throw 1) R(throws_inside, gn(i + gi(0))) R(new_, (new int(0), i + 0)) \
  R(new_init, new (np) int(i)) R(new_class, new (np) Q(i)) R(new_class_two, new (np) Q(i, i)) \
  R(placement, new (&i) int) R(placement_first, (new (&i) int, gn(i))) R(cast, (int)i)        \
  R(cast_static, static_cast<int>(i)) R(cast_class, static_cast<Q>(i))                        \
  R(cast_class_throws, (Th)i) R(cast_reinterpret, reinterpret_cast<I *>(0))                   \
  R(cast_const, const_cast<const I &>(j)) R(conversion_cast, (int)ot)                         \
  R(conversion_static, static_cast<int>(oo)) R(conversion_test, ot ? 0 : 0)                   \
  R(temporary_cast, (Td)i) R(type_id_type, typeid(I)) R(elvis, i ?: 0)                        \
  R(nested, noexcept(gn(i))) R(nested_argument, gn(noexcept(i)))                              \
  R(selected, _Generic(0, int: i)) R(generic_other, _Generic(0, int: 0, char: gn(i)))         \
  R(choose_other, __builtin_choose_expr(1, 0, gn(i))) R(literal, (int[1]){i})                 \
  R(dynamic_pointer, dynamic_cast<X0 *>(x + 0)) R(throws_temporary, gn(i) + (Td(0), 0))       \
  R(throws_default, gn(i) + gd(0)) R(throws_cast, (gn(i), (Th)0)) R(settled, gn(0))

template <class T> struct C : T, B1 {
  struct H {
    int z;
    O o;
    Ot ot;
    int mn() noexcept { return 0; }
  };
  int own = 0;
#define R(name, ...)                                                                              \
  int name(H h, C *p) {                                                                           \
    C *a[2] = {this, this};                                                                       \
    int j = 0, *q = &j, j2[2] = {};                                                               \
    auto i = h.z;                                                                                 \
    auto oo = h.o;                                                                                \
    auto ot = h.ot;                                                                               \
    typedef __typeof__(h.z) I;                                                                    \
    O o;                                                                                          \
    void *np = nullptr;                                                                           \
    _Atomic(int) at = 0;                                                                          \
    X0 *x = nullptr;                                                                              \
    struct L { static int f() noexcept { return 0; } };                                           \
    int k[noexcept(__VA_ARGS__) + 1] = {};                                                        \
    return a[k[0]]->N::B::m();                                                                    \
  }
  OPEN(R)
#undef R
#define R(name, ...)                                                                              \
  int s_##name(H h, C *p) {                                                                       \
    C *a[2] = {this, this};                                                                       \
    int j = 0, *q = &j, j2[2] = {};                                                               \
    auto i = h.z;                                                                                 \
    auto oo = h.o;                                                                                \
    auto ot = h.ot;                                                                               \
    typedef __typeof__(h.z) I;                                                                    \
    O o;                                                                                          \
    void *np = nullptr;                                                                           \
    _Atomic(int) at = 0;                                                                          \
    X0 *x = nullptr;                                                                              \
    struct L { static int f() noexcept { return 0; } };                                           \
    int k[noexcept(__VA_ARGS__) + 1] = {};                                                        \
    return a[k[0]]->N::B::m();                                                                    \
  }
  SETTLED(R)
#undef R
};

int main() {
  C<X> c;
  C<X>::H h{};
  int open = 0, settled = 0;
#define R(name, ...)                                                                              \
  if (int r = c.name(h, &c); r == 50) ++open; else printf(#name ": %d, not 50\n", r);
  OPEN(R)
#undef R
#define R(name, ...)                                                                              \
  if (int r = c.s_##name(h, &c); r == 4) ++settled; else printf("settled " #name ": %d, not 4\n", r);
  SETTLED(R)
  printf("%d open, %d settled\n", open, settled);
}
