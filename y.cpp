template<class T> struct U { using type = T; };
#define F f
#include "y.h"
#undef F
#define F g
#include "y.h"
