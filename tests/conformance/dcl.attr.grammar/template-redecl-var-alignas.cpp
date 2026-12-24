// [dcl.align]: a declaration of a variable that is not a definition may
// leave an `alignas` out; the one on the definition of a variable template
// holds for its specializations. clang and g++ take the first declaration's
// alignment alone, which kiln does for GNU `aligned`. spec/sema-templates.md
// "Attributes of a specialization", Deviations (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-gnu-alignof-expression
//@ skip(clang): clang 19 and 22 (and g++ 13, 14, 16.1) ignore the definition's alignas
template <class T> extern T v;
template <class T> alignas(64) T v = T();
static_assert(alignof(v<int>) == 64);
template <class T> extern T dependent;
template <class T> alignas(sizeof(T) * 8) T dependent = T();
static_assert(alignof(dependent<int>) == 32);

// With GNU `aligned` on the first declaration: the strictest.
template <class T> extern __attribute__((aligned(16))) T weaker;
template <class T> alignas(64) T weaker = T();
static_assert(alignof(weaker<int>) == 64);
template <class T> extern __attribute__((aligned(64))) T stricter;
template <class T> alignas(16) T stricter = T();
static_assert(alignof(stricter<int>) == 64);

// Too late: the specialization is formed already.
template <class T> extern T late;
int size = sizeof(late<int>);
template <class T> alignas(64) T late = T();
static_assert(alignof(late<int>) == alignof(int));
static_assert(alignof(late<short>) == 64);

// Not on a declaration that is not the definition either.
template <class T> extern T declared;
template <class T> alignas(32) extern T declared;
static_assert(alignof(declared<int>) == alignof(int));

// GNU `aligned` on the definition alone, or stricter after it, does not hold.
template <class T> extern T gnu;
template <class T> __attribute__((aligned(64))) T gnu = T();
static_assert(alignof(gnu<int>) == alignof(int));
template <class T> __attribute__((aligned(32))) T after = T();
template <class T> extern __attribute__((aligned(128))) T after;
static_assert(alignof(after<int>) == 32);
