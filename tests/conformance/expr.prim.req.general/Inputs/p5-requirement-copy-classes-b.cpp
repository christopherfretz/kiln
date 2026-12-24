#include "p5-requirement-copy-classes.h"
template <class T> constexpr int use() { return sizeof(T) + sizeof(typename T::M) + T::M::k + T::v; }
constexpr int used = use<S<int>>() + use<S<char>>() + use<S<bool>>() + use<S<float>>() + use<S<double>>() + use<S<long>>() +
    use<S<short>>() + use<S<const short>>() + use<S<short[2]>>() + use<S<unsigned>>() + use<S<unsigned *>>() +
    use<Base<char16_t>>() + use<Base<char32_t>>() + sizeof(X<short>::L) + X<short>::L::k + sizeof(X<short>::L::D) +
    X<short>::L::D::k;
#include "p5-requirement-copy-classes-calls.h"
int other(int k) { return call(k); }
template <class T> int one(typename X<short>::template OtherConst<T> *) { return 2; }
int const_one() { return one<Z>(static_cast<V<false> *>(nullptr)); }
