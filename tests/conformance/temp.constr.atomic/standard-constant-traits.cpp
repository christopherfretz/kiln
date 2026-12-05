// WP-4635, [temp.constr.atomic]. A dependent standard-library constant
// supplies the constraint value through an inherited member.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
#include <type_traits>

namespace N {
struct WithBar {};
struct WithoutBar {};
void bar(WithBar);
}
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct BoolTrait : std::bool_constant<HasBar<T>> {};
template<class T> struct IntTrait : std::integral_constant<int, HasBar<T> ? 1 : 0> {};

template<class T> concept BoolObserver = BoolTrait<T>::value;
template<class T> concept IntObserver = (IntTrait<T>::value == 1);
static_assert(BoolObserver<N::WithBar> && IntObserver<N::WithBar>);
static_assert(!BoolObserver<N::WithoutBar> && !IntObserver<N::WithoutBar>);
