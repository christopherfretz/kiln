// Two enumerations with the same enumerator name (spec/ast.md §18.16.1,
// WP-5587), or an enumerator with the name of a namespace member. The row has
// the routes of its using-declaration twin on the next line, for an ambiguous
// lookup and after a rejected redeclaration.
//@ std: c++20
//@ expect: compile-fail
//@ written-refs: using-enum-unqualified-routes-ambiguous.refs
//@ diag: 24:86 error "reference to 'a' is ambiguous"
//@ diag: 25:86 error "reference to 'a' is ambiguous"
//@ diag: 26:97 error "reference to 'a' is ambiguous"
//@ diag: 27:97 error "reference to 'a' is ambiguous"
//@ diag: 28:45 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 29:44 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 30:51 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 31:50 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 32:48 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 33:48 error "declaration conflicts with target of using declaration already in scope"
enum class E1 { a = 1 };
enum class E2 { a = 2 };
namespace p_e { using enum E1; }
namespace p_d { using E1::a;   }
namespace q_e { using enum E2; }
namespace q_d { using E2::a;   }
namespace dir_e { using namespace p_e; using namespace q_e; int s = static_cast<int>(a); }
namespace dir_d { using namespace p_d; using namespace q_d; int s = static_cast<int>(a); }
namespace inl_e { using enum E1; inline namespace v { using enum E2; } int s = static_cast<int>(a); }
namespace inl_d { using E1::a;   inline namespace v { using E2::a;   } int s = static_cast<int>(a); }
namespace two_e { using enum E1; using enum E2; int s = static_cast<int>(a); }
namespace two_d { using E1::a;   using E2::a;   int s = static_cast<int>(a); }
namespace bef_e { constexpr int a = 0; using enum E1; int s = static_cast<int>(a); }
namespace bef_d { constexpr int a = 0; using E1::a;   int s = static_cast<int>(a); }
namespace aft_e { using enum E1; constexpr int a = 0; int s = static_cast<int>(a); }
namespace aft_d { using E1::a;   constexpr int a = 0; int s = static_cast<int>(a); }
