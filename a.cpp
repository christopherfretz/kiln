template<class T> struct P1 { using type = T; static constexpr bool value = true; };
template<class T> struct P2 { using type = T *; static constexpr bool value = false; };
#define PICK P1
#define NS one
#include "a.h"
#undef PICK
#undef NS
#define PICK P2
#define NS two
#include "a.h"
one::F<int> x = 1; two::F<int> y = nullptr;
static_assert(one::q<int> && !two::q<int>);
