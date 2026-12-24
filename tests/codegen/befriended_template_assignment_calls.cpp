// [class.copy.assign], [class.temporary]/3, Itanium C++ ABI 3.1.1: a class
// whose member template `operator=` is befriended by another class keeps its
// trivial copy assignment: it is assigned by a memcpy and passed and returned
// in registers; a class with a nontrivial member gets its implicit operator,
// not the template (WP-6009).
struct M { template<class U> M& operator=(const U&); int i, j; };
struct Z { template<class U> friend M& M::operator=(const U&); };
M make_m();
int take(M);
int f(M& a, const M& b) { a = b; return take(make_m()); }
struct F { template<class U> F& operator=(U&&); long a, b; };
struct ZF { template<class U> friend F& F::operator=(U&&); };
F make_f();
long take(F);
long g(F& a, F& b) { a = static_cast<F&&>(b); return take(make_f()); }
struct S { S& operator=(const S&); };
struct N { template<class U> N& operator=(const U&); S s; };
struct ZN { template<class U> friend N& N::operator=(const U&); };
void h(N& a, const N& b) { a = b; }
struct L { template<class U> L& operator=(const U&) noexcept; int i; };
class ZL { friend constexpr L& L::operator=(const L&) noexcept; };
void k(L& a, const L& b) { a = b; }
