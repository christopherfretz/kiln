export module nothrow_trait_enumerator;
struct X { X() noexcept; };
struct Z { X x; };
export template <class Q> constexpr bool trait = __is_nothrow_constructible(Z);
export enum Exported { enumerator = trait<int> ? 1 : 2 };
