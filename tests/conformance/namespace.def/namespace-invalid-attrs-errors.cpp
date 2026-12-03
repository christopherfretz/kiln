// [namespace.def]/1, [dcl.attr.grammar]/5 (WP-4169): error-diagnosed
// attributes whose subjects exclude namespaces are rejected with clang's
// wording and dropped.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 27:13 error "'noreturn' attribute only applies to functions"
//@ diag: 28:13 error "'fallthrough' attribute cannot be applied to a declaration"
//@ diag: 29:13 error "'likely' attribute cannot be applied to a declaration"
//@ diag: 30:13 error "'unlikely' attribute cannot be applied to a declaration"
//@ diag: 31:13 error "'no_unique_address' attribute only applies to non-bit-field non-static data members"
//@ diag: 32:13 error "'assume' attribute cannot be applied to a declaration"
//@ diag: 33:26 error "'section' attribute only applies to functions, global variables, Objective-C methods, and Objective-C properties"
//@ diag: 34:26 error "'weakref' attribute only applies to variables and functions"
//@ diag: 35:26 error "'alias' attribute only applies to functions and global variables"
//@ diag: 36:26 error "'init_priority' attribute only applies to variables"
//@ diag: 37:26 error "'tls_model' attribute only applies to thread-local variables"
//@ diag: 38:26 error "'minsize' attribute only applies to functions and Objective-C methods"
//@ diag: 39:26 error "'overloadable' attribute only applies to functions"
//@ diag: 40:26 error "'flatten' attribute only applies to functions"
//@ diag: 41:26 error "'target' attribute only applies to functions"
//@ diag: 42:26 error "'mode' attribute only applies to variables, enums, typedefs, and non-static data members"
//@ diag: 43:26 error "'using_if_exists' attribute only applies to named declarations, types, and value declarations"
//@ diag: 44:26 error "'require_constant_initialization' attribute only applies to global variables"
//@ diag: 45:26 error "'min_vector_width' attribute only applies to functions"
//@ diag: 46:26 error "'nomerge' attribute only applies to functions, statements and variables"
namespace [[noreturn]] e1 { int a; }
namespace [[fallthrough]] e2 { int a; }
namespace [[likely]] e3 { int a; }
namespace [[unlikely]] e4 { int a; }
namespace [[no_unique_address]] e5 { int a; }
namespace [[assume(true)]] e6 { int a; }
namespace __attribute__((section(".foo"))) e7 { int a; }
namespace __attribute__((weakref("x"))) e8 { int a; }
namespace __attribute__((alias("x"))) e9 { int a; }
namespace __attribute__((init_priority(200))) e10 { int a; }
namespace __attribute__((tls_model("initial-exec"))) e11 { int a; }
namespace __attribute__((minsize)) e12 { int a; }
namespace __attribute__((overloadable)) e13 { int a; }
namespace __attribute__((flatten)) e14 { int a; }
namespace __attribute__((target("default"))) e15 { int a; }
namespace __attribute__((mode(SI))) e16 { int a; }
namespace __attribute__((using_if_exists)) e17 { int a; }
namespace __attribute__((require_constant_initialization)) e18 { int a; }
namespace __attribute__((min_vector_width(128))) e19 { int a; }
namespace __attribute__((nomerge)) e20 { int a; }
