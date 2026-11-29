// [temp.friend]/1, [temp.over.link]/6: instantiating an unqualified friend
// class template substitutes its template parameter list, looks up the
// enclosing namespace's declaration, and diagnoses parameter-list and default
// mismatches (WP-3781).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 41:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 43:8 note "in instantiation of template class 'N::S<int>' requested here"
//@ diag: 42:14 note "previous non-type template parameter with type 'long' is here"
//@ diag: 47:41 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 49:9 note "in instantiation of template class 'TwoInst::S<long>' requested here"
//@ diag: 47:41 note "previous non-type template parameter with type 'int' is here"
//@ diag: 55:14 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 53:41 note "previous non-type template parameter with type 'int' is here"
//@ diag: 59:45 error "template parameter redefines default argument"
//@ diag: 61:8 note "in instantiation of template class 'DefaultRedef::S<int>' requested here"
//@ diag: 60:18 note "previous default template argument defined here"
//@ diag: 67:53 error "requires clause differs in template redeclaration"
//@ diag: 69:8 note "in instantiation of template class 'ConstrainedMismatch::S<int>' requested here"
//@ diag: 68:26 note "previous template declaration is here"
//@ diag: 73:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 75:8 note "in instantiation of template class 'InlineAfter::S<int>' requested here"
//@ diag: 74:35 note "previous non-type template parameter with type 'long' is here"
//@ diag: 80:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 81:8 note "in instantiation of template class 'AnonBefore::S<int>' requested here"
//@ diag: 79:26 note "previous non-type template parameter with type 'long' is here"
//@ diag: 85:41 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 88:8 note "in instantiation of template class 'UsingAfter::S<int>' requested here"
//@ diag: 86:28 note "previous non-type template parameter with type 'long' is here"
//@ diag: 93:41 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 94:9 note "in instantiation of template class 'QualMismatch::S<long>' requested here"
//@ diag: 92:14 note "previous non-type template parameter with type 'int' is here"
//@ diag: 99:45 error "template parameter redefines default argument"
//@ diag: 100:8 note "in instantiation of template class 'QualDefaultRedef::S<int>' requested here"
//@ diag: 98:18 note "previous default template argument defined here"
//@ diag: 106:52 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 103:41 note "target of using declaration"
//@ diag: 105:13 note "using declaration"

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

namespace DefaultRedef {
template<class V> struct S { template<V v = V{}> friend struct Y; };
template<int v = 0> struct Y {};
S<int> s;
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

namespace QualDefaultRedef {
template<int v = 0> struct Y;
template<class V> struct S { template<V v = V{}> friend struct QualDefaultRedef::Y; };
S<int> s;
}

namespace SibQ { template<class> struct X; }
namespace UsingBeforeSibling {
using SibQ::X;
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
}
