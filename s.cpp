struct X { static constexpr bool v = true, w = true; };
template<class T> concept C1 = T::v; template<class T> concept C2 = C1<T> && T::w;
#include "d1/s.h"
#include "d2/s.h"
