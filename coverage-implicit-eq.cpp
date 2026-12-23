#include <compare>
struct Y { int m = 1; };
template<class T> struct U { int v; T t() const; std::strong_ordering operator<=>(const U &) const requires requires { this->t().m; } = default; };
bool b = U<Y>{1} == U<Y>{1};
template<class T> struct V { int v; T t() const; bool operator==(const V &) const requires requires { this->t().m; } = default; };
bool c = V<Y>{1} == V<Y>{1};
template<class T> struct R { int v; T t() const; std::strong_ordering operator<=>(const R &) const requires requires { this->t().m; } = default; };
bool d = R<Y>{1} < R<Y>{1};
