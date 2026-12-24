struct M { template<class U> M& operator=(const U&) { k = 99; return *this; } int k; };
struct Z { template<class U> friend M& M::operator=(const U&); };
struct L { template<class U> L& operator=(const U&) noexcept { k = 99; return *this; } int k; };
class ZL { friend constexpr L& L::operator=(const L&) noexcept; };
struct N { template<class U> N& operator=(const U&) { k = 99; return *this; } int k; };
struct G { template<class U> constexpr G& operator=(const U&) noexcept { k = 99; return *this; } int k; };
inline constexpr int size_m = __is_trivially_copyable(M) + 2 * __is_trivially_assignable(M&, const M&);
inline M& assign(M& a, const M& b) { return a = b; }
