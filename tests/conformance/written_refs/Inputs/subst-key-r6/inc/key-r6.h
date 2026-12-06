struct Fixed { using type = int; };
template<class T, class F = Fixed, class D = typename F::type> struct TypeKey {};

enum { enumerator } object;
using EnumKey = TypeKey<decltype(object)>;

inline auto lambda_owner = [] {};
using ClosureKey = TypeKey<decltype(lambda_owner)>;
