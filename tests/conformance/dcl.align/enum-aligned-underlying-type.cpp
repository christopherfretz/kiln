// [dcl.enum]/8, [basic.align]: a fixed enumeration uses the size and
// alignment of the underlying integer type. GNU aligned attributes on
// a typedef of that integer do not apply to the enumeration.
//@ expect: compile-ok
//@ strict-diags
typedef int EA [[gnu::aligned(16)]];
typedef short SA [[gnu::aligned(1)]];
using Alias = EA;
enum E : Alias { e0 };
enum class Small : SA { zero };
enum __attribute__((aligned(8))) Raised : EA { r0 };
enum Opaque : EA;
typedef E ExplicitlyAligned [[gnu::aligned(16)]];
struct K { E e; char z; };
struct R { char c; Raised e; };

static_assert(alignof(EA) == 16 && alignof(SA) == 1);
static_assert(sizeof(E) == 4 && alignof(E) == 4);
static_assert(sizeof(Small) == 2 && alignof(Small) == 2);
static_assert(sizeof(Opaque) == 4 && alignof(Opaque) == 4);
static_assert(alignof(Raised) == 8 && __builtin_offsetof(R, e) == 8);
static_assert(alignof(ExplicitlyAligned) == 16);
static_assert(sizeof(K) == 8 && alignof(K) == 4);
static_assert(__builtin_offsetof(K, z) == 4);
