// [dcl.typedef]/9 (P1766R1, WP-4096): -Wnon-c-typedef-for-linkage lambda
// reason ("type is not C-compatible due to this lambda expression") under
// clang 22 (default): closures in field types, array bounds, static_assert,
// nested structs/unions, bit-field widths, enum underlying types, and
// priority ordering against bases, default member initializers, and member
// declarations. Member enum enumerator lambdas (L5) are silent in clang 22
// (see non-c-typedef-for-linkage-lambda-19.cpp for -fclang-compat=19).
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang>=22
//@ strict-diags

//@ diag: 88:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 88:30 note "type is not C-compatible due to this lambda expression"
//@ diag: 88:7 note "type is given name 'L1' for linkage purposes by this alias declaration"
//@ diag: 89:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 89:28 note "type is not C-compatible due to this lambda expression"
//@ diag: 89:7 note "type is given name 'L2' for linkage purposes by this alias declaration"
//@ diag: 90:19 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 90:29 note "type is not C-compatible due to this lambda expression"
//@ diag: 90:7 note "type is given name 'L2b' for linkage purposes by this alias declaration"
//@ diag: 91:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 91:35 note "type is not C-compatible due to this lambda expression"
//@ diag: 91:7 note "type is given name 'L3' for linkage purposes by this alias declaration"
//@ diag: 92:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 92:39 note "type is not C-compatible due to this lambda expression"
//@ diag: 92:7 note "type is given name 'L4' for linkage purposes by this alias declaration"
//@ diag: 94:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 94:29 note "type is not C-compatible due to this lambda expression"
//@ diag: 94:7 note "type is given name 'L6' for linkage purposes by this alias declaration"
//@ diag: 96:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 96:27 note "type is not C-compatible due to this lambda expression"
//@ diag: 96:38 note "type is given name 'TL1' for linkage purposes by this typedef declaration"
//@ diag: 97:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 97:25 note "type is not C-compatible due to this lambda expression"
//@ diag: 97:48 note "type is given name 'TL2' for linkage purposes by this typedef declaration"
//@ diag: 98:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 98:32 note "type is not C-compatible due to this lambda expression"
//@ diag: 98:64 note "type is given name 'TL3' for linkage purposes by this typedef declaration"
//@ diag: 99:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 99:36 note "type is not C-compatible due to this lambda expression"
//@ diag: 99:52 note "type is given name 'TL4' for linkage purposes by this typedef declaration"
//@ diag: 101:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 101:26 note "type is not C-compatible due to this lambda expression"
//@ diag: 101:47 note "type is given name 'TL6' for linkage purposes by this typedef declaration"
//@ diag: 104:22 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 104:49 note "type is not C-compatible due to this lambda expression"
//@ diag: 104:7 note "type is given name 'NNamed' for linkage purposes by this alias declaration"
//@ diag: 105:22 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 105:42 note "type is not C-compatible due to this lambda expression"
//@ diag: 105:7 note "type is given name 'NUnion' for linkage purposes by this alias declaration"
//@ diag: 106:29 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 106:55 note "type is not C-compatible due to this lambda expression"
//@ diag: 106:7 note "type is given name 'NStaticAssert' for linkage purposes by this alias declaration"
//@ diag: 107:25 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 107:45 note "type is not C-compatible due to this lambda expression"
//@ diag: 107:7 note "type is given name 'NBitfield' for linkage purposes by this alias declaration"
//@ diag: 110:30 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 110:49 note "type is not C-compatible due to this lambda expression"
//@ diag: 110:7 note "type is given name 'EnumUnderlying' for linkage purposes by this alias declaration"
//@ diag: 112:23 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 112:35 note "type is not C-compatible due to this lambda expression"
//@ diag: 112:9 note "type is given name 'ClsL1' for linkage purposes by this alias declaration"
//@ diag: 118:24 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 118:27 note "type is not C-compatible due to this base class"
//@ diag: 118:7 note "type is given name 'PrioBase' for linkage purposes by this alias declaration"
//@ diag: 119:29 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 119:40 note "type is not C-compatible due to this default member initializer"
//@ diag: 119:7 note "type is given name 'PrioDmiLambda' for linkage purposes by this alias declaration"
//@ diag: 120:34 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 120:46 note "type is not C-compatible due to this lambda expression"
//@ diag: 120:7 note "type is given name 'PrioLambdaFieldDmi' for linkage purposes by this alias declaration"
//@ diag: 121:32 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 121:44 note "type is not C-compatible due to this lambda expression"
//@ diag: 121:7 note "type is given name 'PrioLambdaThenFn' for linkage purposes by this alias declaration"
//@ diag: 122:32 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 122:35 note "type is not C-compatible due to this member declaration"
//@ diag: 122:7 note "type is given name 'PrioFnThenLambda' for linkage purposes by this alias declaration"
//@ diag: 123:30 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 123:67 note "type is not C-compatible due to this member declaration"
//@ diag: 123:7 note "type is given name 'PrioEnumThenFn' for linkage purposes by this alias declaration"
//@ diag: 124:40 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 124:91 note "type is not C-compatible due to this lambda expression"
//@ diag: 124:7 note "type is given name 'PrioEnumThenStaticAssert' for linkage purposes by this alias declaration"
//@ diag: 125:27 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 125:38 note "type is not C-compatible due to this lambda expression"
//@ diag: 125:7 note "type is given name 'PrioAlignas' for linkage purposes by this alias declaration"
using L1 = struct { decltype([]{}) m; };
using L2 = struct { int a[([]{ return 2; }())]; };
using L2b = struct { int a[+[]{ return 2; }()]; };
using L3 = struct { static_assert([]{ return true; }()); int x; };
using L4 = struct { struct { decltype([]{}) m; } n; };
using L5 = struct { enum { Q = []{ return 1; }() } e; };
using L6 = struct { int b : []{ return 3; }(); };

