// Qualified operator declarator-ids record the same pre-definition lookup
// and namespace paths as identifier declarator-ids (WP-4535).
//@ expect: compile-ok
//@ std: c++20
//@ written-refs: qualified-route-special-redecl.refs

namespace detail {
struct S {};
S& operator+=(S&, int);
S& operator+=(S&, unsigned);
int ordinary(S, int);
int ordinary(S, unsigned);
unsigned long long operator""_rtest(unsigned long long);
long double operator""_rtest(long double);
}
detail::S& detail::operator+=(S& a, unsigned) { return a; }
int detail::ordinary(S, unsigned) { return 1; }
long double detail::operator""_rtest(long double n) { return n; }

namespace outer {
namespace provider {
namespace detail2 {
using Result = int;
struct T {
    T();
    ~T();
    operator Result() const;
    int ordinary() const;
};
T& operator<<(T&, int);
int ordinary(T&);
unsigned long long operator""_directed(unsigned long long);
}
}
using namespace provider;
}
outer::detail2::T& outer::detail2::operator<<(T& a, int) { return a; }
int outer::detail2::ordinary(T&) { return 2; }
unsigned long long outer::detail2::operator""_directed(unsigned long long n) { return n; }
outer::detail2::T::T() {}
outer::detail2::T::~T() {}
outer::detail2::T::operator outer::detail2::Result() const { return 0; }
int outer::detail2::T::ordinary() const { return 0; }

namespace inline_parent {
inline namespace v1 {
struct U {};
U& operator+=(U&, long);
int ordinary(U);
}
}
inline_parent::U& inline_parent::operator+=(U& a, long) { return a; }
int inline_parent::ordinary(U) { return 3; }
