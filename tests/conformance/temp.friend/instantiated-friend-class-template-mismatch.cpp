// [temp.friend]/1, [temp.over.link]/6: instantiating an unqualified friend
// class template substitutes its template parameter list, looks up the
// enclosing namespace's declaration, and diagnoses parameter-list
// mismatches (WP-3781).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 35:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 37:8 note "in instantiation of template class 'N::S<int>' requested here"
//@ diag: 36:14 note "previous non-type template parameter with type 'long' is here"
//@ diag: 41:41 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 43:9 note "in instantiation of template class 'TwoInst::S<long>' requested here"
//@ diag: 41:41 note "previous non-type template parameter with type 'int' is here"
//@ diag: 49:14 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 47:41 note "previous non-type template parameter with type 'int' is here"
//@ diag: 55:53 error "requires clause differs in template redeclaration"
//@ diag: 57:8 note "in instantiation of template class 'ConstrainedMismatch::S<int>' requested here"
//@ diag: 56:26 note "previous template declaration is here"
//@ diag: 61:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 63:8 note "in instantiation of template class 'InlineAfter::S<int>' requested here"
//@ diag: 62:35 note "previous non-type template parameter with type 'long' is here"
//@ diag: 68:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 69:8 note "in instantiation of template class 'AnonBefore::S<int>' requested here"
//@ diag: 67:26 note "previous non-type template parameter with type 'long' is here"
//@ diag: 73:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 76:8 note "in instantiation of template class 'UsingAfter::S<int>' requested here"
//@ diag: 74:28 note "previous non-type template parameter with type 'long' is here"
//@ diag: 81:41 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 82:9 note "in instantiation of template class 'QualMismatch::S<long>' requested here"
//@ diag: 80:14 note "previous non-type template parameter with type 'int' is here"
//@ diag: 88:52 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 85:41 note "target of using declaration"
//@ diag: 87:13 note "using declaration"

namespace N {
template<class V> struct S { template<V v> friend struct Y; };
template<long> struct Y {};
S<int> s;
}

namespace TwoInst {
template<class V> struct S { template<V v> friend struct Y; };
S<int> s1;
S<long> s2;
}

namespace AfterInst {
template<class V> struct S { template<V v> friend struct Y; };
S<int> s;
template<long> struct Y {};
}

namespace ConstrainedMismatch {
template<class T> concept C = sizeof(T) > 0;
template<class T> concept D = sizeof(T) > 1;
template<class V> struct S { template<V v> requires C<V> friend struct Y; };
template<int v> requires D<int> struct Y {};
S<int> s;
}

namespace InlineAfter {
template<class V> struct S { template<V v> friend struct Y; };
inline namespace M { template<long> struct Y {}; }
S<int> s;
}

namespace AnonBefore {
namespace { template<long> struct Y {}; }
template<class V> struct S { template<V v> friend struct Y; };
S<int> s;
}

namespace UsingAfter {
template<class V> struct S { template<V v> friend struct Y; };
namespace M { template<long> struct Y {}; }
using M::Y;
S<int> s;
}

namespace QualMismatch {
template<int v> struct Y;
template<class V> struct S { template<V v> friend struct QualMismatch::Y; };
S<long> s;
}

namespace SibQ { template<class> struct X; }
namespace UsingBeforeSibling {
using SibQ::X;
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
}
