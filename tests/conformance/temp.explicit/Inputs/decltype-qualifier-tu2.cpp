#include "decltype_qualifier_tu2.h"

A a;
Outer<int> o;

template struct decltype(a)::B<int>;
template union decltype(a)::U<int>;
template struct decltype(o)::Inner;
template struct decltype(o)::Sub<double>;
template struct decltype(o)::Inner::template Deep<int>;
