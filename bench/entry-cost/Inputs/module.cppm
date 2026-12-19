// A module interface unit: keys recorded in the module purview
// (WP-5452 digest input).
export module digest_input;
template <class T> concept Named = requires { typename T::name_type; };
export namespace mod {
struct N { using name_type = char; static constexpr int k = 5; };
template <class T, class V = typename T::name_type> struct Rec { using U = V; U u; static constexpr int k = T::k; };
template <Named T> int k_of() { return Rec<T>::k; }
template <class T> using name_t = typename Rec<T>::U;
inline int use() { return k_of<N>() + sizeof(Rec<N>{}.u); }
}
