// [namespace.def]/1, [dcl.attr.grammar]/5 (WP-4169): attributes whose
// subjects exclude namespaces are diagnosed with clang's wording and dropped
// (attaching no attribute to the NamespaceDecl), while attributes clang
// keeps on a NamespaceDecl are accepted without diagnostics.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 40:13 warning "'maybe_unused' attribute only applies to variables, value declarations, non-static data members, types, enums, enumerators, labels, non-static data members, Objective-C methods, functions, and function pointers"
//@ diag: 41:26 warning "'unused' attribute only applies to variables, value declarations, non-static data members, types, enums, enumerators, labels, non-static data members, Objective-C methods, functions, and function pointers"
//@ diag: 42:13 warning "'nodiscard' attribute only applies to Objective-C methods, enums, structs, unions, classes, functions, function pointers, and typedefs"
//@ diag: 43:26 warning "'warn_unused_result' attribute only applies to Objective-C methods, enums, structs, unions, classes, functions, function pointers, and typedefs"
//@ diag: 44:26 warning "'weak' attribute only applies to variables, functions, and classes"
//@ diag: 45:26 warning "'used' attribute only applies to variables with non-local storage, functions, and Objective-C methods"
//@ diag: 46:26 warning "'always_inline' attribute only applies to functions and statements"
//@ diag: 47:26 warning "'noinline' attribute only applies to functions and statements"
//@ diag: 48:26 warning "'gnu_inline' attribute only applies to functions"
//@ diag: 49:26 warning "'cold' attribute only applies to functions"
//@ diag: 50:26 warning "'hot' attribute only applies to functions"
//@ diag: 51:26 warning "'packed' attribute ignored"
//@ diag: 52:26 warning "'retain' attribute only applies to variables with non-local storage, functions, and Objective-C methods"
//@ diag: 53:26 warning "'nodebug' attribute only applies to typedefs, functions, function pointers, Objective-C methods, and variables"
//@ diag: 54:26 warning "'no_destroy' attribute only applies to variables"
//@ diag: 55:26 warning "'always_destroy' attribute only applies to variables"
//@ diag: 56:26 warning "'exclude_from_explicit_instantiation' attribute only applies to variables, functions, and classes"
//@ diag: 57:26 warning "'constructor' attribute only applies to functions"
//@ diag: 58:26 warning "'destructor' attribute only applies to functions"
//@ diag: 59:26 warning "'common' attribute only applies to variables"
//@ diag: 60:26 warning "'nocommon' attribute only applies to variables"
//@ diag: 61:26 warning "'naked' attribute only applies to functions"
//@ diag: 62:26 warning "'optnone' attribute only applies to functions and Objective-C methods"
//@ diag: 63:26 warning "'artificial' attribute only applies to inline functions"
//@ diag: 64:26 warning "'ms_struct' attribute only applies to structs, unions, and classes"
//@ diag: 65:26 warning "'trivial_abi' attribute only applies to classes"
//@ diag: 66:26 warning "'flag_enum' attribute only applies to enums"
//@ diag: 67:26 warning "'leaf' attribute only applies to functions"
//@ diag: 68:26 warning "'standalone_debug' attribute only applies to classes"
//@ diag: 69:26 warning "'noreturn' attribute only applies to functions and methods"
//@ diag: 70:26 warning "'nothrow' attribute only applies to functions and function pointers"
//@ diag: 71:26 warning "'weak' attribute only applies to variables, functions, and classes"
//@ diag: 72:30 warning "'unused' attribute only applies to variables, value declarations, non-static data members, types, enums, enumerators, labels, non-static data members, Objective-C methods, functions, and function pointers"
namespace [[maybe_unused]] n1 { int a; }
namespace __attribute__((unused)) n2 { int b; }
namespace [[nodiscard]] n3 { int c; }
namespace __attribute__((warn_unused_result)) n4 { int d; }
namespace __attribute__((weak)) n5 { int e; }
namespace __attribute__((used)) n6 { int a; }
namespace __attribute__((always_inline)) n7 { int a; }
namespace __attribute__((noinline)) n8 { int a; }
namespace __attribute__((gnu_inline)) n9 { int a; }
namespace __attribute__((cold)) n10 { int a; }
namespace __attribute__((hot)) n11 { int a; }
namespace __attribute__((packed)) n12 { int a; }
namespace __attribute__((retain)) n13 { int a; }
namespace __attribute__((nodebug)) n14 { int a; }
namespace __attribute__((no_destroy)) n15 { int a; }
namespace __attribute__((always_destroy)) n16 { int a; }
namespace __attribute__((exclude_from_explicit_instantiation)) n17 { int a; }
namespace __attribute__((constructor)) n18 { int a; }
namespace __attribute__((destructor)) n19 { int a; }
namespace __attribute__((common)) n20 { int a; }
namespace __attribute__((nocommon)) n21 { int a; }
namespace __attribute__((naked)) n22 { int a; }
namespace __attribute__((optnone)) n23 { int a; }
namespace __attribute__((artificial)) n24 { int a; }
namespace __attribute__((ms_struct)) n25 { int a; }
namespace __attribute__((trivial_abi)) n26 { int a; }
namespace __attribute__((flag_enum)) n27 { int a; }
namespace __attribute__((leaf)) n28 { int a; }
namespace __attribute__((standalone_debug)) n29 { int a; }
namespace __attribute__((noreturn)) n30 { int a; }
namespace __attribute__((nothrow)) n31 { int a; }
namespace __attribute__((weak)) { int a; }
namespace n32 __attribute__((unused)) { int a; }

// Kept on NamespaceDecl without diagnostic:
namespace [[deprecated]] k1 { int a; }
namespace __attribute__((unavailable)) k2 { int a; }
namespace __attribute__((visibility("hidden"))) k3 { int a; }
namespace __attribute__((type_visibility("default"))) k4 { int a; }
inline namespace __attribute__((abi_tag("v1"))) k5 { int a; }
namespace __attribute__((annotate("hi"))) k6 { int a; }
namespace __attribute__((aligned(16))) k7 { int a; }
namespace __attribute__((const)) k8 { int a; }
namespace __attribute__((pure)) k9 { int a; }
namespace __attribute__((may_alias)) k10 { int a; }
namespace __attribute__((selectany)) k11 { int a; }
