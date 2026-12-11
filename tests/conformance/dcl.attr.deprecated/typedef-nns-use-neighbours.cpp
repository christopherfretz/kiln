// [dcl.attr.deprecated]/4: a deprecated typedef or alias written as a
// nested-name-specifier component warns once per component (a typedef, an
// alias in a namespace, a base-specifier, both sides of one declaration, a
// typename-specifier in a template's definition). Named through a
// using-declaration it does not warn (clang checks the using-declaration's
// shadow), and a deprecated namespace warns where it is named, not through
// a namespace alias.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 29:4 warning "'TGT' is deprecated"
//@ diag: 28:24 note "'TGT' has been explicitly marked deprecated here"
//@ diag: 31:8 warning "'QGT' is deprecated"
//@ diag: 30:28 note "'QGT' has been explicitly marked deprecated here"
//@ diag: 34:64 warning "'GB' is deprecated"
//@ diag: 34:26 note "'GB' has been explicitly marked deprecated here"
//@ diag: 35:19 warning "'GT' is deprecated"
//@ diag: 27:12 note "'GT' has been explicitly marked deprecated here"
//@ diag: 35:3 warning "'GT' is deprecated"
//@ diag: 27:12 note "'GT' has been explicitly marked deprecated here"
//@ diag: 37:3 warning "'DN' is deprecated"
//@ diag: 36:13 note "'DN' has been explicitly marked deprecated here"
//@ diag: 38:16 warning "'DN' is deprecated"
//@ diag: 36:13 note "'DN' has been explicitly marked deprecated here"
//@ diag: 40:53 warning "'GT' is deprecated"
//@ diag: 27:12 note "'GT' has been explicitly marked deprecated here"
template <class X> struct Box { using type = X; };
using GT [[deprecated]] = Box<int>;
typedef Box<int> TGT [[deprecated]];
TGT::type tx = 0;
namespace NS { using QGT [[deprecated]] = Box<int>; }
NS::QGT::type qx = 0;
namespace NU { using ::GT; }
NU::GT::type ux = 0;
struct BI {}; using GB [[deprecated]] = Box<BI>; struct UD : GB::type {};
GT::type both = GT::type{};
namespace [[deprecated]] DN { using type = int; }
DN::type nx = 0;
namespace NA = DN;
NA::type ax = 0;
template <class T> struct TD { using r = typename GT::type; };
