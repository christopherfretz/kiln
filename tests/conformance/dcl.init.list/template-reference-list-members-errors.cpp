// [class.base.init]/8: a constructor's member initializer `r{{q}}` binds the reference
// member to a temporary, an error in a template and outside, for the same type and for a
// similar one (WP-6583; `r{q}` binds to `q`).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:78 error "reference member 'r' binds to a temporary object whose lifetime would be shorter than the lifetime of the constructed object"
//@ diag: 12:59 error "reference member 'r' binds to a temporary object whose lifetime would be shorter than the lifetime of the constructed object"
//@ diag: 13:64 error "reference member 'r' binds to a temporary object whose lifetime would be shorter than the lifetime of the constructed object"
//@ diag: 14:45 error "reference member 'r' binds to a temporary object whose lifetime would be shorter than the lifetime of the constructed object"

template <class> struct SimilarT { const int *const &r; SimilarT(int *&q) : r{{q}} {} };
struct Similar { const int *const &r; Similar(int *&q) : r{{q}} {} };
template <class> struct SameT { const int &r; SameT(int &i) : r{{i}} {} };
struct Same { const int &r; Same(int &i) : r{{i}} {} };
template <class> struct One { const int *const &r; One(int *&q) : r{q} {} };
int *q;
int i;
SimilarT<int> a(q);
SameT<int> b(i);
One<int> c(q);
