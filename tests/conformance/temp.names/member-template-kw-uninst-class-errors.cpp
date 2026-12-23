// [temp.names]/5: after `.` or `->`, `template` followed by a non-template
// name on a concrete class template specialization completes the class before
// diagnosing `'m' following the 'template' keyword does not refer to a
// template` (including typedef members, constrained members, and lexical
// fallback in both regular functions and template definitions) (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 22:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 20:40 note "declared as a non-template here"
//@ diag: 28:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 26:34 note "declared as a non-template here"
//@ diag: 35:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 32:5 note "declared as a non-template here"
//@ diag: 37:42 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 32:5 note "declared as a non-template here"

namespace uninst_type {
template<class U> struct W { typedef U m; };
using S = W<int>;
int r(S* s) { return s->template m<int>(1); }
}

namespace uninst_constrained {
template<class U> struct W { int m(int) requires (sizeof(U) > 100); };
using S = W<int>;
int r(S* s) { return s->template m<int>(1); }
}

namespace uninst_lexical {
int m(int);
template<class U> struct W { U other; };
using S = W<int>;
int r(S* s) { return s->template m<int>(1); }
template<class T>
int g(T, W<int>* w) { return w->template m<int>(1); }
}
