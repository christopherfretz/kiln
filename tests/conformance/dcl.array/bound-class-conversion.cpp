// [dcl.array]/1, [expr.const]/12: an array declarator bound of class type is a
// converted constant expression of type std::size_t in C++14 and later.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 58:13 error "conversion from 'Amb' to "
//@ diag: 39:13 note "candidate function"
//@ diag: 40:13 note "candidate function"
//@ diag: 59:13 error "value of type 'Exp' is not implicitly convertible to "
//@ diag: 60:15 error "no viable conversion from 'ExpUL' to "
//@ diag: 43:35 note "explicit conversion function is not a candidate"
//@ diag: 61:15 error "value of type 'Empty' is not implicitly convertible to "
//@ diag: 62:13 error "value of type 'Inc' is not implicitly convertible to "
//@ diag: 63:13 error "conversion from 'Dbl' to "
//@ diag: 64:13 error "no viable conversion from 'Ptr' to "
//@ diag: 48:24 note "candidate function"
//@ diag: 65:13 error "no viable conversion from 'CSE' to "
//@ diag: 50:24 note "candidate function"
//@ diag: 66:13 error "attempt to use a deleted function"
//@ diag: 51:24 note "'operator int' has been explicitly marked deleted here"
//@ diag: 67:14 error "'operator int' is a private member of 'Priv'"
//@ diag: 52:34 note "declared private here"
//@ diag: 68:13 error "'bad_neg' declared as an array with a negative size"
//@ diag: 69:20 error "array size is negative"
//@ diag: 70:14 error "array is too large ("
//@ diag: 71:13 error "array size is not a constant expression"
//@ diag: 71:13 note "non-constexpr function 'operator int' cannot be used in a constant expression"
//@ diag: 55:16 note "declared here"
//@ diag: 72:28 error "array size is not a constant expression"
//@ diag: 72:28 note "non-constexpr function 'operator int' cannot be used in a constant expression"
//@ diag: 55:16 note "declared here"
struct CI { constexpr operator int() const { return 2; } };
enum UE { Two = 2 };
struct CE { constexpr operator UE() const { return Two; } };
struct CB { constexpr operator bool() const { return true; } };
struct Ref { int x = 3; constexpr operator const int&() const { return x; } };
struct TC { template <class T> constexpr operator T() const { return 2; } };
struct Amb {
  constexpr operator int() const { return 2; }
  constexpr operator long() const { return 2; }
};
struct Exp { explicit constexpr operator int() const { return 2; } };
struct ExpUL { explicit constexpr operator decltype(sizeof(0))() const { return 2; } };
struct Empty {};
struct Inc;
extern Inc inc;
struct Dbl { constexpr operator double() const { return 2.0; } };
struct Ptr { constexpr operator int*() const { return nullptr; } };
enum class SE { Two = 2 };
struct CSE { constexpr operator SE() const { return SE::Two; } };
struct Del { constexpr operator int() const = delete; };
struct Priv { private: constexpr operator int() const { return 2; } };
struct Neg { constexpr operator int() const { return -1; } };
struct Huge { constexpr operator unsigned long long() const { return ~0ULL; } };
struct RunCI { operator int() const; };

// Invalid bounds
int bad_amb[Amb{}];
int bad_exp[Exp{}];
int bad_expul[ExpUL{}];
int bad_empty[Empty{}];
int bad_inc[inc];
int bad_dbl[Dbl{}];
int bad_ptr[Ptr{}];
int bad_cse[CSE{}];
int bad_del[Del{}];
int bad_priv[Priv{}];
int bad_neg[Neg{}];
using BadNeg = int[Neg{}];
int bad_huge[Huge{}];
int bad_run[RunCI{}];
void fvla(RunCI n) { int a[n]; (void)a; }

// Valid bounds
int ca[CI{}];
int ce[CE{}];
int cb[CB{}];
int cr[Ref{}];
int ct[TC{}];
int cm[CI{}][CI{}];
struct M { int a[CI{}]; };
using UA = int[CI{}];
typedef int TA[CI{}];
void fp(int a[CI{}]) { (void)a; }
template <class T> struct TS { int a[T{}]; };
TS<CI> ts;
void fb() {
  int a[CI{}];
  static_assert(sizeof(a) == 2 * sizeof(int));
}
static_assert(sizeof(ca) == 2 * sizeof(int));
static_assert(sizeof(ce) == 2 * sizeof(int));
static_assert(sizeof(cb) == sizeof(int));
static_assert(sizeof(cr) == 3 * sizeof(int));
static_assert(sizeof(ct) == 2 * sizeof(int));
static_assert(sizeof(cm) == 4 * sizeof(int));
static_assert(sizeof(M::a) == 2 * sizeof(int));
static_assert(sizeof(UA) == sizeof(TA));
static_assert(sizeof(ts.a) == 2 * sizeof(int));
