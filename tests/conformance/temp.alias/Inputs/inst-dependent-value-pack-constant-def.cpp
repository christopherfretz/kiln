// Defines what inst-dependent-value-pack-constant-mixed-link-run.cpp calls.
#include "inst_dependent_value_pack_constant.h"
template <class... T>
template <class... U>
int O<T...>::g(Ct<(sizeof(V<decltype(T::x)> *) == pointer_size), U, char>...) { return 3; }
template int O<A>::g<long>(long);