typedef struct { decltype([]{}) m; } TL1;
typedef struct { int a[([]{ return 2; }())]; } TL2;
typedef struct { static_assert([]{ return true; }()); int x; } TL3;
typedef struct { struct { decltype([]{}) m; } n; } TL4;
typedef struct { enum { Q = []{ return 1; }() } e; } TL5;
typedef struct { int b : []{ return 3; }(); } TL6;

// Nested structs/unions and class scope.
using NNamed = struct { struct Inner { decltype([]{}) m; }; };
using NUnion = struct { union { decltype([]{}) m; }; };
using NStaticAssert = struct { struct { static_assert([]{ return true; }()); int x; } n; };
using NBitfield = struct { struct { int b : []{ return 3; }(); } n; };
using NEnumSilent = struct { struct { enum { Q = []{ return 1; }() } e; } n; };
using EnumScopedSilent = struct { enum class E { Q = []{ return 1; }() } e; };
using EnumUnderlying = struct { enum : decltype([]{ return 1; }()) { Q = 1 } e; };
struct Outer {
  using ClsL1 = struct { decltype([]{}) m; };
  using ClsL5Silent = struct { enum { Q = []{ return 1; }() } e; };
};

// Priority ordering with bases, DMIs, member declarations, and enums.
struct Base {};
using PrioBase = struct : Base { decltype([]{}) m; };
using PrioDmiLambda = struct { int x = []{ return 1; }(); };
using PrioLambdaFieldDmi = struct { decltype([]{}) x = {}; };
using PrioLambdaThenFn = struct { decltype([]{}) m; void f(); };
using PrioFnThenLambda = struct { void f(); decltype([]{}) m; };
using PrioEnumThenFn = struct { enum { Q = []{ return 1; }() } e; void f(); };
using PrioEnumThenStaticAssert = struct { enum { Q = []{ return 1; }() } e; static_assert([]{ return true; }()); };
using PrioAlignas = struct { alignas([]{ return 8; }()) int x = 1; };

// Lambdas declared outside the class must NOT warn.
auto g_lambda = []{};
using OuterLambdaOk = struct { decltype(g_lambda) m; };
using StructAlignasOk = struct alignas([]{ return 8; }()) { int x; };
