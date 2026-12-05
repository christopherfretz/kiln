// [dcl.typedef]/9 (P1766R1, WP-4096): -Wnon-c-typedef-for-linkage lambda
// reason under -fclang-compat=19 (clang 19 puts a lambda in a member enum's
// enumerator initializer in the enclosing class's DeclContext, so L5 and its
// variants warn under clang 19 whereas clang 22 is silent; see
// non-c-typedef-for-linkage-lambda.cpp).
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang<22
//@ strict-diags

//@ diag: 62:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 62:30 note "type is not C-compatible due to this lambda expression"
//@ diag: 62:7 note "type is given name 'L1' for linkage purposes by this alias declaration"
//@ diag: 63:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 63:28 note "type is not C-compatible due to this lambda expression"
//@ diag: 63:7 note "type is given name 'L2' for linkage purposes by this alias declaration"
//@ diag: 64:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 64:35 note "type is not C-compatible due to this lambda expression"
//@ diag: 64:7 note "type is given name 'L3' for linkage purposes by this alias declaration"
//@ diag: 65:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 65:39 note "type is not C-compatible due to this lambda expression"
//@ diag: 65:7 note "type is given name 'L4' for linkage purposes by this alias declaration"
//@ diag: 66:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 66:32 note "type is not C-compatible due to this lambda expression"
//@ diag: 66:7 note "type is given name 'L5' for linkage purposes by this alias declaration"
//@ diag: 67:18 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 67:29 note "type is not C-compatible due to this lambda expression"
//@ diag: 67:7 note "type is given name 'L6' for linkage purposes by this alias declaration"
//@ diag: 69:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 69:29 note "type is not C-compatible due to this lambda expression"
//@ diag: 69:54 note "type is given name 'TL5' for linkage purposes by this typedef declaration"
//@ diag: 70:21 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 70:44 note "type is not C-compatible due to this lambda expression"
//@ diag: 70:7 note "type is given name 'NEnum' for linkage purposes by this alias declaration"
//@ diag: 71:27 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 71:41 note "type is not C-compatible due to this lambda expression"
//@ diag: 71:7 note "type is given name 'EnumNoField' for linkage purposes by this alias declaration"
//@ diag: 72:26 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 72:48 note "type is not C-compatible due to this lambda expression"
//@ diag: 72:7 note "type is given name 'EnumScoped' for linkage purposes by this alias declaration"
//@ diag: 74:23 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 74:37 note "type is not C-compatible due to this lambda expression"
//@ diag: 74:9 note "type is given name 'ClsL5' for linkage purposes by this alias declaration"
//@ diag: 79:30 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 79:44 note "type is not C-compatible due to this lambda expression"
//@ diag: 79:7 note "type is given name 'PrioEnumThenFn' for linkage purposes by this alias declaration"
//@ diag: 80:31 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 80:45 note "type is not C-compatible due to this lambda expression"
//@ diag: 80:7 note "type is given name 'PrioEnumThenDmi' for linkage purposes by this alias declaration"
//@ diag: 81:31 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 81:53 note "type is not C-compatible due to this lambda expression"
//@ diag: 81:7 note "type is given name 'PrioTypedefEnum' for linkage purposes by this alias declaration"
//@ diag: 82:40 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 82:54 note "type is not C-compatible due to this lambda expression"
//@ diag: 82:7 note "type is given name 'PrioEnumThenStaticAssert' for linkage purposes by this alias declaration"
//@ diag: 83:30 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 83:33 note "type is not C-compatible due to this member declaration"
//@ diag: 83:7 note "type is given name 'PrioFnThenEnum' for linkage purposes by this alias declaration"
//@ diag: 84:31 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 84:42 note "type is not C-compatible due to this default member initializer"
//@ diag: 84:7 note "type is given name 'PrioDmiThenEnum' for linkage purposes by this alias declaration"
using L1 = struct { decltype([]{}) m; };
using L2 = struct { int a[([]{ return 2; }())]; };
using L3 = struct { static_assert([]{ return true; }()); int x; };
using L4 = struct { struct { decltype([]{}) m; } n; };
using L5 = struct { enum { Q = []{ return 1; }() } e; };
using L6 = struct { int b : []{ return 3; }(); };

typedef struct { enum { Q = []{ return 1; }() } e; } TL5;
using NEnum = struct { struct { enum { Q = []{ return 1; }() } e; } n; };
using EnumNoField = struct { enum { Q = []{ return 1; }() }; };
using EnumScoped = struct { enum class E { Q = []{ return 1; }() } e; };
struct Outer {
  using ClsL5 = struct { enum { Q = []{ return 1; }() } e; };
};

// Priority ordering in clang 19: member enum enumerator lambda precedes later
// member declarations, default member initializers, typedefs, and static_asserts.
using PrioEnumThenFn = struct { enum { Q = []{ return 1; }() } e; void f(); };
using PrioEnumThenDmi = struct { enum { Q = []{ return 1; }() } e; int x = 1; };
using PrioTypedefEnum = struct { typedef enum { Q = []{ return 1; }() } MyE; };
using PrioEnumThenStaticAssert = struct { enum { Q = []{ return 1; }() } e; static_assert([]{ return true; }()); };
using PrioFnThenEnum = struct { void f(); enum { Q = []{ return 1; }() } e; };
using PrioDmiThenEnum = struct { int x = 1; enum { Q = []{ return 1; }() } e; };
