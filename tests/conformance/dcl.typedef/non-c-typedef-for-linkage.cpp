// [dcl.typedef]/9 (P1766R1, WP-4096): -Wnon-c-typedef-for-linkage is an
// on-by-default extension warning for anonymous non-C-compatible classes
// given a name for linkage purposes by a typedef or alias declaration.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 71:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 71:18 note "type is not C-compatible due to this member declaration"
//@ diag: 71:42 note "type is given name 'TMethod' for linkage purposes by this typedef declaration"
//@ diag: 72:23 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 72:26 note "type is not C-compatible due to this member declaration"
//@ diag: 72:7 note "type is given name 'UMethod' for linkage purposes by this alias declaration"
//@ diag: 73:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 73:18 note "type is not C-compatible due to this member declaration"
//@ diag: 73:49 note "type is given name 'TStaticFn' for linkage purposes by this typedef declaration"
//@ diag: 74:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 74:18 note "type is not C-compatible due to this member declaration"
//@ diag: 74:40 note "type is given name 'TVirtual' for linkage purposes by this typedef declaration"
//@ diag: 76:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 76:18 note "type is not C-compatible due to this base class"
//@ diag: 76:23 note "type is given name 'TBase' for linkage purposes by this typedef declaration"
//@ diag: 77:21 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 77:24 note "type is not C-compatible due to this base class"
//@ diag: 77:7 note "type is given name 'UBase' for linkage purposes by this alias declaration"
//@ diag: 78:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 78:26 note "type is not C-compatible due to this default member initializer"
//@ diag: 78:31 note "type is given name 'TDmi' for linkage purposes by this typedef declaration"
//@ diag: 79:20 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 79:28 note "type is not C-compatible due to this default member initializer"
//@ diag: 79:7 note "type is given name 'UDmi' for linkage purposes by this alias declaration"
//@ diag: 80:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 80:18 note "type is not C-compatible due to this member declaration"
//@ diag: 80:51 note "type is given name 'TMemberTmpl' for linkage purposes by this typedef declaration"
//@ diag: 81:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 81:18 note "type is not C-compatible due to this member declaration"
//@ diag: 81:35 note "type is given name 'TNestedTd' for linkage purposes by this typedef declaration"
//@ diag: 82:28 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 82:31 note "type is not C-compatible due to this member declaration"
//@ diag: 82:7 note "type is given name 'UNestedAlias' for linkage purposes by this alias declaration"
//@ diag: 83:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 83:18 note "type is not C-compatible due to this member declaration"
//@ diag: 83:35 note "type is given name 'TAccess' for linkage purposes by this typedef declaration"
//@ diag: 85:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 85:18 note "type is not C-compatible due to this friend declaration"
//@ diag: 85:37 note "type is given name 'TFriendCls' for linkage purposes by this typedef declaration"
//@ diag: 86:25 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 86:28 note "type is not C-compatible due to this friend declaration"
//@ diag: 86:7 note "type is given name 'UFriendFn' for linkage purposes by this alias declaration"
//@ diag: 87:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 87:29 note "type is not C-compatible due to this member declaration"
//@ diag: 87:43 note "type is given name 'TNestedNonC' for linkage purposes by this typedef declaration"
//@ diag: 88:31 warning "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 88:34 note "type is not C-compatible due to this member declaration"
//@ diag: 88:18 note "type is given name 'UCls' for linkage purposes by this alias declaration"
//@ diag: 90:15 warning "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 90:18 note "type is not C-compatible due to this member declaration"
//@ diag: 90:42 note "type is given name 'TExternC' for linkage purposes by this typedef declaration"

// Padding so line numbers are stable and clear.
//
//
//
//
//
//
//
//
//
//
//
typedef struct { int f() { return 1; } } TMethod;
using UMethod = struct { int f() { return 1; } };
typedef struct { static int f() { return 1; } } TStaticFn;
typedef struct { virtual void f() {} } TVirtual;
struct B {};
typedef struct : B {} TBase;
using UBase = struct : B {};
typedef struct { int x = 1; } TDmi;
using UDmi = struct { int x{1}; };
typedef struct { template<class T> void f(T) {} } TMemberTmpl;
typedef struct { typedef int I; } TNestedTd;
using UNestedAlias = struct { using I = int; };
typedef struct { public: int x; } TAccess;
struct F;
typedef struct { friend struct F; } TFriendCls;
using UFriendFn = struct { friend void ff(); };
typedef struct { struct M { int g(); }; } TNestedNonC;
struct O { using UCls = struct { int g() { return 1; } }; };
extern "C" {
typedef struct { int f() { return 1; } } TExternC;
}

// C-compatible types and non-direct aliases must NOT warn.
typedef struct { int x; double y; } COk1;
using COk2 = struct { int x; double y; };
typedef union { int a; float b; } COk3;
using COk4 = class { int x; };
typedef struct {} COk5;
typedef struct { static_assert(true); ; int x; struct M { int y; }; enum E { A }; } COk6;
typedef enum { E0 } EOk1;
using EOk2 = enum { E1 };
using NonDirectPtr = struct { int f() { return 1; } } *;
using NonDirectConst = const struct { int f() const { return 1; } };
using NonDirectArr = struct { int f() { return 1; } }[2];
using NamedAlias = struct Named { int f() { return 1; } };

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnon-c-typedef-for-linkage"
typedef struct { int f() { return 1; } } SuppressedTd;
using SuppressedAlias = struct { int f() { return 1; } };
#pragma clang diagnostic pop
