// [temp.constr.normal]/1.4, [temp.constr.atomic]/1: an argument that is
// invalid only for the checked type, behind a chain of concepts, for a
// parameter that no atomic constraint names. It is not part of any parameter
// mapping, so the constraint is satisfied; looking for the failure through
// the chain does not reach the instantiation depth limit. clang 19 answers
// differently because of the unused parameter, not because of the chain
// (mapping-unused-argument-clang19-deviation.cpp).
//@ std: c++20
//@ expect: compile-ok
//@ requires: clang>=22
template <class T> struct Rm { using type = T; };
template <class T> using rm_t = typename Rm<T>::type;
struct Z {};
template <class T, class U> concept In = sizeof(T) > 0;
template <class T> concept L0 = In<rm_t<T>, typename rm_t<T>::x>;
template <class T> concept L1 = L0<rm_t<T>>;
template <class T> concept L2 = L1<rm_t<T>>;
template <class T> concept L3 = L2<rm_t<T>>;
template <class T> requires L3<rm_t<T>> int f(T);
template <class T> char f(T);
static_assert(sizeof(f(Z{})) == sizeof(int));
