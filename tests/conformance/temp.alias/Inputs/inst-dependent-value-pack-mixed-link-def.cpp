// Defines what inst-dependent-value-pack-mixed-link-run-clang19.cpp calls.
#include "inst_dependent_value_pack_mixed_link.h"
template <class... T> template <class... U> int O<T...>::constant(Ct<CONSTANT, U, char>...) { return 3; }
template <class... T> template <class... U> int O<T...>::string(Ct<FIRST, U, char>...) { return 1; }
template <class... T> template <class... U> int O<T...>::string(Ct<SECOND, U, char>...) { return 2; }
template <class... T> template <class... U> int O<T...>::trait(Ct<TRAIT, U, char>...) { return 4; }
int instantiate = O<A>::constant<long *>(nullptr) + O<A>::string<long *>(nullptr) + O<A>::string<long *>('a') + O<A>::trait<long *>(nullptr);
