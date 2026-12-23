// Every form of static storage, initialized from `X` (WP-5683). `forms.txt`
// holds the static data and the output clang 22 and clang 19 give for each
// `X`, a double that is 5 more than `W` in every run but `dynamic`.
extern "C" int printf(const char *, ...);
#define ICE __builtin_is_constant_evaluated()
#define W (ICE ? 1000 : 5000)
#if X_CONSTANT
#define X (5.0 + W)
#elif X_ENUM_RANGE
#define X ((double)E(5) + W)
#elif X_FLOAT_UB
#define X ((1.0 / 0.0 > 1 ? 5.0 : 4.0) + W)
#elif X_NAN_CALL
#define X ((nan(0.0) > 1 ? 4.0 : 5.0) + W)
#elif X_FOLD_ONLY
#define X (ICE ? bad() * 1.0 : 5005)
#elif X_CONST_DOUBLE
#define X (cd + W)
#elif X_LEAK
#define X ((new int(4) ? 5.0 : 4.0) + W)
#elif X_DYNAMIC
#define X (bad() * 1.0 + W)
#endif
enum E { EA, EB };
int bad();
constexpr double nan(double x) { return x / 0.0; }
const double cd = 5;

struct L { double v; constexpr L(double x) : v(x) {} };
struct Agg { double v; int k; };
struct Dmi { double v = X; };
struct DmiCtor { L m{X}; int k = 1; };
struct Base : L { using L::L; int b = 2; };
struct Virt { double v; constexpr Virt(double x) : v(x) {} constexpr virtual int f() const { return 1; } };
struct Nest { int k; L m; Agg a[2]; constexpr Nest(double x) : k(1), m(x), a{{x, 1}, {2, 3}} {} };
struct Self { const Self *me; double v; constexpr Self(double x) : me(this), v(x) {} };
struct RefMem { const double &r; };
struct RefObj { const int &r; double v; constexpr RefObj(const int &x, double y) : r(x), v(y) {} };
struct Dtor { double v; constexpr Dtor(double x) : v(x) {} ~Dtor() { printf("~%g\n", v); } };
struct ConstDtor { double v; constexpr ConstDtor(double x) : v(x) {} constexpr ~ConstDtor() {} };
union U { double v; int k; constexpr U(double x) : v(x) {} };

// Classes.
L ctor(X);
L copy_init = L(X);
L brace_init{X};
Agg list{X, 1};
Agg prvalue = Agg{X, 1};
Agg paren_list(X, 1);
extern const L const_object;
const L const_object(X);
Dmi member_init;
Dmi member_init_list{};
DmiCtor member_init_ctor;
Base inherited_ctor(X);
Virt virtual_class(X);
Nest nested(X);
Self self(X);
U union_object(X);
L conditional = X > 0 ? L(X) : L(1);
volatile L volatile_object(X);

// Arrays.
L array[2] = {L(X), 2.0};
Agg array_list[2] = {{X, 1}, {2, 3}};
Dmi array_member_init[2];
double scalars[2] = {X, 1};

// References.
int ints[2] = {1, 2};
const double &ref_temporary = X;
const L &ref_class_temporary = L(X);
L &&rref_class_temporary = L(X);
int &ref_element = ints[X == 5005];
RefMem list_ref_temporary{X};
RefObj ref_member(ints[X == 5005], X);

// Members, inline variables and templates.
struct S { static L member; static inline L inline_member{X}; };
L S::member(X);
inline L inline_object(X);
template <class T> struct T1 { static L member; static const L const_member; static inline L inline_member{X}; };
template <class T> L T1<T>::member(X);
template <class T> const L T1<T>::const_member(X);
template <class T> L variable_template(X);
template <class T> const double &variable_template_ref = X;

// Thread storage.
thread_local L tls(X);
static thread_local L tls_static(X);
thread_local const double &tls_ref_temporary = X;

// Block scope.
double local() { static L v(X); return v.v; }
inline double local_inline() { static Agg v = Agg{X, 1}; return v.v; }
template <class T> double local_template() { static L v(X); return v.v; }
double local_ref() { static const double &v = X; return v; }
double local_thread() { thread_local L v(X); return v.v; }

// Destructors.
Dtor destroyed(X);
ConstDtor constant_destroyed(X);
extern const ConstDtor const_constant_destroyed;
const ConstDtor const_constant_destroyed(X);
double local_destroyed() { static Dtor v(X); return v.v; }
const Dtor &ref_destroyed = Dtor(X);
const ConstDtor &ref_constant_destroyed = ConstDtor(X);
Dtor destroyed_array[2] = {Dtor(X), 3.0};

// Scalars, for comparison.
double scalar = X;

int bad() { return 77; }
int main() {
  const double all[] = {ctor.v, copy_init.v, brace_init.v, list.v, prvalue.v, paren_list.v, const_object.v,
    member_init.v, member_init_list.v, member_init_ctor.m.v, inherited_ctor.v, virtual_class.v, nested.m.v,
    nested.a[0].v, self.v, double(self.me == &self), union_object.v, conditional.v, volatile_object.v,
    array[0].v, array[1].v, array_list[0].v, array_member_init[1].v, scalars[0],
    ref_temporary, ref_class_temporary.v, rref_class_temporary.v, double(ref_element), list_ref_temporary.r,
    double(ref_member.r), ref_member.v,
    S::member.v, S::inline_member.v, inline_object.v, T1<int>::member.v, T1<int>::const_member.v,
    T1<int>::inline_member.v, variable_template<int>.v, variable_template_ref<int>,
    tls.v, tls_static.v, tls_ref_temporary,
    local(), local_inline(), local_template<int>(), local_ref(), local_thread(),
    destroyed.v, constant_destroyed.v, const_constant_destroyed.v, local_destroyed(), ref_destroyed.v,
    ref_constant_destroyed.v, destroyed_array[0].v, scalar};
  for (double d : all) printf("%g ", d);
  printf("\n");
}
