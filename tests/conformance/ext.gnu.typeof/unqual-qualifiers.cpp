// C23 6.7.3.6 (typeof_unqual): strips every top-level qualifier — cv,
// restrict, _Atomic, and address spaces — while keeping qualifiers on a
// pointer's pointee and matching clang 19's array element behavior.
// Probe: clang++-19 -std=c++2c -fsyntax-only accepts this file silently.
//@ expect: compile-ok
//@ strict-diags
static_assert(__is_same(__typeof_unqual__(_Atomic int), int));
static_assert(__is_same(__typeof_unqual__(const volatile _Atomic int), int));
static_assert(__is_same(__typeof_unqual__(__attribute__((address_space(1))) int), int));
static_assert(__is_same(__typeof_unqual__(const volatile __attribute__((address_space(1))) int), int));
static_assert(__is_same(__typeof_unqual__(const __attribute__((address_space(1))) _Atomic(int)), int));
static_assert(__is_same(__typeof_unqual__(__attribute__((opencl_global)) int), int));
static_assert(__is_same(__typeof_unqual__(int * __restrict), int *));

// Address space on a pointer's pointee is not top-level and stays.
static_assert(__is_same(
    __typeof_unqual__(__attribute__((address_space(1))) int *),
    __attribute__((address_space(1))) int *));
static_assert(__is_same(
    __typeof_unqual__(__attribute__((address_space(1))) int * const __restrict __attribute__((address_space(2)))),
    __attribute__((address_space(1))) int *));

// Arrays: cv and address space on elements are stripped; _Atomic on elements stays.
static_assert(__is_same(__typeof_unqual__(const _Atomic int[3]), _Atomic(int)[3]));
static_assert(__is_same(__typeof_unqual__(const _Atomic int[2][3]), _Atomic(int)[2][3]));
static_assert(__is_same(__typeof_unqual__(const __attribute__((address_space(1))) int[3]), int[3]));
static_assert(__is_same(__typeof_unqual__(const __attribute__((address_space(1))) int[2][3]), int[2][3]));

// Expression forms.
_Atomic int ai = 0;
const volatile _Atomic int cvai = 0;
__attribute__((address_space(1))) int asi = 0;
const _Atomic int ca[3] = {};
const __attribute__((address_space(1))) int casa[3] = {};
__attribute__((address_space(1))) int * const cp = nullptr;

static_assert(__is_same(__typeof_unqual__(ai), int));
static_assert(__is_same(__typeof_unqual__(cvai), int));
static_assert(__is_same(__typeof_unqual__(asi), int));
static_assert(__is_same(__typeof_unqual__(ca), _Atomic(int)[3]));
static_assert(__is_same(__typeof_unqual__(casa), int[3]));
static_assert(__is_same(__typeof_unqual__(cp), __attribute__((address_space(1))) int *));

// Dependent forms instantiated with qualified types and address spaces.
template <class T> using UA = __typeof_unqual__(_Atomic(T));
static_assert(__is_same(UA<int>, int));

template <class T> using UCV = __typeof_unqual__(const volatile T);
static_assert(__is_same(UCV<_Atomic int>, int));

template <int N> using US = __typeof_unqual__(__attribute__((address_space(N))) int);
static_assert(__is_same(US<1>, int));

template <class T> auto expr_unqual(T &x) -> __typeof_unqual__(x);
static_assert(__is_same(__typeof__(expr_unqual(ai)), int));
static_assert(__is_same(__typeof__(expr_unqual(asi)), int));
