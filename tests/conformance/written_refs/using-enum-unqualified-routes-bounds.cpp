// The bounds of the `using enum` route (spec/ast.md §18.16.1, WP-5587), each
// next to its using-declaration twin (the first line of a pair has
// `using enum`): lookup that finds another declaration keeps that one's
// routes, class lookup records none here, and the forms whose shadow already
// had a route keep it.
//@ std: c++20
//@ written-refs: using-enum-unqualified-routes-bounds.refs
namespace ext { enum class X { x = 3 }; enum class Y { y = 4 }; enum P { p = 5 }; }
constexpr int x = 0;

// Declared after the use: the use finds the outer `x`, in a template too.
namespace aft_e { int s = static_cast<int>(x); using enum ext::X; }
namespace aft_d { int s = static_cast<int>(x); using ext::X::x;   }
namespace tpl_e { template <class T> int t(T) { return static_cast<int>(x); } using enum ext::X; }
namespace tpl_d { template <class T> int t(T) { return static_cast<int>(x); } using ext::X::x;   }
int inst() { return tpl_e::t(1) + tpl_d::t(1); }
// Hidden by an inner namespace, a local, a parameter, a class member.
namespace hid_e { using enum ext::X; namespace in { constexpr int x = 1; int s = static_cast<int>(x); } }
namespace hid_d { using ext::X::x;   namespace in { constexpr int x = 1; int s = static_cast<int>(x); } }
namespace hid_e { int f() { int x = 1; return static_cast<int>(x); } int g(int x) { return x; } }
namespace hid_d { int f() { int x = 1; return static_cast<int>(x); } int g(int x) { return x; } }
namespace hid_e { struct M { static constexpr int x = 1; int f() { return static_cast<int>(x); } }; }
namespace hid_d { struct M { static constexpr int x = 1; int f() { return static_cast<int>(x); } }; }
// Hidden by an inner declaration only after its point of declaration.
namespace lat_e { using enum ext::X; namespace in { int s = static_cast<int>(x); constexpr int x = 1; int t = x; } }
namespace lat_d { using ext::X::x;   namespace in { int s = static_cast<int>(x); constexpr int x = 1; int t = x; } }
// A class of the same name does not hide the enumerator.
namespace tag_e { using enum ext::X; struct x {}; int s = static_cast<int>(x); struct x t; }
namespace tag_d { using ext::X::x;   struct x {}; int s = static_cast<int>(x); struct x t; }
// Redeclared in a second opening, and found twice through an inline namespace.
namespace red_e { using enum ext::X; int s = static_cast<int>(x); }
namespace red_d { using ext::X::x;   int s = static_cast<int>(x); }
namespace red_e { using enum ext::X; int t = static_cast<int>(x); }
namespace red_d { using ext::X::x;   int t = static_cast<int>(x); }
namespace two_e { using enum ext::X; inline namespace v { using enum ext::X; } int s = static_cast<int>(x); }
namespace two_d { using ext::X::x;   inline namespace v { using ext::X::x;   } int s = static_cast<int>(x); }
// Class members: class lookup finds the shadow.
struct CE { using enum ext::X; int f() { return static_cast<int>(x); } int g(); };
int CE::g() { return static_cast<int>(x); }
// Routes the shadow had before: qualified, through a directive, through an
// unnamed namespace, through a second using-declaration, and an unscoped
// enumeration.
namespace src_e { using enum ext::Y; }
namespace src_d { using ext::Y::y;   }
int qua_e = static_cast<int>(src_e::y);
int qua_d = static_cast<int>(src_d::y);
namespace dir_e { using namespace src_e; int f() { return static_cast<int>(y); } }
namespace dir_d { using namespace src_d; int f() { return static_cast<int>(y); } }
namespace ano_e { namespace { using enum ext::Y; } int s = static_cast<int>(y); }
namespace ano_d { namespace { using ext::Y::y;   } int s = static_cast<int>(y); }
namespace chn_e { using src_e::y; int s = static_cast<int>(y); }
namespace chn_d { using src_d::y; int s = static_cast<int>(y); }
namespace pln_e { using enum ext::P; int s = p; }
namespace pln_d { using ext::P::p;   int s = p; }
