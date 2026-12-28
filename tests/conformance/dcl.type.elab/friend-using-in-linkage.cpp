// [dcl.type.elab], [namespace.udecl]. A linkage specification does not hide the first using-declaration.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6279 F24 follow-up, the linkage specification hides the using-declaration naming the class alone
namespace N { struct S {}; }
namespace a { using N::S; typedef N::S S; }
namespace d { extern "C++" { using N::S; } using a::S; class K { friend struct S; int k; }; }
