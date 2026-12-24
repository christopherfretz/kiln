export module bta;
export struct M { template<class U> M& operator=(const U&) { k = 99; return *this; } int k; };
export struct Z { template<class U> friend M& M::operator=(const U&); };
export struct L { template<class U> L& operator=(const U&) noexcept { k = 99; return *this; } int k; };
export class ZL { friend constexpr L& L::operator=(const L&) noexcept; };
export extern "C++" struct N { template<class U> N& operator=(const U&) { k = 99; return *this; } int k; };
export struct G { template<class U> constexpr G& operator=(const U&) noexcept { k = 99; return *this; } int k; };
export inline constexpr int size_m = __is_trivially_copyable(M) + 2 * __is_trivially_assignable(M&, const M&);
export inline M& assign(M& a, const M& b) { return a = b; }
